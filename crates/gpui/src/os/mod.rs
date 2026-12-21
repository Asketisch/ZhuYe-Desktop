//! 操作系统原生集成门面（菜单、Dock 徽记/唤醒、托盘、close-to-tray、文件对话框、系统通知与 OTA 探测）。

pub mod actions;
pub mod deep_link;
pub mod dialogs;
pub mod dock;
pub mod keymaps;
pub mod menu;
pub mod pasteboard;
pub mod tray;
pub mod updater;

use gpui_kit::{App, SystemNotification, SystemNotificationAction, Window};

use crate::i18n::Locale;

/// 安全打开外部浏览器链接（仅放行 `http://` 与 `https://` 协议并拦截控制字符，防自定义 URI scheme 注入）。
pub fn open_safe_external_url(raw: &str, cx: &mut App) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        tracing::warn!("拒绝打开包含空白或控制字符的外部 URL");
        return false;
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        tracing::warn!(url = trimmed, "拒绝打开无法解析的外部 URL");
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        tracing::warn!(
            scheme = parsed.scheme(),
            "安全策略拒绝通过系统浏览器打开非 HTTP(S) URL"
        );
        return false;
    }
    cx.open_url(parsed.as_str());
    true
}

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

    // 事件驱动等待 tray_icon / global_hotkey 推送通知（空闲期 0Hz 零唤醒）。
    cx.spawn(async move |cx| {
        loop {
            tray::wait_tray_or_hotkey_event().await;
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
