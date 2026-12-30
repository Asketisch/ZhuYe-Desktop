//! 系统托盘图标与全局快捷键（macOS 托盘彩色徽记 + `Cmd/Ctrl+Shift+Space` 呼出窗口）。

use crate::i18n::Locale;

/// 托盘源图紧贴裁剪后的默认 Retina 像素高度（约 3× 21pt 菜单栏高度）。
#[cfg(any(target_os = "macos", test))]
const TRAY_ICON_PIXEL_HEIGHT: u32 = 64;

/// macOS 顶栏状态图标目标展示高度（pt），充分利用 22–24pt 菜单栏空间。
#[cfg(target_os = "macos")]
const TRAY_MACOS_POINT_HEIGHT: f64 = 21.0;

/// 从 `clear-logo.png` 裁剪外围透明/半透明杂边（alpha > 16），按原始宽高比缩放到目标像素高度。
#[cfg(any(target_os = "macos", test))]
pub(crate) fn load_cropped_clear_logo_rgba(
    bytes: &[u8],
    target_height: u32,
) -> anyhow::Result<(Vec<u8>, u32, u32)> {
    crate::widgets::crop_rgba_tight(bytes, target_height)
}

#[cfg(target_os = "macos")]
static TRAY_WAKE: tokio::sync::Notify = tokio::sync::Notify::const_new();

#[cfg(target_os = "macos")]
mod imp {
    use std::cell::RefCell;

    use parking_lot::Mutex;

    use global_hotkey::hotkey::{Code, HotKey, Modifiers};
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
    use objc2::rc::{Retained, autoreleasepool};
    use objc2::runtime::AnyObject;
    use objc2::{Encode, Encoding, MainThreadMarker, msg_send};
    use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

    use super::{TRAY_ICON_PIXEL_HEIGHT, TRAY_MACOS_POINT_HEIGHT, load_cropped_clear_logo_rgba};
    use crate::i18n::Locale;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct ObjCCgSize {
        width: f64,
        height: f64,
    }

    // 与 AppKit 64 位 NSSize/CGSize 的 ObjC 类型编码 `{CGSize=dd}` 对齐。
    unsafe impl Encode for ObjCCgSize {
        const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
    }

    pub const TRAY_SHOW: &str = "tray_show";
    pub const TRAY_HIDE: &str = "tray_hide";
    pub const TRAY_NEW_AGENT: &str = "tray_new_agent";
    pub const TRAY_QUIT: &str = "tray_quit";

    static MENU_QUEUE: Mutex<Vec<MenuEvent>> = Mutex::new(Vec::new());
    static HOTKEY_QUEUE: Mutex<Vec<GlobalHotKeyEvent>> = Mutex::new(Vec::new());

    struct TrayHolder {
        tray: TrayIcon,
        toggle_hotkey: Option<(GlobalHotKeyManager, HotKey)>,
    }

    thread_local! {
        static TRAY_HOLDER: RefCell<Option<TrayHolder>> = const { RefCell::new(None) };
    }

    #[derive(Clone, Copy)]
    enum TrayLabel {
        Show,
        NewAgent,
        Hide,
        Quit,
    }

    fn tray_label(locale: Locale, label: TrayLabel) -> &'static str {
        match (locale, label) {
            (Locale::En, TrayLabel::Show) => "Show Window",
            (Locale::En, TrayLabel::NewAgent) => "New Agent",
            (Locale::En, TrayLabel::Hide) => "Hide Window",
            (Locale::En, TrayLabel::Quit) => "Quit ZhuYe",
            (Locale::ZhCn, TrayLabel::Show) => "显示窗口",
            (Locale::ZhCn, TrayLabel::NewAgent) => "新建智能体",
            (Locale::ZhCn, TrayLabel::Hide) => "隐藏窗口",
            (Locale::ZhCn, TrayLabel::Quit) => "退出烛夜",
        }
    }

    fn build_tray_menu(locale: Locale) -> anyhow::Result<Menu> {
        let menu = Menu::new();
        let show = MenuItem::with_id(
            MenuId::new(TRAY_SHOW),
            tray_label(locale, TrayLabel::Show),
            true,
            None,
        );
        let new_agent = MenuItem::with_id(
            MenuId::new(TRAY_NEW_AGENT),
            tray_label(locale, TrayLabel::NewAgent),
            true,
            None,
        );
        let hide = MenuItem::with_id(
            MenuId::new(TRAY_HIDE),
            tray_label(locale, TrayLabel::Hide),
            true,
            None,
        );
        let sep = PredefinedMenuItem::separator();
        let quit = MenuItem::with_id(
            MenuId::new(TRAY_QUIT),
            tray_label(locale, TrayLabel::Quit),
            true,
            None,
        );
        menu.append_items(&[&show, &new_agent, &hide, &sep, &quit])?;
        Ok(menu)
    }

    fn load_tray_icon() -> anyhow::Result<(Icon, f64, f64)> {
        let bytes = include_bytes!("../../../../zhuye-agent/res/clear-logo.png");
        let (rgba, w, h) = load_cropped_clear_logo_rgba(bytes, TRAY_ICON_PIXEL_HEIGHT)?;
        let pt_h = TRAY_MACOS_POINT_HEIGHT;
        let pt_w = (w as f64 / h.max(1) as f64) * pt_h;
        Ok((Icon::from_rgba(rgba, w, h)?, pt_w, pt_h))
    }

    fn apply_macos_status_icon_size(tray: &TrayIcon, pt_w: f64, pt_h: f64) {
        let Some(_mtm) = MainThreadMarker::new() else {
            return;
        };
        let Some(item) = tray.ns_status_item() else {
            return;
        };
        let item_ptr = std::ptr::from_ref(&**item).cast::<AnyObject>();
        autoreleasepool(|_| {
            // 安全说明：`MainThreadMarker` 已校验主线程，`msg_send!` 以 `Retained` 持有 AppKit 对象防悬垂释放。
            unsafe {
                let Some(button): Option<Retained<AnyObject>> = msg_send![item_ptr, button] else {
                    return;
                };
                let Some(image): Option<Retained<AnyObject>> = msg_send![&button, image] else {
                    return;
                };
                let target_size = ObjCCgSize {
                    width: pt_w,
                    height: pt_h,
                };
                let (): () = msg_send![&*image, setSize: target_size];
                let (): () = msg_send![&*button, setImage: &*image];
            }
        });
        // `tray-icon` 内部仅在 set_tooltip / set_icon 等入口触发 TrayTarget 尺寸同步。
        let _ = tray.set_tooltip(Some("烛夜 ZhuYe"));
    }

    pub fn install(locale: Locale) {
        let Some(_mtm) = MainThreadMarker::new() else {
            return;
        };
        autoreleasepool(|_| {
            TRAY_HOLDER.with(|slot| {
                if slot.borrow().is_some() {
                    return;
                }
                let Ok(menu) = build_tray_menu(locale) else {
                    return;
                };
                let Ok((icon, pt_w, pt_h)) = load_tray_icon() else {
                    return;
                };
                let Ok(tray) = TrayIconBuilder::new()
                    .with_menu(Box::new(menu))
                    .with_tooltip("烛夜 ZhuYe")
                    .with_menu_on_left_click(true)
                    .with_icon(icon)
                    .build()
                else {
                    return;
                };
                apply_macos_status_icon_size(&tray, pt_w, pt_h);
                let toggle_hotkey = GlobalHotKeyManager::new().ok().and_then(|mgr| {
                    // keyboard-types 0.8 起 `SUPER` 已按规范废弃，统一用 `META`（macOS 的 Command 键）。
                    let hk = HotKey::new(Some(Modifiers::META | Modifiers::SHIFT), Code::Space);
                    mgr.register(hk).ok().map(|()| (mgr, hk))
                });
                if toggle_hotkey.is_some() {
                    tracing::info!("[zhuye-gpui] registered global hotkey Cmd+Shift+Space");
                }
                // muda 0.22 起事件处理器为 `Arc<dyn Fn(MenuEvent) + Send + Sync>`。
                MenuEvent::set_event_handler(Some(std::sync::Arc::new(|ev: MenuEvent| {
                    MENU_QUEUE.lock().push(ev);
                    super::TRAY_WAKE.notify_one();
                })));
                GlobalHotKeyEvent::set_event_handler(Some(|ev| {
                    HOTKEY_QUEUE.lock().push(ev);
                    super::TRAY_WAKE.notify_one();
                }));
                *slot.borrow_mut() = Some(TrayHolder {
                    tray,
                    toggle_hotkey,
                });
            });
        });
    }

    pub fn rebuild(locale: Locale) {
        let Some(_mtm) = MainThreadMarker::new() else {
            return;
        };
        autoreleasepool(|_| {
            TRAY_HOLDER.with(|slot| {
                let guard = slot.borrow();
                let Some(holder) = guard.as_ref() else {
                    return;
                };
                if let Ok(menu) = build_tray_menu(locale) {
                    holder.tray.set_menu(Some(Box::new(menu)));
                }
            });
        });
    }

    pub fn poll_events(cx: &mut gpui_kit::App) {
        let menu_events: Vec<MenuEvent> = std::mem::take(&mut *MENU_QUEUE.lock());
        for ev in menu_events {
            match ev.id().as_ref() {
                TRAY_SHOW => {
                    cx.activate(true);
                    if let Some(w) = cx.windows().first().copied() {
                        let _ = w.update(cx, |_, window, _| window.activate_window());
                    }
                }
                TRAY_NEW_AGENT => {
                    cx.activate(true);
                    if let Some(w) = cx.windows().first().copied() {
                        let _ = w.update(cx, |_, window, _| window.activate_window());
                    }
                    crate::os::actions::MenuActionDispatcher::emit(
                        crate::os::actions::MenuCommand::NewAgent,
                        cx,
                    );
                }
                TRAY_HIDE => cx.hide(),
                TRAY_QUIT => cx.quit(),
                _ => {}
            }
        }
        let hotkey_id = TRAY_HOLDER.with(|slot| {
            slot.borrow()
                .as_ref()
                .and_then(|h| h.toggle_hotkey.as_ref().map(|(_, hk)| hk.id()))
        });
        let hotkey_events: Vec<GlobalHotKeyEvent> = std::mem::take(&mut *HOTKEY_QUEUE.lock());
        for ev in hotkey_events {
            if Some(ev.id) == hotkey_id
                && ev.state == HotKeyState::Pressed
                && let Some(w) = cx.windows().first().copied()
            {
                let mut should_hide = false;
                let _ = w.update(cx, |_, window, cx| {
                    if window.is_window_active() {
                        should_hide = true;
                    } else {
                        cx.activate(true);
                        window.activate_window();
                    }
                });
                if should_hide {
                    cx.hide();
                }
            }
        }
    }
}

/// 在桌面主线程初始化托盘图标与全局快捷键（非 macOS 为 no-op）。
pub fn install_tray(locale: Locale) {
    #[cfg(target_os = "macos")]
    imp::install(locale);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = locale;
    }
}

/// 根据当前语言重建托盘菜单。
pub fn rebuild_tray_menu(locale: Locale) {
    #[cfg(target_os = "macos")]
    imp::rebuild(locale);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = locale;
    }
}

/// 事件驱动等待托盘菜单或全局快捷键通知（空闲期 0Hz 零轮询；非 macOS 永久挂起等待退出）。
pub async fn wait_tray_or_hotkey_event() {
    #[cfg(target_os = "macos")]
    TRAY_WAKE.notified().await;
    #[cfg(not(target_os = "macos"))]
    std::future::pending::<()>().await;
}

/// 轮询托盘菜单与全局快捷键事件（由应用主循环轻量驱动）。
pub fn poll_tray_and_hotkeys(cx: &mut gpui_kit::App) {
    #[cfg(target_os = "macos")]
    imp::poll_events(cx);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = cx;
    }
}

#[cfg(test)]
mod tests {
    use super::load_cropped_clear_logo_rgba;

    #[test]
    fn clear_logo_crop_trims_transparent_halo_and_preserves_alpha() {
        let bytes = include_bytes!("../../../../zhuye-agent/res/clear-logo.png");
        let (rgba, w, h) = load_cropped_clear_logo_rgba(bytes, super::TRAY_ICON_PIXEL_HEIGHT)
            .expect("load cropped clear-logo");
        assert_eq!(h, super::TRAY_ICON_PIXEL_HEIGHT);
        assert!(w > 40 && w < 64, "应紧贴裁切原始纵向徽记比例: w={w}");
        assert_eq!(rgba.len(), (w * h * 4) as usize);

        let transparent_pixels = rgba.as_chunks::<4>().0.iter().filter(|p| p[3] == 0).count();
        assert!(
            transparent_pixels * 10 > (w * h) as usize * 3,
            "应保留透明背景以在明暗菜单栏正常显示: {transparent_pixels}/{}",
            w * h
        );

        let top_has_ink = (0..w as usize).any(|x| rgba[x * 4 + 3] > 16);
        let bottom_row = ((h - 1) * w) as usize;
        let bottom_has_ink = (0..w as usize).any(|x| rgba[(bottom_row + x) * 4 + 3] > 16);
        assert!(
            top_has_ink && bottom_has_ink,
            "紧贴裁切后上下边缘均应贴近有效图案"
        );
    }
}
