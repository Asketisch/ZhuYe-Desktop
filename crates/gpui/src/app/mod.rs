//! 应用启动引导、全局状态初始化与主窗口调度。

pub mod runtime;

use gpui_kit::{
    App, AppContext, TitlebarOptions, Window, WindowBounds, WindowOptions, bounds, point, px, size,
};
use zhuye_desktop_host::services;

use crate::i18n::{I18nState, t, t_vars};
use crate::os::actions::{MenuActionDispatcher, MenuCommand};
use crate::os::{configure_main_window_lifecycle, install_os_integration, install_reopen_handler};
use crate::stores::types::ToastKind;
use crate::stores::{
    AgentStore, AgentStoreHandle, BrowserStore, BrowserStoreHandle, EditorStore, EditorStoreHandle,
    PreferencesStore, ShellUiHandle, ShellUiStore,
};
use crate::theme::ThemeState;
use crate::ui::nav::NavController;

pub use runtime::HostRuntime;

/// 初始化核心全局状态、主题、语言、Store 实体与 OS 原生集成。
pub fn bootstrap_app_state(window: Option<&mut Window>, cx: &mut App) -> HostRuntime {
    gpui_kit::init(cx);

    PreferencesStore::ensure_global(cx);
    let prefs_snap = cx.global::<PreferencesStore>().snapshot();
    services::download::set_global_accel_options(prefs_snap.download_accel.clone());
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
    let initial_cef = zhuye_desktop_host::services::browser::cef_runtime_status();
    let browser_store = cx.new(|_| BrowserStore::with_initial_cef(initial_cef));

    cx.set_global(AgentStoreHandle(agent_store));
    cx.set_global(ShellUiHandle(shell_ui));
    cx.set_global(EditorStoreHandle(editor_store));
    cx.set_global(BrowserStoreHandle(browser_store));

    let runtime = HostRuntime::boot(cx).expect("zhuye host runtime failed to start");
    crate::ui::nav::ShellActions::sync_active_plugins(cx);

    install_os_integration(locale, cx);
    wire_menu_commands(cx);
    runtime
}

pub(crate) fn wire_menu_commands(cx: &mut App) {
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
                    let info_res = host.spawn(crate::os::updater::check_for_updates()).await;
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
                        store.push_toast(crate::stores::types::ToastKind::Info, msg, cx);
                    });
                })
                .detach();
            }
            // 导航/侧栏/终端/新会话/中断命令由 `ui::HarnessAppShell` 统一订阅处理，避免重复触发与状态反转。
            MenuCommand::OpenSettings
            | MenuCommand::ToggleSidebar
            | MenuCommand::ToggleTerminal
            | MenuCommand::NewAgent
            | MenuCommand::Interrupt => {}
            MenuCommand::CycleModel => {
                let (ids, current) = host.agent.read_cfg(|cfg| {
                    let ids = cfg
                        .model_group
                        .iter()
                        .map(|g| g.id.trim().to_string())
                        .filter(|id| !id.is_empty())
                        .collect::<Vec<_>>();
                    let cur = cfg
                        .active
                        .group
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    (ids, cur)
                });
                if ids.is_empty() {
                    let locale = I18nState::current_locale(cx);
                    agent_store.0.update(cx, |s, cx| {
                        s.push_toast(ToastKind::Warn, t("menu.noModelGroups", locale), cx);
                    });
                    return;
                }
                let next_id = match current
                    .as_deref()
                    .and_then(|cur| ids.iter().position(|id| id == cur))
                {
                    Some(idx) => ids[(idx + 1) % ids.len()].clone(),
                    None => ids[0].clone(),
                };
                if current.as_deref() == Some(next_id.as_str()) {
                    return;
                }
                cx.spawn(async move |cx| {
                    let next_label = next_id.clone();
                    let res = host
                        .spawn_agent(|agent| async move {
                            services::config::switch_active_group(&agent, &next_id).await
                        })
                        .await;
                    cx.update(|cx| match res {
                        Ok(Ok(())) => {
                            NavController::notify_model_config_changed(cx);
                            let locale = I18nState::current_locale(cx);
                            let msg = t_vars("menu.modelCycled", locale, &[("group", &next_label)]);
                            agent_store.0.update(cx, |s, cx| {
                                s.refresh_goal_from_host(&host.agent, cx);
                                s.push_toast(ToastKind::Info, msg, cx);
                            });
                        }
                        Ok(Err(e)) => {
                            agent_store
                                .0
                                .update(cx, |s, cx| s.push_toast(ToastKind::Error, e.msg, cx));
                        }
                        Err(e) => {
                            let err_s = e.to_string();
                            agent_store
                                .0
                                .update(cx, |s, cx| s.push_toast(ToastKind::Error, err_s, cx));
                        }
                    });
                })
                .detach();
            }
            MenuCommand::CycleReasoning => {
                let cap = services::effort::effort_capability(&host.agent);
                if cap.supported.is_empty() {
                    let locale = I18nState::current_locale(cx);
                    agent_store.0.update(cx, |s, cx| {
                        s.push_toast(ToastKind::Warn, t("menu.reasoningUnsupported", locale), cx);
                    });
                    return;
                }
                let current = agent_store
                    .0
                    .read(cx)
                    .state()
                    .session()
                    .and_then(|s| s.effort)
                    .map(|e| services::effort::effort_name(e).to_string())
                    .unwrap_or_else(|| services::effort::get_effort(&host.agent));
                let next_str = match cap
                    .supported
                    .iter()
                    .position(|lv| lv.eq_ignore_ascii_case(&current))
                {
                    Some(idx) => cap.supported[(idx + 1) % cap.supported.len()].clone(),
                    None => cap.supported[0].clone(),
                };
                let Ok(next) = services::effort::parse_effort(&next_str) else {
                    return;
                };
                cx.spawn(async move |cx| {
                    let level_label = next_str.clone();
                    let res = host
                        .spawn_agent(|agent| async move {
                            services::effort::set_effort_typed(&agent, next).await
                        })
                        .await;
                    cx.update(|cx| match res {
                        Ok(Ok(_)) => {
                            let locale = I18nState::current_locale(cx);
                            let msg =
                                t_vars("menu.reasoningCycled", locale, &[("level", &level_label)]);
                            agent_store.0.update(cx, |s, cx| {
                                s.sync_session_effort(next, cx);
                                s.push_toast(ToastKind::Info, msg, cx);
                            });
                        }
                        Ok(Err(e)) => {
                            agent_store
                                .0
                                .update(cx, |s, cx| s.push_toast(ToastKind::Error, e.msg, cx));
                        }
                        Err(e) => {
                            let err_s = e.to_string();
                            agent_store
                                .0
                                .update(cx, |s, cx| s.push_toast(ToastKind::Error, err_s, cx));
                        }
                    });
                })
                .detach();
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

    // 注册完整图标资源集（含 list-chevrons-up-down / download / message-circle-plus 等 Lucide 扩展图标）。
    let app = gpui_kit::application().with_assets(gpui_kit::assets::AllAssets);
    install_reopen_handler(&app);

    app.run(|cx| {
        let win_bounds = bounds(point(px(120.0), px(80.0)), size(px(1280.0), px(840.0)));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(win_bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("烛夜 ZhuYe".into()),
                appears_transparent: true,
                // 仅 macOS 在左侧显示系统红绿灯；Windows/Linux 使用标题栏右侧窗口控制按钮。
                traffic_light_position: cfg!(target_os = "macos")
                    .then(|| point(px(14.0), px(12.0))),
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
