//! 烛夜 GPUI 全局动作与菜单命令路由。

use gpui_kit::{App, Global, actions};

actions!(
    zhuye,
    [
        About,
        CheckUpdates,
        OpenSettings,
        CycleModel,
        CycleReasoning,
        NewAgent,
        Interrupt,
        ToggleSidebar,
        ToggleTerminal,
        WindowZoom,
        WindowMinimize,
        WindowCloseToTray,
        Quit,
        Cut,
        Copy,
        Paste,
        SelectAll,
        Undo,
        Redo
    ]
);

/// 菜单/托盘/快捷键动作语义标识（供 UI 壳层与控制器统一订阅）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuCommand {
    About,
    CheckUpdates,
    OpenSettings,
    CycleModel,
    CycleReasoning,
    NewAgent,
    Interrupt,
    ToggleSidebar,
    ToggleTerminal,
}

type MenuCommandHandler = Box<dyn Fn(MenuCommand, &mut App) + 'static>;

/// 注册在 `App` 上的菜单动作总控监听器。
#[derive(Default)]
pub struct MenuActionDispatcher {
    handlers: Vec<MenuCommandHandler>,
}

impl Global for MenuActionDispatcher {}

impl MenuActionDispatcher {
    /// 订阅来自系统菜单、托盘或全局快捷键的高层控制命令。
    pub fn on_command(cx: &mut App, handler: impl Fn(MenuCommand, &mut App) + 'static) {
        if !cx.has_global::<Self>() {
            cx.set_global(Self::default());
        }
        cx.global_mut::<Self>().handlers.push(Box::new(handler));
    }

    /// 广播一条菜单命令给所有已挂接的界面控制器。
    pub fn emit(command: MenuCommand, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let mut handlers = std::mem::take(&mut cx.global_mut::<Self>().handlers);
        for handler in &mut handlers {
            handler(command, cx);
        }
        if cx.has_global::<Self>() {
            let current = &mut cx.global_mut::<Self>().handlers;
            handlers.append(current);
            *current = handlers;
        }
    }
}
