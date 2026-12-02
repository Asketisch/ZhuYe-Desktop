//! 操作系统原生集成门面（菜单、Dock 徽记/唤醒、托盘、close-to-tray、文件对话框、系统通知与 OTA 探测）。

pub mod actions;
pub mod dialogs;
pub mod dock;
pub mod menu;
pub mod pasteboard;
pub mod tray;
pub mod updater;

use std::time::Duration;

use gpui_kit::{App, SystemNotification, SystemNotificationAction, Window};

use crate::i18n::Locale;

/// 安装窗口级 close-to-tray（macOS 关闭按钮仅隐藏，点击 Dock 图标通过 `on_reopen` 唤回）。
pub fn configure_main_window_lifecycle(window: &mut Window, cx: &mut App) {
    window.on_window_should_close(cx, |_window, cx| {
        if cfg!(target_os = "macos") {
            cx.hide();
            false
        } else {
            true
        }
    });
}

/// 安装应用启动期 OS 集成（原生菜单、快捷键、托盘与事件轮询任务、清理 Dock 徽标）。
pub fn install_os_integration(locale: Locale, cx: &mut App) {
    dock::set_dock_badge(None);
    menu::install_keybindings_and_handlers(cx);
    menu::install_app_menus(locale, cx);
    tray::install_tray(locale);

    // 每 120ms 非阻塞清空一次 tray_icon / global_hotkey 跨线程通道。
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            cx.update(|cx| {
                tray::poll_tray_and_hotkeys(cx);
            });
        }
    })
    .detach();
}

/// 绑定 macOS Dock `on_reopen` 唤回主窗口回调。
pub fn install_reopen_handler(app: &gpui_kit::Application) {
    app.on_reopen(|cx| {
        cx.activate(true);
        if let Some(handle) = cx.windows().first().copied() {
            let _ = handle.update(cx, |_, window, _| {
                window.activate_window();
            });
        }
    });
}

/// 发送一条原生系统通知（基于 `gpui_kit::App::show_system_notification`）。
pub fn send_system_notification(tag: &str, title: &str, body: &str, cx: &mut App) {
    cx.show_system_notification(SystemNotification {
        tag: tag.to_string().into(),
        title: title.to_string().into(),
        body: body.to_string().into(),
        actions: Vec::<SystemNotificationAction>::new(),
    });
}
