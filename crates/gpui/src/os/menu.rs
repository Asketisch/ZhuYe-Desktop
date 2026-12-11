//! 原生应用菜单栏、Dock 右键菜单与全局快捷键绑定（对齐 `src-tauri/src/menu.rs`）。

#[cfg(target_os = "macos")]
use gpui_kit::SystemMenuType;
use gpui_kit::{Action, App, KeyBinding, Menu, MenuItem, OsAction};

use crate::i18n::Locale;
use crate::os::actions::{
    About, CheckUpdates, Copy, Cut, CycleModel, CycleReasoning, Interrupt, MenuActionDispatcher,
    MenuCommand, NewAgent, OpenSettings, Paste, Quit, Redo, SelectAll, ToggleSidebar,
    ToggleTerminal, Undo, WindowCloseToTray, WindowMinimize, WindowZoom,
};

struct MenuLabels {
    app_menu: &'static str,
    edit_menu: &'static str,
    composer_menu: &'static str,
    view_menu: &'static str,
    window_menu: &'static str,
    about: &'static str,
    check_updates: &'static str,
    settings: &'static str,
    #[cfg(target_os = "macos")]
    services: &'static str,
    quit: &'static str,
    undo: &'static str,
    redo: &'static str,
    cut: &'static str,
    copy: &'static str,
    paste: &'static str,
    select_all: &'static str,
    cycle_model: &'static str,
    cycle_reasoning: &'static str,
    new_agent: &'static str,
    interrupt: &'static str,
    toggle_sidebar: &'static str,
    toggle_terminal: &'static str,
    zoom: &'static str,
    minimize: &'static str,
    close: &'static str,
}

const LABELS_EN: MenuLabels = MenuLabels {
    app_menu: "ZhuYe",
    edit_menu: "Edit",
    composer_menu: "Composer",
    view_menu: "View",
    window_menu: "Window",
    about: "About ZhuYe",
    check_updates: "Check for Updates…",
    settings: "Settings…",
    #[cfg(target_os = "macos")]
    services: "Services",
    quit: "Quit ZhuYe",
    undo: "Undo",
    redo: "Redo",
    cut: "Cut",
    copy: "Copy",
    paste: "Paste",
    select_all: "Select All",
    cycle_model: "Cycle Model",
    cycle_reasoning: "Cycle Reasoning Effort",
    new_agent: "New Agent",
    interrupt: "Interrupt",
    toggle_sidebar: "Toggle Sidebar",
    toggle_terminal: "Toggle Terminal",
    zoom: "Zoom",
    minimize: "Minimize",
    close: "Close Window",
};

const LABELS_ZH_CN: MenuLabels = MenuLabels {
    app_menu: "烛夜 ZhuYe",
    edit_menu: "编辑",
    composer_menu: "组合器",
    view_menu: "视图",
    window_menu: "窗口",
    about: "关于烛夜 ZhuYe",
    check_updates: "检查更新…",
    settings: "设置…",
    #[cfg(target_os = "macos")]
    services: "服务",
    quit: "退出烛夜",
    undo: "撤销",
    redo: "重做",
    cut: "剪切",
    copy: "复制",
    paste: "粘贴",
    select_all: "全选",
    cycle_model: "切换模型",
    cycle_reasoning: "切换思考深度",
    new_agent: "新建智能体",
    interrupt: "中断",
    toggle_sidebar: "切换侧栏",
    toggle_terminal: "切换终端",
    zoom: "缩放",
    minimize: "最小化",
    close: "关闭窗口",
};

fn labels_for(locale: Locale) -> &'static MenuLabels {
    match locale {
        Locale::En => &LABELS_EN,
        Locale::ZhCn => &LABELS_ZH_CN,
    }
}

/// 构造全部原生菜单栏与 Dock 菜单（可在切换语言后重入重建）。
pub fn install_app_menus(locale: Locale, cx: &mut App) {
    let l = labels_for(locale);

    let app_submenu = Menu::new(l.app_menu).items([
        MenuItem::action(l.about, About),
        MenuItem::action(l.check_updates, CheckUpdates),
        MenuItem::action(l.settings, OpenSettings),
        MenuItem::separator(),
        #[cfg(target_os = "macos")]
        MenuItem::os_submenu(l.services, SystemMenuType::Services),
        #[cfg(target_os = "macos")]
        MenuItem::separator(),
        MenuItem::action(l.quit, Quit),
    ]);

    let edit_submenu = Menu::new(l.edit_menu).items([
        MenuItem::os_action(l.undo, Undo, OsAction::Undo),
        MenuItem::os_action(l.redo, Redo, OsAction::Redo),
        MenuItem::separator(),
        MenuItem::os_action(l.cut, Cut, OsAction::Cut),
        MenuItem::os_action(l.copy, Copy, OsAction::Copy),
        MenuItem::os_action(l.paste, Paste, OsAction::Paste),
        MenuItem::os_action(l.select_all, SelectAll, OsAction::SelectAll),
    ]);

    let composer_submenu = Menu::new(l.composer_menu).items([
        MenuItem::action(l.cycle_model, CycleModel),
        MenuItem::action(l.cycle_reasoning, CycleReasoning),
        MenuItem::separator(),
        MenuItem::action(l.new_agent, NewAgent),
        MenuItem::action(l.interrupt, Interrupt),
    ]);

    let view_submenu = Menu::new(l.view_menu).items([
        MenuItem::action(l.toggle_sidebar, ToggleSidebar),
        MenuItem::action(l.toggle_terminal, ToggleTerminal),
    ]);

    let window_submenu = Menu::new(l.window_menu).items([
        MenuItem::action(l.minimize, WindowMinimize),
        MenuItem::action(l.zoom, WindowZoom),
        MenuItem::separator(),
        MenuItem::action(l.close, WindowCloseToTray),
    ]);

    cx.set_menus([
        app_submenu,
        edit_submenu,
        composer_submenu,
        view_submenu,
        window_submenu,
    ]);

    cx.set_dock_menu(vec![
        MenuItem::action(l.new_agent, NewAgent),
        MenuItem::action(l.settings, OpenSettings),
    ]);

    crate::os::tray::rebuild_tray_menu(locale);
}

/// 绑定应用全局快捷键并注册根级 Action 处理函数。
pub fn install_keybindings_and_handlers(cx: &mut App) {
    let mut bindings = Vec::new();
    for (spec, action) in [
        ("secondary-,", Box::new(OpenSettings) as Box<dyn Action>),
        ("secondary-shift-m", Box::new(CycleModel)),
        ("secondary-shift-r", Box::new(CycleReasoning)),
        ("secondary-n", Box::new(NewAgent)),
        ("secondary-shift-i", Box::new(Interrupt)),
        ("secondary-b", Box::new(ToggleSidebar)),
        ("secondary-`", Box::new(ToggleTerminal)),
        ("secondary-q", Box::new(Quit)),
        ("secondary-w", Box::new(WindowCloseToTray)),
        ("secondary-m", Box::new(WindowMinimize)),
    ] {
        if let Ok(binding) = KeyBinding::load(spec, action, None, false, None, cx) {
            bindings.push(binding);
        }
    }
    cx.bind_keys(bindings);

    register_global_command(cx, |_: &About, cx| {
        activate_main(cx);
        MenuActionDispatcher::emit(MenuCommand::About, cx);
    });
    register_global_command(cx, |_: &CheckUpdates, cx| {
        activate_main(cx);
        MenuActionDispatcher::emit(MenuCommand::CheckUpdates, cx);
    });
    register_global_command(cx, |_: &OpenSettings, cx| {
        activate_main(cx);
        MenuActionDispatcher::emit(MenuCommand::OpenSettings, cx);
    });
    register_global_command(cx, |_: &CycleModel, cx| {
        MenuActionDispatcher::emit(MenuCommand::CycleModel, cx);
    });
    register_global_command(cx, |_: &CycleReasoning, cx| {
        MenuActionDispatcher::emit(MenuCommand::CycleReasoning, cx);
    });
    register_global_command(cx, |_: &NewAgent, cx| {
        activate_main(cx);
        MenuActionDispatcher::emit(MenuCommand::NewAgent, cx);
    });
    register_global_command(cx, |_: &Interrupt, cx| {
        MenuActionDispatcher::emit(MenuCommand::Interrupt, cx);
    });
    register_global_command(cx, |_: &ToggleSidebar, cx| {
        MenuActionDispatcher::emit(MenuCommand::ToggleSidebar, cx);
    });
    register_global_command(cx, |_: &ToggleTerminal, cx| {
        MenuActionDispatcher::emit(MenuCommand::ToggleTerminal, cx);
    });
    cx.on_action(|_: &WindowZoom, cx| {
        if let Some(handle) = cx.windows().first().copied() {
            let _ = handle.update(cx, |_, window, _| {
                window.zoom_window();
            });
        }
    });
    cx.on_action(|_: &WindowMinimize, cx| {
        if let Some(handle) = cx.windows().first().copied() {
            let _ = handle.update(cx, |_, window, _| {
                window.minimize_window();
            });
        }
    });
    cx.on_action(|_: &WindowCloseToTray, cx| {
        if cfg!(target_os = "macos") {
            cx.hide();
        } else if let Some(handle) = cx.windows().first().copied() {
            let _ = handle.update(cx, |_, window, _| {
                window.remove_window();
            });
        }
    });
    cx.on_action(|_: &Quit, cx| {
        cx.quit();
    });
}

fn register_global_command<A: Action>(cx: &mut App, handler: impl Fn(&A, &mut App) + 'static) {
    cx.on_action(handler);
}

fn activate_main(cx: &mut App) {
    cx.activate(true);
    if let Some(handle) = cx.windows().first().copied() {
        let _ = handle.update(cx, |_, window, _| {
            window.activate_window();
        });
    }
}
