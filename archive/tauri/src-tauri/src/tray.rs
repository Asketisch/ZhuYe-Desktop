//! 系统托盘图标 (macOS-only)。
//!
//! 托盘结构：
//! - 左键单击 = 直接弹菜单 (`show_menu_on_left_click(true)`);
//! - 菜单项 = Show / Hide / Quit,click 后由 `handle_tray_menu_event` 派发;
//! - 图标彩色直出 (非 template,不走系统按外观着色 —— 明暗菜单栏都显示
//!   原色徽记)。
//!
//! 复用 `src-tauri/icons/icon32.png` 作为托盘图标 (32×32 彩色 RGBA,
//! 由 gen-icons.sh 从 zhuye-agent/res/clear-logo.png 推导)。
//!
//! 非 macOS 平台:托盘仅在 macOS 激活,Linux/Windows 下本文件的辅助
//! 函数与导入自然 dead —— 平台 stub 语义,抑制 dead_code/unused_imports
//! (CI ubuntu 实测)。

#![allow(dead_code, unused_imports)]

#[allow(unused_imports)]
use tauri::tray::TrayIcon;
use tauri::{
    AppHandle, Manager, Runtime,
    image::Image,
    menu::{Menu, MenuItemBuilder, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};

use crate::menu::MenuLocale;

/// 托盘 ID —— 单一托盘实例。
pub const TRAY_ID: &str = "zhuye-tray";

/// 菜单项 ID 常量。
pub const TRAY_SHOW: &str = "tray_show";
pub const TRAY_HIDE: &str = "tray_hide";
pub const TRAY_NEW_AGENT: &str = "tray_new_agent";
pub const TRAY_QUIT: &str = "tray_quit";

/// 构建并注册 macOS 系统托盘。
///
/// 仅 macOS 平台编译；其他平台此函数为 stub。
#[cfg(target_os = "macos")]
pub fn build_tray<R: Runtime>(app: &AppHandle<R>, locale: MenuLocale) -> tauri::Result<()> {
    let menu = build_tray_menu(app, locale)?;
    TrayIconBuilder::with_id(TRAY_ID)
        .menu(&menu)
        .tooltip("烛夜 ZhuYe")
        .show_menu_on_left_click(true)
        .icon(load_tray_icon()?)
        .on_menu_event(handle_tray_menu_event::<R>)
        .on_tray_icon_event(handle_tray_icon_event::<R>)
        .build(app)?;
    tracing::info!("[zhuye-gui] tray initialized");
    Ok(())
}

/// 非 macOS 平台 —— tray 模块整体为 no-op。`lib.rs` 仍调用此函数,不报错。
#[cfg(not(target_os = "macos"))]
pub fn build_tray<R: Runtime>(_app: &AppHandle<R>, _locale: MenuLocale) -> tauri::Result<()> {
    tracing::debug!("[zhuye-gui] tray: skipped (non-macOS platform)");
    Ok(())
}

/// 重建托盘菜单(语言切换时调用;非 macOS 为 no-op)。
#[cfg(target_os = "macos")]
pub fn rebuild_tray_menu<R: Runtime>(app: &AppHandle<R>, locale: MenuLocale) -> tauri::Result<()> {
    let menu = build_tray_menu(app, locale)?;
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        tray.set_menu(Some(menu))?;
    }
    Ok(())
}

/// 非 macOS 平台 —— 无托盘,重建为 no-op。
#[cfg(not(target_os = "macos"))]
pub fn rebuild_tray_menu<R: Runtime>(
    _app: &AppHandle<R>,
    _locale: MenuLocale,
) -> tauri::Result<()> {
    Ok(())
}

/// 构建托盘菜单 (Show / New Agent / Hide / --- / Quit)。
fn build_tray_menu<R: Runtime>(app: &AppHandle<R>, locale: MenuLocale) -> tauri::Result<Menu<R>> {
    let show =
        MenuItemBuilder::with_id(TRAY_SHOW, tray_label(locale, TrayLabel::Show)).build(app)?;
    let new_agent =
        MenuItemBuilder::with_id(TRAY_NEW_AGENT, tray_label(locale, TrayLabel::NewAgent))
            .build(app)?;
    let hide =
        MenuItemBuilder::with_id(TRAY_HIDE, tray_label(locale, TrayLabel::Hide)).build(app)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let quit =
        MenuItemBuilder::with_id(TRAY_QUIT, tray_label(locale, TrayLabel::Quit)).build(app)?;
    Menu::with_items(app, &[&show, &new_agent, &hide, &separator, &quit])
}

/// 托盘菜单项(用于按语言取文案)。
#[derive(Debug, Clone, Copy)]
pub enum TrayLabel {
    /// 显示窗口。
    Show,
    /// 新建智能体。
    NewAgent,
    /// 隐藏窗口。
    Hide,
    /// 退出应用。
    Quit,
}

/// 托盘菜单文案(随界面语言)。
fn tray_label(locale: MenuLocale, label: TrayLabel) -> &'static str {
    match (locale, label) {
        (MenuLocale::En, TrayLabel::Show) => "Show Window",
        (MenuLocale::En, TrayLabel::NewAgent) => "New Agent",
        (MenuLocale::En, TrayLabel::Hide) => "Hide Window",
        (MenuLocale::En, TrayLabel::Quit) => "Quit ZhuYe",
        (MenuLocale::ZhCn, TrayLabel::Show) => "显示窗口",
        (MenuLocale::ZhCn, TrayLabel::NewAgent) => "新建智能体",
        (MenuLocale::ZhCn, TrayLabel::Hide) => "隐藏窗口",
        (MenuLocale::ZhCn, TrayLabel::Quit) => "退出烛夜",
    }
}

/// 加载托盘图标 (32×32 彩色 RGBA PNG,非 template)。`include_bytes!` 在编译期嵌入。
fn load_tray_icon() -> tauri::Result<Image<'static>> {
    Image::from_bytes(include_bytes!("../icons/icon32.png"))
        .map_err(|e| tauri::Error::AssetNotFound(format!("tray icon: {e}")))
}

/// 托盘菜单 click 派发 —— `on_menu_event` 回调。
fn handle_tray_menu_event<R: Runtime>(app: &AppHandle<R>, event: tauri::menu::MenuEvent) {
    match event.id().as_ref() {
        TRAY_SHOW => show_main_window(app),
        TRAY_NEW_AGENT => {
            show_main_window(app);
            let _ = tauri::Emitter::emit(app, "tray-new-agent", ());
        }
        TRAY_HIDE => {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.hide();
            }
        }
        TRAY_QUIT => app.exit(0),
        _ => {}
    }
}

/// 托盘图标 click 事件 (备用)。当前用 `show_menu_on_left_click(true)` 接管左键,
/// 此函数只在其他鼠标按钮 (middle/right) 时进入。
fn handle_tray_icon_event<R: Runtime>(_tray: &TrayIcon<R>, event: TrayIconEvent) {
    if let TrayIconEvent::Click {
        button: MouseButton::Left,
        button_state: MouseButtonState::Up,
        ..
    } = event
    {
        // show_menu_on_left_click=true 时这里不会触发,保留作 fallback。
    }
}

/// 弹出并聚焦主窗口。
pub fn show_main_window<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}
