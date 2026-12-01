//! 系统托盘图标与全局快捷键（macOS 托盘彩色徽记 + `Cmd/Ctrl+Shift+Space` 呼出窗口）。

use crate::i18n::Locale;

#[cfg(target_os = "macos")]
mod imp {
    use std::cell::RefCell;

    use global_hotkey::hotkey::{Code, HotKey, Modifiers};
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
    use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

    use crate::i18n::Locale;

    pub const TRAY_SHOW: &str = "tray_show";
    pub const TRAY_HIDE: &str = "tray_hide";
    pub const TRAY_NEW_AGENT: &str = "tray_new_agent";
    pub const TRAY_QUIT: &str = "tray_quit";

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

    fn load_tray_icon() -> anyhow::Result<Icon> {
        let bytes = include_bytes!("../../../../assets/icons/icon32.png");
        let img = image::load_from_memory(bytes)?.into_rgba8();
        let (w, h) = img.dimensions();
        Ok(Icon::from_rgba(img.into_raw(), w, h)?)
    }

    pub fn install(locale: Locale) {
        TRAY_HOLDER.with(|slot| {
            if slot.borrow().is_some() {
                return;
            }
            let Ok(menu) = build_tray_menu(locale) else {
                return;
            };
            let Ok(icon) = load_tray_icon() else {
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
            let toggle_hotkey = GlobalHotKeyManager::new().ok().and_then(|mgr| {
                let hk = HotKey::new(Some(Modifiers::SUPER | Modifiers::SHIFT), Code::Space);
                mgr.register(hk).ok().map(|()| (mgr, hk))
            });
            if toggle_hotkey.is_some() {
                tracing::info!("[zhuye-gpui] registered global hotkey Cmd+Shift+Space");
            }
            *slot.borrow_mut() = Some(TrayHolder {
                tray,
                toggle_hotkey,
            });
        });
    }

    pub fn rebuild(locale: Locale) {
        TRAY_HOLDER.with(|slot| {
            let guard = slot.borrow();
            let Some(holder) = guard.as_ref() else {
                return;
            };
            if let Ok(menu) = build_tray_menu(locale) {
                holder.tray.set_menu(Some(Box::new(menu)));
            }
        });
    }

    pub fn poll_events(cx: &mut gpui_kit::App) {
        while let Ok(ev) = MenuEvent::receiver().try_recv() {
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
        while let Ok(ev) = GlobalHotKeyEvent::receiver().try_recv() {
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

/// 轮询托盘菜单与全局快捷键事件（由应用主循环轻量驱动）。
pub fn poll_tray_and_hotkeys(cx: &mut gpui_kit::App) {
    #[cfg(target_os = "macos")]
    imp::poll_events(cx);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = cx;
    }
}
