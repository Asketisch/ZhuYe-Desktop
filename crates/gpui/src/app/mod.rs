//! 应用启动引导、全局状态初始化与主窗口调度。

pub mod runtime;

use gpui_kit::{
    App, AppContext, TitlebarOptions, Window, WindowBounds, WindowOptions, point, px, size,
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
pub fn bootstrap_app_state(
    window: Option<&mut Window>,
    cx: &mut App,
) -> Result<HostRuntime, String> {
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

    let runtime = HostRuntime::boot(cx).map_err(|e| format!("{e:#}"))?;
    crate::ui::nav::ShellActions::sync_active_plugins(cx);

    install_os_integration(locale, cx);
    wire_menu_commands(cx);
    Ok(runtime)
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
                use std::sync::atomic::{AtomicBool, Ordering};
                static IN_FLIGHT: AtomicBool = AtomicBool::new(false);
                if IN_FLIGHT.swap(true, Ordering::AcqRel) {
                    return;
                }
                struct ResetInFlight;
                impl Drop for ResetInFlight {
                    fn drop(&mut self) {
                        IN_FLIGHT.store(false, Ordering::Release);
                    }
                }
                let _guard = ResetInFlight;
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
                    let _guard = _guard;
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
                let current = cap.requested;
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
                crate::stores::session_effects::apply_effort_selection(next, cx);
                let locale = I18nState::current_locale(cx);
                let msg = t_vars("menu.reasoningCycled", locale, &[("level", &next_str)]);
                agent_store.0.update(cx, |s, cx| {
                    s.push_toast(ToastKind::Info, msg, cx);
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

    // 注册完整图标资源集（含 list-chevrons-up-down / download / message-circle-plus 等 Lucide 扩展图标）。
    let app = gpui_kit::application().with_assets(gpui_kit::assets::AllAssets);
    install_reopen_handler(&app);

    app.run(|cx| {
        // 修复原因/依据:此前固定原点 (120, 80) 与尺寸 1280×840，在 1280×800 等小屏下会裁切右侧与底边。
        let win_size = match cx.primary_display() {
            Some(display) => {
                let db = display.bounds().size;
                let max_w = (f32::from(db.width) - 40.0).max(800.0);
                let max_h = (f32::from(db.height) - 60.0).max(600.0);
                size(px(1280.0_f32.min(max_w)), px(840.0_f32.min(max_h)))
            }
            None => size(px(1160.0), px(720.0)),
        };
        let win_bounds = gpui_kit::Bounds::centered(None, win_size, cx);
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
            let boot_res = bootstrap_app_state(Some(window), cx);
            window
                .observe_window_appearance(|window, cx| {
                    ThemeState::sync_system_appearance(Some(window), cx);
                })
                .detach();
            match boot_res {
                Ok(_) => {
                    configure_main_window_lifecycle(window, cx);
                    let inner = cx.new(|cx| crate::ui::HarnessAppShell::new(window, cx));
                    cx.new(|cx| gpui_kit::base::Root::new(inner, window, cx))
                }
                Err(msg) => {
                    tracing::error!(error = %msg, "宿主启动失败，显示降级错误页");
                    let cfg_path =
                        zhuye_config::default_config_path().map(|p| p.display().to_string());
                    let inner =
                        cx.new(|_| crate::ui::boot_error::BootErrorView::new(msg, cfg_path));
                    cx.new(|cx| gpui_kit::base::Root::new(inner, window, cx))
                }
            }
        }) {
            tracing::error!(error = %err, "打开主窗口失败");
        }
    });
}
