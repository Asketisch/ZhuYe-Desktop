//! 进程内全栈测试夹具：带生产事件泵的启动入口、假模型与共享等待。
//!
//! 常规单测继续走 `boot_ui_harness`（`boot_for_test` + 手工喂事件）。
//! 本模块不把插件刷新设为默认路径：隔离安装与会话绑定后的插件事件会触发
//! `spawn_blocking` 刷新，可能从阻塞线程唤醒测试调度器。

mod fake_model;
mod wait;

#[cfg(test)]
mod tests;

use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext, px};
use zhuye_config::ZhuyeConfig;
use zhuye_config::schema::ModelGroupSection;
use zhuye_desktop_host::state::MinimalAgent;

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
