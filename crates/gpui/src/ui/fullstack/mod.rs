//! 进程内全栈测试夹具：带生产事件泵的启动入口、假模型与共享等待。
//!
//! 常规单测继续走 `boot_ui_harness`（`boot_for_test` + 手工喂事件）。
//! 本模块不把插件刷新设为默认路径：隔离安装与会话绑定后的插件事件会触发
//! `spawn_blocking` 刷新，可能从阻塞线程唤醒测试调度器。

mod fake_model;
mod wait;

#[cfg(test)]
mod cases_gates;
#[cfg(test)]
mod cases_input;
#[cfg(test)]
mod cases_journeys;
#[cfg(test)]
mod cases_observe;
#[cfg(test)]
mod cases_recover;
#[cfg(test)]
mod cases_replay;
#[cfg(test)]
mod cases_stream;
#[cfg(test)]
mod helpers;
#[cfg(test)]
mod replay_compare;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext, px};
use zhuye_config::ZhuyeConfig;
use zhuye_config::schema::ModelGroupSection;
use zhuye_desktop_host::state::MinimalAgent;
use zhuye_protocol::ThreadId;

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::{AgentStore, AgentStoreHandle, PreferencesStore, ShellUiHandle, ShellUiStore};
use crate::theme::{ThemePreference, ThemeState, UiPrefs};
use crate::ui::HarnessAppShell;
use crate::ui::nav::ShellActions;

pub use fake_model::{FakeModelReply, FakeOpenAiModel, RecordedRequest};
pub use wait::{
    COALESCE_CLOCK_STEP, DEFAULT_WAIT_ROUNDS, ScopedEventLog, drive_fullstack_round, wait_until,
    wait_until_rounds,
};

/// 带泵的界面夹具：真实 store、生产事件泵、可选假模型。
pub struct FullstackHarness {
    pub host: HostRuntime,
    pub events: ScopedEventLog,
    pub model: FakeOpenAiModel,
    /// 本夹具绑定过的工作区，Drop 时按路径回收落盘会话。
    bound_workspaces: Mutex<Vec<PathBuf>>,
}

impl FullstackHarness {
    /// 记录本用例绑定的工作区，供结束时按路径删除会话。
    pub(crate) fn remember_workspace(&self, dir: &Path) {
        let path = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        let mut bound = self
            .bound_workspaces
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if !bound.iter().any(|item| item == &path) {
            bound.push(path);
        }
    }

    /// 删除本夹具写入共享 `$ZHUYE_HOME` 的会话。
    ///
    /// 侧栏按全局 `list_sessions` 分组，工作区超过 5 个会折叠；
    /// 全栈用例若留下临时目录会话，后续远程工作区行会被折进「显示更多」。
    fn cleanup_persisted_sessions(&self) {
        let bound = self
            .bound_workspaces
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone();
        if bound.is_empty() {
            return;
        }
        let Ok(list) = zhuye_desktop_host::services::sessions::list_sessions(None, None, Some(0))
        else {
            return;
        };
        let mut ids: Vec<ThreadId> = list
            .iter()
            .filter(|session| {
                session
                    .workspace
                    .as_deref()
                    .is_some_and(|ws| bound.iter().any(|dir| workspace_matches(ws, dir)))
            })
            .map(|session| session.session_id)
            .collect();
        // 子代理会话可能不带工作区路径，按父会话一并回收。
        loop {
            let mut added = false;
            for session in &list {
                if ids.contains(&session.session_id) {
                    continue;
                }
                if session
                    .parent_session_id
                    .is_some_and(|parent| ids.contains(&parent))
                {
                    ids.push(session.session_id);
                    added = true;
                }
            }
            if !added {
                break;
            }
        }
        let agent = self.host.agent.clone();
        self.host.block_on(async move {
            for id in ids {
                let _ = zhuye_desktop_host::services::sessions::delete_session(&agent, id).await;
            }
        });
    }
}

impl Drop for FullstackHarness {
    fn drop(&mut self) {
        self.cleanup_persisted_sessions();
    }
}

/// 会话记录里的工作区路径可能未规范化，按原文与 canonicalize 两种形式对齐。
fn workspace_matches(session_ws: &str, bound: &Path) -> bool {
    let raw = Path::new(session_ws);
    if raw == bound {
        return true;
    }
    raw.canonicalize()
        .ok()
        .is_some_and(|canonical| canonical == bound)
}

/// 与 [`crate::ui::tests::boot_ui_harness`] 相同的界面装配，但宿主改走带泵入口。
pub fn boot_ui_harness_with_pump(cx: &mut TestAppContext) -> Entity<HarnessAppShell> {
    let _ = MinimalAgent::ensure_isolated_zhuye_home_for_test();
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(PreferencesStore::load_from(None));
        cx.set_global(I18nState { locale: Locale::En });
        ThemeState::init(ThemePreference::Dark, true, UiPrefs::default(), None, cx);
        let agent_store = cx.new(|_| AgentStore::new());
        let shell_ui = cx.new(|_| ShellUiStore::from_persisted(&Default::default()));
        cx.set_global(AgentStoreHandle(agent_store));
        cx.set_global(ShellUiHandle(shell_ui));
        HostRuntime::boot_for_test_with_pump(MinimalAgent::new_empty_isolated(), cx)
            .expect("host boot for test with pump");
        ShellActions::sync_active_plugins(cx);
        crate::app::wire_menu_commands(cx);
    });
    let mut shell_out = None;
    let (_root, _vcx) = cx.add_window_view(|window, cx| {
        let shell = cx.new(|cx| HarnessAppShell::new(window, cx));
        shell_out = Some(shell.clone());
        gpui_kit::base::Root::new(shell, window, cx)
    });
    shell_out.expect("HarnessAppShell initialized")
}

/// 启动全栈夹具：带泵界面 + 假模型 + 把隔离宿主指向该模型并安装线程。
///
/// 不绑定会话、不发送 `SyncPlugins`，避免第一批用例走进插件刷新路径。
pub fn boot_fullstack(
    cx: &mut TestAppContext,
) -> (Entity<HarnessAppShell>, VisualTestContext, FullstackHarness) {
    let model = FakeOpenAiModel::start();
    let shell = {
        let _ = MinimalAgent::ensure_isolated_zhuye_home_for_test();
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_global(PreferencesStore::load_from(None));
            cx.set_global(I18nState { locale: Locale::En });
            ThemeState::init(ThemePreference::Dark, true, UiPrefs::default(), None, cx);
            let agent_store = cx.new(|_| AgentStore::new());
            let shell_ui = cx.new(|_| ShellUiStore::from_persisted(&Default::default()));
            cx.set_global(AgentStoreHandle(agent_store));
            cx.set_global(ShellUiHandle(shell_ui));
            let agent = MinimalAgent::new_empty_isolated();
            point_agent_at_fake_model(&agent, model.base_url());
            HostRuntime::boot_for_test_with_pump(agent, cx).expect("host boot for test with pump");
            ShellActions::sync_active_plugins(cx);
            crate::app::wire_menu_commands(cx);
        });
        let mut shell_out = None;
        let (_root, _vcx) = cx.add_window_view(|window, cx| {
            let shell = cx.new(|cx| HarnessAppShell::new(window, cx));
            shell_out = Some(shell.clone());
            gpui_kit::base::Root::new(shell, window, cx)
        });
        shell_out.expect("HarnessAppShell initialized")
    };
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    let host = vcx.read(|cx| cx.global::<HostRuntime>().clone());
    let mut events = ScopedEventLog::subscribe(&host);
    host.agent.mark_install_started();
    host.block_on(host.agent.install_agent_thread());
    drive_fullstack_round(&mut vcx, &mut events);
    (
        shell,
        vcx,
        FullstackHarness {
            host,
            events,
            model,
            bound_workspaces: Mutex::new(Vec::new()),
        },
    )
}

/// 把隔离宿主的活动模型组指向本地假模型（OpenAI Chat Completions）。
pub fn point_agent_at_fake_model(agent: &MinimalAgent, base_url: &str) {
    let mut cfg = ZhuyeConfig::default();
    cfg.active.group = Some("fullstack".into());
    cfg.model_group.push(ModelGroupSection {
        id: "fullstack".into(),
        endpoint: "openai".into(),
        api_key: Some("sk-fullstack".into()),
        base_url: Some(base_url.to_string()),
        model: Some("fullstack-fake".into()),
        timeout_secs: Some(30),
        ..Default::default()
    });
    agent.set_cfg_for_test(cfg);
}
