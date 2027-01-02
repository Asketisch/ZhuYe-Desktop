//! 进程内全栈测试夹具：带生产事件泵的启动入口、假模型与共享等待。
//!
//! 常规单测继续走 `boot_ui_harness`（`boot_for_test` + 手工喂事件）。
//! 平台插件推送由测试宿主经单线程 Tokio 转交，整个窗口只由测试线程推进。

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
    /// 本夹具绑定过的工作区别名（原文 + canonicalize），Drop 时按路径回收落盘会话。
    bound_workspaces: Mutex<Vec<PathBuf>>,
    /// 本用例独占的隔离工作区，随夹具存活到 Drop。
    _workspace: tempfile::TempDir,
    /// 全栈场景串行锁：模型发现缓存、插件语言包与会话目录由进程共享。
    _guard: std::sync::MutexGuard<'static, ()>,
}

// 模型发现缓存、插件语言包与会话目录由进程共享，场景之间串行，场景内允许多请求并发。
static SCENARIO: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl FullstackHarness {
    /// 记录本用例绑定的工作区，供结束时按路径删除会话。
    ///
    /// 同时记下原始临时路径与 canonicalize 结果：macOS 上 `/var` 是 `/private/var`
    /// 的符号链接，会话落盘常写原文，而 Drop 顺序会先删 TempDir，事后无法再 canonicalize。
    pub(crate) fn remember_workspace(&self, dir: &Path) {
        let mut bound = self
            .bound_workspaces
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        for alias in workspace_aliases(dir) {
            if !bound.iter().any(|item| item == &alias) {
                bound.push(alias);
            }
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
                    .is_some_and(|ws| workspace_matches_any(ws, &bound))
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

    /// 等待导航、宿主线程、前台状态三者绑定到同一会话。
    fn wait_bound(&mut self, vcx: &mut VisualTestContext, expected: Option<&str>) -> String {
        let mut bound = None;
        wait_until(vcx, &mut self.events, Some(&self.model), |vcx| {
            bound = vcx.read(|cx| {
                let sid = self.host.agent.bound_session_id()?.to_string();
                let nav = cx.global::<crate::ui::nav::NavHandle>().0.read(cx);
                let store = cx.global::<AgentStoreHandle>().0.read(cx);
                (expected.is_none_or(|id| id == sid)
                    && nav.active_session_id.as_deref() == Some(&sid)
                    && store.state().loaded_session_id() == Some(&sid))
                .then_some(sid)
            });
            bound.is_some()
        });
        bound.expect("已绑定会话")
    }
}

impl Drop for FullstackHarness {
    fn drop(&mut self) {
        self.cleanup_persisted_sessions();
    }
}

/// 收集工作区路径的可匹配别名：调用方传入的原文，以及目录仍存在时的 canonicalize 结果。
fn workspace_aliases(dir: &Path) -> Vec<PathBuf> {
    let mut aliases = vec![dir.to_path_buf()];
    if let Ok(canonical) = dir.canonicalize()
        && !aliases.iter().any(|item| item == &canonical)
    {
        aliases.push(canonical);
    }
    aliases
}

/// 会话工作区是否属于本夹具绑定目录。
///
/// 目录删除后 `canonicalize` 会失败，因此必须先按已记录的原文/规范路径做字符串对齐，
/// 不能只依赖事后解析符号链接。
fn workspace_matches_any(session_ws: &str, bound: &[PathBuf]) -> bool {
    let raw = Path::new(session_ws);
    if bound.iter().any(|alias| alias.as_path() == raw) {
        return true;
    }
    raw.canonicalize()
        .ok()
        .is_some_and(|canonical| bound.iter().any(|alias| alias == &canonical))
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
    let guard = SCENARIO.lock().unwrap_or_else(|err| err.into_inner());
    let _ = MinimalAgent::ensure_isolated_zhuye_home_for_test();
    let workspace = tempfile::tempdir().expect("全栈隔离工作区");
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
            agent.set_workspace(workspace.path().to_path_buf());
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
            _workspace: workspace,
            _guard: guard,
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
