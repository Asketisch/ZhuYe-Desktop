//! 应用菜单 (macOS 顶栏 / Windows 菜单栏 / Linux app menu)。
//!
//! 菜单结构：
//! - `enable_macos_default_menu(false)` 关闭 Tauri 默认菜单;
//! - 5 个 submenu: ZhuYe / Edit / Composer / View / Window;
//! - 每个菜单项 click → `app.emit("menu-<id>", ())` 通知前端,
//!   前端 reducer 按 id 决定后续动作 (cycle model / open settings / ...)。
//! - 4 个 inline accelerator: cycle_model / cycle_reasoning / new_agent / interrupt
//!   (M1.x → M3.x 阶段再做 13 个剩余的 settings 化快捷键)。
//!
//! ## 多语言
//!
//! 菜单 / 托盘文案随**界面语言**走(`MenuLocale`):前端设置页切语言后调
//! `zhuye_set_menu_locale`,后端重建菜单(标签表见 `MenuLabels`)。
//! 语言落 `~/.zhuye/desktop.json` 的 `menu_locale`,启动时读入 —— 重启
//! 直接是目标语言,没有「先英文后切换」的闪烁。
//!
//! 系统内建的编辑类项(Undo/Redo/Cut/Copy/Paste/Hide/Quit)走
//! `PredefinedMenuItem`,由操作系统按系统语言本地化,本文件不接管。

use tauri::{
    AppHandle, Emitter, Manager, Runtime, WindowEvent,
    menu::{Menu, MenuItemBuilder, PredefinedMenuItem, Submenu},
};

/// 原生菜单语言。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuLocale {
    /// 英文(缺省)。
    En,
    /// 简体中文。
    ZhCn,
}

impl MenuLocale {
    /// 从偏好值解析(缺省 / 不认识 → 英文)。
    pub fn from_prefs(raw: Option<&str>) -> Self {
        match raw {
            Some("zh-CN") | Some("zh") => MenuLocale::ZhCn,
            _ => MenuLocale::En,
        }
    }

    /// 偏好文件里落盘的字符串。
    pub fn as_str(self) -> &'static str {
        match self {
            MenuLocale::En => "en",
            MenuLocale::ZhCn => "zh-CN",
        }
    }

    /// 该语言下的菜单文案。
    fn labels(self) -> &'static MenuLabels {
        match self {
            MenuLocale::En => &MENU_LABELS_EN,
            MenuLocale::ZhCn => &MENU_LABELS_ZH_CN,
        }
    }
}

/// 菜单文案表(子菜单标题 + 全部自定义项)。
struct MenuLabels {
    /// 顶层 App 菜单标题(固定 "ZhuYe",品牌名不翻译)。
    app_menu: &'static str,
    /// 组合器菜单标题。
    composer_menu: &'static str,
    /// 视图菜单标题。
    view_menu: &'static str,
    /// 窗口菜单标题。
    window_menu: &'static str,
    /// 「关于」项。
    about: &'static str,
    /// 「检查更新」项。
    check_updates: &'static str,
    /// 「设置」项。
    settings: &'static str,
    /// 「切换模型」项。
    cycle_model: &'static str,
    /// 「切换思考深度」项。
    cycle_reasoning: &'static str,
    /// 「新建智能体」项。
    new_agent: &'static str,
    /// 「中断」项。
    interrupt: &'static str,
    /// 「切换侧栏」项。
    toggle_sidebar: &'static str,
    /// 「切换终端」项。
    toggle_terminal: &'static str,
    /// 「缩放」项。
    zoom: &'static str,
}

const MENU_LABELS_EN: MenuLabels = MenuLabels {
    app_menu: "ZhuYe",
    composer_menu: "Composer",
    view_menu: "View",
    window_menu: "Window",
    about: "About ZhuYe",
    check_updates: "Check for Updates…",
    settings: "Settings…",
    cycle_model: "Cycle Model",
    cycle_reasoning: "Cycle Reasoning Effort",
    new_agent: "New Agent",
    interrupt: "Interrupt",
    toggle_sidebar: "Toggle Sidebar",
    toggle_terminal: "Toggle Terminal",
    zoom: "Zoom",
};

const MENU_LABELS_ZH_CN: MenuLabels = MenuLabels {
    app_menu: "烛夜 ZhuYe",
    composer_menu: "组合器",
    view_menu: "视图",
    window_menu: "窗口",
    about: "关于烛夜 ZhuYe",
    check_updates: "检查更新…",
    settings: "设置…",
    cycle_model: "切换模型",
    cycle_reasoning: "切换思考深度",
    new_agent: "新建智能体",
    interrupt: "中断",
    toggle_sidebar: "切换侧栏",
    toggle_terminal: "切换终端",
    zoom: "缩放",
};

// ====== ZhuYe (App) 菜单 ======
pub const MENU_ABOUT: &str = "menu_about";
pub const MENU_CHECK_UPDATES: &str = "menu_check_updates";
pub const MENU_SETTINGS: &str = "menu_settings";
pub const MENU_QUIT: &str = "menu_quit";

// ====== Edit 菜单（PredefinedMenuItem）======
// Edit 菜单全部走 PredefinedMenuItem, 不需要自定义 id.

// ====== Composer 菜单 ======
pub const MENU_CYCLE_MODEL: &str = "menu_cycle_model";
pub const MENU_CYCLE_REASONING: &str = "menu_cycle_reasoning";
pub const MENU_NEW_AGENT: &str = "menu_new_agent";
pub const MENU_INTERRUPT: &str = "menu_interrupt";

// ====== View 菜单 ======
pub const MENU_TOGGLE_SIDEBAR: &str = "menu_toggle_sidebar";
pub const MENU_TOGGLE_TERMINAL: &str = "menu_toggle_terminal";

// ====== Window 菜单 ======
pub const MENU_ZOOM: &str = "menu_zoom";
// 注:Window 菜单的 Minimize 走 PredefinedMenuItem(系统内建行为,
// 无自定义 id / 事件分支),故没有 MENU_MINIMIZE 常量。

/// 全部**自定义**菜单项 id(与 `build_*` 里的 `MenuItemBuilder::with_id`
/// 一一对应;PredefinedMenuItem 不算)。`handle_menu_event` 必须对其中
/// 每一项都有分支 —— 单测据此做两侧互校(见本文件 `mod tests`)。
pub const CUSTOM_MENU_IDS: &[&str] = &[
    MENU_ABOUT,
    MENU_CHECK_UPDATES,
    MENU_SETTINGS,
    MENU_QUIT,
    MENU_CYCLE_MODEL,
    MENU_CYCLE_REASONING,
    MENU_NEW_AGENT,
    MENU_INTERRUPT,
    MENU_TOGGLE_SIDEBAR,
    MENU_TOGGLE_TERMINAL,
    MENU_ZOOM,
];

/// 构建完整应用菜单(按 locale 取文案)。
pub fn build_menu<R: Runtime>(app: &AppHandle<R>, locale: MenuLocale) -> tauri::Result<Menu<R>> {
    let zhuye_menu = build_zhuye_menu(app, locale)?;
    let edit = build_edit_menu(app)?;
    let composer = build_composer_menu(app, locale)?;
    let view = build_view_menu(app, locale)?;
    let window = build_window_menu(app, locale)?;
    Menu::with_items(app, &[&zhuye_menu, &edit, &composer, &view, &window])
}

fn build_zhuye_menu<R: Runtime>(
    app: &AppHandle<R>,
    locale: MenuLocale,
) -> tauri::Result<Submenu<R>> {
    let labels = locale.labels();
    let app_name = labels.app_menu;
    let about = MenuItemBuilder::with_id(MENU_ABOUT, labels.about).build(app)?;
    let check = MenuItemBuilder::with_id(MENU_CHECK_UPDATES, labels.check_updates).build(app)?;
    let settings = MenuItemBuilder::with_id(MENU_SETTINGS, labels.settings)
        .accelerator("CmdOrCtrl+,")
        .build(app)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let hide = PredefinedMenuItem::hide(app, Some(app_name))?;
    let hide_others = PredefinedMenuItem::hide_others(app, None)?;
    let show_all = PredefinedMenuItem::show_all(app, None)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let quit = PredefinedMenuItem::quit(app, None)?;
    Submenu::with_items(
        app,
        app_name,
        true,
        &[
            &about,
            &check,
            &settings,
            &sep,
            &hide,
            &hide_others,
            &show_all,
            &sep2,
            &quit,
        ],
    )
}

fn build_edit_menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Submenu<R>> {
    let undo = PredefinedMenuItem::undo(app, None)?;
    let redo = PredefinedMenuItem::redo(app, None)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let cut = PredefinedMenuItem::cut(app, None)?;
    let copy = PredefinedMenuItem::copy(app, None)?;
    let paste = PredefinedMenuItem::paste(app, None)?;
    let select_all = PredefinedMenuItem::select_all(app, None)?;
    Submenu::with_items(
        app,
        "Edit",
        true,
        &[&undo, &redo, &sep, &cut, &copy, &paste, &select_all],
    )
}

fn build_composer_menu<R: Runtime>(
    app: &AppHandle<R>,
    locale: MenuLocale,
) -> tauri::Result<Submenu<R>> {
    let labels = locale.labels();
    let cycle_model = MenuItemBuilder::with_id(MENU_CYCLE_MODEL, labels.cycle_model)
        .accelerator("CmdOrCtrl+Shift+M")
        .build(app)?;
    let cycle_reasoning = MenuItemBuilder::with_id(MENU_CYCLE_REASONING, labels.cycle_reasoning)
        .accelerator("CmdOrCtrl+Shift+R")
        .build(app)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let new_agent = MenuItemBuilder::with_id(MENU_NEW_AGENT, labels.new_agent)
        .accelerator("CmdOrCtrl+N")
        .build(app)?;
    let interrupt = MenuItemBuilder::with_id(MENU_INTERRUPT, labels.interrupt)
        .accelerator("CmdOrCtrl+Shift+I")
        .build(app)?;
    Submenu::with_items(
        app,
        labels.composer_menu,
        true,
        &[&cycle_model, &cycle_reasoning, &sep, &new_agent, &interrupt],
    )
}

fn build_view_menu<R: Runtime>(
    app: &AppHandle<R>,
    locale: MenuLocale,
) -> tauri::Result<Submenu<R>> {
    let labels = locale.labels();
    let toggle_sidebar = MenuItemBuilder::with_id(MENU_TOGGLE_SIDEBAR, labels.toggle_sidebar)
        .accelerator("CmdOrCtrl+B")
        .build(app)?;
    let toggle_terminal = MenuItemBuilder::with_id(MENU_TOGGLE_TERMINAL, labels.toggle_terminal)
        .accelerator("CmdOrCtrl+`")
        .build(app)?;
    Submenu::with_items(
        app,
        labels.view_menu,
        true,
        &[&toggle_sidebar, &toggle_terminal],
    )
}

fn build_window_menu<R: Runtime>(
    app: &AppHandle<R>,
    locale: MenuLocale,
) -> tauri::Result<Submenu<R>> {
    let labels = locale.labels();
    let minimize = PredefinedMenuItem::minimize(app, None)?;
    let zoom = MenuItemBuilder::with_id(MENU_ZOOM, labels.zoom).build(app)?;
    let close = PredefinedMenuItem::close_window(app, None)?;
    Submenu::with_items(app, labels.window_menu, true, &[&minimize, &zoom, &close])
}

/// 菜单 click 派发 —— Tauri builder `.on_menu_event(handle_menu_event)` 调用。
pub fn handle_menu_event<R: Runtime>(app: &AppHandle<R>, event: tauri::menu::MenuEvent) {
    let id = event.id().as_ref();
    match id {
        MENU_ABOUT => {
            // 弹出主窗口并 emit about 事件,前端决定如何展示 (modal / new window)。
            show_main_window(app);
            let _ = app.emit("menu-about", ());
        }
        MENU_CHECK_UPDATES => {
            show_main_window(app);
            let _ = app.emit("menu-check-updates", ());
        }
        MENU_SETTINGS => {
            show_main_window(app);
            let _ = app.emit("menu-settings", ());
        }
        MENU_CYCLE_MODEL => {
            let _ = app.emit("menu-cycle-model", ());
        }
        MENU_CYCLE_REASONING => {
            let _ = app.emit("menu-cycle-reasoning", ());
        }
        MENU_NEW_AGENT => {
            let _ = app.emit("menu-new-agent", ());
        }
        MENU_INTERRUPT => {
            let _ = app.emit("menu-interrupt", ());
        }
        MENU_TOGGLE_SIDEBAR => {
            let _ = app.emit("menu-toggle-sidebar", ());
        }
        MENU_TOGGLE_TERMINAL => {
            let _ = app.emit("menu-toggle-terminal", ());
        }
        MENU_ZOOM => {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.maximize();
            }
        }
        MENU_QUIT => {
            app.exit(0);
        }
        _ => {
            tracing::debug!("[zhuye-gui] menu: unhandled id={id}");
        }
    }
}

/// 弹出并聚焦主窗口 (tray.rs 与 menu.rs 共用)。
fn show_main_window<R: Runtime>(app: &AppHandle<R>) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// macOS close-to-tray:拦截 CloseRequested,隐藏而不是退出。
///
/// 只有 macOS 关闭按钮触发 hide;Windows / Linux 行为保持默认 (直接退出)。
/// 由 `lib.rs` 的 `.on_window_event(...)` 闭包调用。
pub fn handle_close_to_tray<R: Runtime>(window: &tauri::Window<R>, event: &WindowEvent) {
    if window.label() != "main" {
        return;
    }
    #[cfg(target_os = "macos")]
    if let WindowEvent::CloseRequested { api, .. } = event {
        api.prevent_close();
        let _ = window.hide();
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window; // silence unused
        let _ = event;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    use tauri::Listener;
    use tauri::menu::MenuId;
    use tauri::test::{mock_builder, mock_context, noop_assets};

    /// 不发前端事件、而走窗口/应用动作的 id(有 match 分支,但无 emit)。
    const NON_EMITTING_IDS: &[&str] = &[MENU_QUIT, MENU_ZOOM];

    /// 自定义 id → 期望发出的前端事件名(menu.rs 的接线约定:
    /// 菜单点击 → `app.emit("menu-<kebab>")` → 前端 reducer)。
    fn expected_event(id: &str) -> Option<&'static str> {
        Some(match id {
            MENU_ABOUT => "menu-about",
            MENU_CHECK_UPDATES => "menu-check-updates",
            MENU_SETTINGS => "menu-settings",
            MENU_CYCLE_MODEL => "menu-cycle-model",
            MENU_CYCLE_REASONING => "menu-cycle-reasoning",
            MENU_NEW_AGENT => "menu-new-agent",
            MENU_INTERRUPT => "menu-interrupt",
            MENU_TOGGLE_SIDEBAR => "menu-toggle-sidebar",
            MENU_TOGGLE_TERMINAL => "menu-toggle-terminal",
            _ => return None,
        })
    }

    #[test]
    fn every_custom_menu_id_is_either_emitting_or_a_registered_action() {
        // muda 的菜单构建绑定主线程(lib 测试线程建不了菜单,macOS 实测
        // `MenuChild can only be created on the main thread`),所以「构建出的
        // 菜单 ↔ 常量表」的互校走不了运行时;退而锁死等价不变量:
        // CUSTOM_MENU_IDS 里的每个 id 要么有事件映射(expected_event),
        // 要么显式登记为窗口动作 —— 新增菜单项忘了接分支(只进常量表)
        // 会在此立刻暴露,而不是运行期落进 `_ => debug!` 的静默兜底。
        let mut unaccounted = Vec::new();
        for id in CUSTOM_MENU_IDS {
            if expected_event(id).is_none() && !NON_EMITTING_IDS.contains(id) {
                unaccounted.push(*id);
            }
        }
        assert!(
            unaccounted.is_empty(),
            "以下菜单常量既没有事件分支也没有登记为窗口动作(死常量或漏接线): {unaccounted:?}"
        );
    }

    #[test]
    fn every_emitting_menu_id_fires_its_frontend_event() {
        let app = mock_builder()
            .build(mock_context(noop_assets()))
            .expect("mock app");

        let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        for id in CUSTOM_MENU_IDS {
            if let Some(event_name) = expected_event(id) {
                let sink = seen.clone();
                let name = event_name.to_string();
                app.listen(event_name, move |_event| {
                    sink.lock().unwrap().push(name.clone());
                });
            }
        }

        for id in CUSTOM_MENU_IDS {
            let Some(want) = expected_event(id) else {
                continue;
            };
            seen.lock().unwrap().clear();
            handle_menu_event(
                app.handle(),
                tauri::menu::MenuEvent {
                    id: MenuId::new(*id),
                },
            );
            let got = seen.lock().unwrap().clone();
            assert_eq!(
                got,
                vec![want.to_string()],
                "菜单项 {id} 的点击应恰好发出一个 {want} 事件"
            );
        }
    }

    // ====== 多语言 ======

    #[test]
    fn menu_locale_parses_from_prefs_with_english_default() {
        assert_eq!(MenuLocale::from_prefs(Some("zh-CN")), MenuLocale::ZhCn);
        assert_eq!(MenuLocale::from_prefs(Some("zh")), MenuLocale::ZhCn);
        assert_eq!(MenuLocale::from_prefs(Some("en")), MenuLocale::En);
        // 缺省 / 不认识 → 英文(不猜系统语言,避免与界面语言不一致)。
        assert_eq!(MenuLocale::from_prefs(None), MenuLocale::En);
        assert_eq!(MenuLocale::from_prefs(Some("fr-FR")), MenuLocale::En);
    }

    #[test]
    fn every_custom_menu_item_has_a_label_in_both_locales() {
        // 新增菜单项漏加译文 → 这里立刻暴露(两语言都必须非空)。
        for locale in [MenuLocale::En, MenuLocale::ZhCn] {
            let labels = locale.labels();
            let all = [
                ("about", labels.about),
                ("check_updates", labels.check_updates),
                ("settings", labels.settings),
                ("cycle_model", labels.cycle_model),
                ("cycle_reasoning", labels.cycle_reasoning),
                ("new_agent", labels.new_agent),
                ("interrupt", labels.interrupt),
                ("toggle_sidebar", labels.toggle_sidebar),
                ("toggle_terminal", labels.toggle_terminal),
                ("zoom", labels.zoom),
                ("app_menu", labels.app_menu),
                ("composer_menu", labels.composer_menu),
                ("view_menu", labels.view_menu),
                ("window_menu", labels.window_menu),
            ];
            for (name, text) in all {
                assert!(!text.trim().is_empty(), "{locale:?} 的菜单文案 {name} 为空");
            }
        }
    }

    #[test]
    fn chinese_labels_are_translated_not_english() {
        // 中文语言包不能是英文的复制品(防「加了 zh 但忘了翻译」)。
        let en = MenuLocale::En.labels();
        let zh = MenuLocale::ZhCn.labels();
        assert_ne!(zh.settings, en.settings);
        assert_ne!(zh.toggle_sidebar, en.toggle_sidebar);
        assert_ne!(zh.new_agent, en.new_agent);
        assert_ne!(zh.composer_menu, en.composer_menu);
        assert_ne!(zh.view_menu, en.view_menu);
        assert_ne!(zh.window_menu, en.window_menu);
    }
}
