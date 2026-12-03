//! 应用启动引导、全局状态初始化与主窗口调度。

pub mod runtime;

use gpui_kit::{
    App, AppContext, TitlebarOptions, Window, WindowBounds, WindowOptions, bounds, point, px, size,
};
use zhuye_desktop_host::services;
use zhuye_protocol::ReasoningEffortMirror;

use crate::i18n::{I18nState, t_vars};
use crate::os::actions::{MenuActionDispatcher, MenuCommand};
use crate::os::{configure_main_window_lifecycle, install_os_integration, install_reopen_handler};
use crate::stores::{
    AgentStore, AgentStoreHandle, EditorStore, EditorStoreHandle, PreferencesStore, ShellUiHandle,
    ShellUiStore,
};
use crate::theme::ThemeState;

pub use runtime::HostRuntime;

/// 初始化核心全局状态、主题、语言、Store 实体与 OS 原生集成。
pub fn bootstrap_app_state(window: Option<&mut Window>, cx: &mut App) -> HostRuntime {
    gpui_kit::init(cx);

    PreferencesStore::ensure_global(cx);
    let prefs_snap = cx.global::<PreferencesStore>().snapshot();
    let locale = cx.global::<PreferencesStore>().effective_locale();
    cx.set_global(I18nState { locale });

    ThemeState::init(
        prefs_snap.theme,
        prefs_snap.shell_ui.semantic,
        prefs_snap.ui_prefs.clone(),
        window,
        cx,
    );

    let agent_store = cx.new(|_| AgentStore::new());
    let shell_persisted = cx.global::<PreferencesStore>().snapshot().shell_ui;
    let shell_ui = cx.new(|_| ShellUiStore::from_persisted(&shell_persisted));
    let editor_store = cx.new(|_| EditorStore::new());

    cx.set_global(AgentStoreHandle(agent_store));
    cx.set_global(ShellUiHandle(shell_ui));
    cx.set_global(EditorStoreHandle(editor_store));

    let runtime = HostRuntime::boot(cx).expect("zhuye host runtime failed to start");

    install_os_integration(locale, cx);
    wire_menu_commands(cx);
    runtime
}

fn wire_menu_commands(cx: &mut App) {
    MenuActionDispatcher::on_command(cx, |cmd, cx| {
        let Some(shell) = cx.try_global::<ShellUiHandle>().cloned() else {
            return;
        };
        let Some(agent_store) = cx.try_global::<AgentStoreHandle>().cloned() else {
            return;
        };
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };

        match cmd {
            MenuCommand::About => {
                shell.0.update(cx, |s, cx| {
                    s.about_open = true;
                    cx.notify();
                });
            }
            MenuCommand::CheckUpdates => {
                cx.spawn(async move |cx| {
                    let info_res = host
                        .tokio
                        .spawn(crate::os::updater::check_for_updates())
                        .await;
                    agent_store.0.update(cx, |store, cx| {
                        let locale = I18nState::current_locale(cx);
                        let msg = match info_res {
                            Ok(info) if info.update_available => {
                                let ver = info.latest_version.unwrap_or_default();
                                t_vars("updater.available", locale, &[("version", &ver)])
                            }
                            Ok(info) => {
                                if let Some(err) = info.error {
                                    t_vars("updater.failed", locale, &[("err", &err)])
                                } else {
                                    t_vars(
                                        "updater.upToDate",
                                        locale,
                                        &[("version", &info.current_version)],
                                    )
                                }
                            }
                            Err(err) => {
                                let err_s = err.to_string();
                                t_vars("updater.failed", locale, &[("err", &err_s)])
                            }
                        };
                        crate::stores::reducer::push_toast(
                            &mut store.state,
                            crate::stores::types::ToastKind::Info,
                            msg,
                        );
                        cx.notify();
                    });
                })
                .detach();
            }
            MenuCommand::OpenSettings => {
                shell.0.update(cx, |s, cx| s.open_settings(None, cx));
            }
            MenuCommand::ToggleSidebar => {
                let next_rail = !shell.0.read(cx).rail_open;
                cx.global::<PreferencesStore>()
                    .update(|d| d.shell_ui.rail_open = next_rail);
                shell.0.update(cx, |s, cx| {
                    s.rail_open = next_rail;
                    s.auto_rail_collapsed = false;
                    cx.notify();
                });
            }
            MenuCommand::ToggleTerminal => {
                let next_term = !shell.0.read(cx).term_open;
                cx.global::<PreferencesStore>()
                    .update(|d| d.shell_ui.term_open = next_term);
                shell.0.update(cx, |s, cx| {
                    s.term_open = next_term;
                    cx.notify();
                });
            }
            MenuCommand::NewAgent => {
                agent_store
                    .0
                    .update(cx, |store, cx| store.clear_to_home(cx));
            }
            MenuCommand::Interrupt => {
                let agent = host.agent.clone();
                agent_store
                    .0
                    .update(cx, |store, _| store.interrupt(None, agent));
            }
            MenuCommand::CycleModel => {
                tracing::debug!("[zhuye-gpui] cycle model action dispatched");
            }
            MenuCommand::CycleReasoning => {
                let agent = host.agent.clone();
                let current = agent_store
                    .0
                    .read(cx)
                    .state
                    .session
                    .as_ref()
                    .and_then(|s| s.effort)
                    .unwrap_or(ReasoningEffortMirror::Low);
                let next = match current {
                    ReasoningEffortMirror::Low => ReasoningEffortMirror::Medium,
                    ReasoningEffortMirror::Medium => ReasoningEffortMirror::High,
                    ReasoningEffortMirror::High => ReasoningEffortMirror::XHigh,
                    ReasoningEffortMirror::XHigh => ReasoningEffortMirror::Max,
                    ReasoningEffortMirror::Max => ReasoningEffortMirror::Ultra,
                    ReasoningEffortMirror::Ultra => ReasoningEffortMirror::Low,
                };
                agent.clone().spawn_task(async move {
                    let _ = services::effort::set_effort_typed(&agent, next).await;
                });
            }
        }
    });
}

/// 启动纯 Rust GPUI 桌面应用主入口，并挂载完整 `HarnessAppShell` 工作台壳层。
pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .try_init()
        .ok();

    let app = gpui_kit::application().with_assets(gpui_kit::assets::Assets);
    install_reopen_handler(&app);

    app.run(|cx| {
        let win_bounds = bounds(point(px(120.0), px(80.0)), size(px(1280.0), px(840.0)));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(win_bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("烛夜 ZhuYe".into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(14.0), px(12.0))),
            }),
            ..Default::default()
        };

        if let Err(err) = gpui_kit::open_window(options, cx, |window, cx| {
            bootstrap_app_state(Some(window), cx);
            configure_main_window_lifecycle(window, cx);
            window
                .observe_window_appearance(|window, cx| {
                    ThemeState::sync_system_appearance(Some(window), cx);
                })
                .detach();
            let inner = cx.new(|cx| crate::ui::HarnessAppShell::new(window, cx));
            cx.new(|cx| gpui_kit::base::Root::new(inner, window, cx))
        }) {
            tracing::error!(error = %err, "打开主窗口失败");
        }
    });
}
