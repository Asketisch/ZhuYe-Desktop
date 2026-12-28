//! 受控浏览器前端控件、实时预览卡、IME 状态机与多标签面板 GPUI 集成测试。

use std::sync::Arc;

use gpui_kit::{
    AppContext as _, EntityInputHandler as _, KeyDownEvent, Keystroke, Modifiers, RenderImage,
    TestAppContext, Window, bounds, point, px, size,
};
use image::{Frame, RgbaImage};
use zhuye_desktop_host::services::browser::{
    BrowserEngineKind, BrowserTabId, BrowserTabSnapshot, BrowserWorkbenchSnapshot,
    CefRuntimeStatus, LeaseStateDto, TabLifecycleState,
};

use super::BrowserCanvasView;
use super::input::{BrowserShortcut, ImeBridgeState, match_browser_shortcut};
use super::live_preview::render_browser_live_preview_card;
use crate::stores::{BrowserStore, BrowserStoreHandle};
use crate::theme::ThemeState;

fn make_sample_snapshot(agent_running: bool) -> BrowserWorkbenchSnapshot {
    let tid1 = BrowserTabId::new("tab-1");
    let tid2 = BrowserTabId::new("tab-2");
    BrowserWorkbenchSnapshot {
        engine_kind: BrowserEngineKind::CefOsr,
        running: true,
        active_tab_id: Some(tid1.clone()),
        tabs: vec![
            BrowserTabSnapshot {
                tab_id: tid1,
                session_id: Some("sess-1".into()),
                url: "https://example.test".into(),
                title: "Example".into(),
                lifecycle: TabLifecycleState::Active,
                lease: if agent_running {
                    LeaseStateDto::AgentActive {
                        owner_session: "sess-1".into(),
                        action_label: "click e3".into(),
                        cursor_norm: Some((0.5, 0.5)),
                        acquired_at_ms: 50,
                    }
                } else {
                    LeaseStateDto::UserTakeover {
                        reason: Some("Manual sign-in".into()),
                        taken_at_ms: 100,
                    }
                },
                can_go_back: true,
                can_go_forward: false,
                loading: false,
                engine_kind: BrowserEngineKind::CefOsr,
                viewport: (1280, 800),
            },
            BrowserTabSnapshot {
                tab_id: tid2,
                session_id: None,
                url: "https://docs.test".into(),
                title: "Docs".into(),
                lifecycle: TabLifecycleState::Parked,
                lease: LeaseStateDto::Idle,
                can_go_back: false,
                can_go_forward: false,
                loading: false,
                engine_kind: BrowserEngineKind::CefOsr,
                viewport: (1280, 800),
            },
        ],
        downloads: Vec::new(),
        cef_runtime: CefRuntimeStatus::default(),
        playwright_cli: Default::default(),
        message: None,
        ime_bounds: None,
    }
}

#[test]
fn ime_bridge_and_browser_shortcuts_behave_consistently() {
    let mut ime = ImeBridgeState::default();
    assert_eq!(ime.marked_range_utf16(), None);
    ime.set_marked("zhongwen", Some(2..5));
    assert_eq!(ime.marked_range_utf16(), Some(0..8));
    ime.clear();
    assert_eq!(ime.marked_range_utf16(), None);

    let mods = if cfg!(target_os = "macos") {
        Modifiers {
            platform: true,
            ..Modifiers::default()
        }
    } else {
        Modifiers {
            control: true,
            ..Modifiers::default()
        }
    };
    let back_ev = KeyDownEvent {
        keystroke: Keystroke {
            key: "[".into(),
            key_char: None,
            modifiers: mods,
        },
        is_held: false,
        prefer_character_input: false,
    };
    let reload_ev = KeyDownEvent {
        keystroke: Keystroke {
            key: "r".into(),
            key_char: None,
            modifiers: mods,
        },
        is_held: false,
        prefer_character_input: false,
    };
    assert_eq!(
        match_browser_shortcut(&back_ev),
        Some(BrowserShortcut::Back)
    );
    assert_eq!(
        match_browser_shortcut(&reload_ev),
        Some(BrowserShortcut::Reload)
    );
}

#[gpui_kit::test]
async fn live_preview_and_canvas_reflect_store_lease_and_ime(cx: &mut TestAppContext) {
    let store = cx.new(|_| BrowserStore::new());
    cx.update(|cx| {
        cx.set_global(BrowserStoreHandle(store.clone()));
    });

    store.update(cx, |s, cx| {
        s.ingest_snapshot(make_sample_snapshot(true), cx);
        let img_buf = RgbaImage::from_pixel(8, 8, image::Rgba([0x33, 0x66, 0x99, 0xff]));
        let render = Arc::new(RenderImage::new(smallvec::smallvec![Frame::new(img_buf)]));
        s.inject_test_frame(BrowserTabId::new("tab-1"), render, 8, 8, cx);
    });

    let canvas = cx.new(BrowserCanvasView::new);
    canvas.read_with(cx, |c, app| {
        assert!(c.has_any_frame(app));
        let status = c.status_snapshot(app).expect("status 应就绪");
        assert!(status.running);
        assert_eq!(status.url.as_deref(), Some("https://example.test"));
        let t = ThemeState::current(app);
        assert!(
            render_browser_live_preview_card("test-live", 150.0, &t, app).is_some(),
            "运行态下应渲染嵌入式实时预览卡"
        );
    });

    let win = cx.add_window(|_win: &mut Window, _cx| gpui_kit::Empty);
    win.update(cx, |_, window, cx| {
        canvas.update(cx, |c, cx| {
            c.replace_and_mark_text_in_range(None, "nihao", None, window, cx);
            assert!(c.marked_text_range(window, cx).is_some());
            assert!(
                c.bounds_for_range(
                    0..2,
                    bounds(point(px(0.0), px(0.0)), size(px(100.0), px(100.0))),
                    window,
                    cx,
                )
                .is_some()
            );
            c.replace_text_in_range(None, "你好", window, cx);
            assert_eq!(c.marked_text_range(window, cx), None);
        });
    })
    .unwrap();

    // 验证未打包/错误/内置就绪三种运行时横幅状态渲染无 panic 且严格区分显示条件。
    let mut wb_dl = make_sample_snapshot(false);
    wb_dl.cef_runtime.installed = false;
    wb_dl.cef_runtime.bundled = false;
    wb_dl.cef_runtime.has_error = false;
    win.update(cx, |_, _, cx| {
        let t = ThemeState::current(cx);
        let banner =
            crate::ui::workbench::browser_panel_bars::render_cef_banner(&wb_dl, |_, _| {}, &t, cx);
        assert!(banner.is_some(), "未安装 CEF 的开发构型应渲染提示横幅");

        wb_dl.cef_runtime.has_error = true;
        wb_dl.cef_runtime.message = Some("内置 CEF 启动失败：framework 缺失".into());
        let err_banner =
            crate::ui::workbench::browser_panel_bars::render_cef_banner(&wb_dl, |_, _| {}, &t, cx);
        assert!(err_banner.is_some(), "失败态应渲染带错误说明的提示横幅");

        wb_dl.cef_runtime.has_error = false;
        wb_dl.cef_runtime.installed = true;
        wb_dl.cef_runtime.bundled = true;
        let hidden =
            crate::ui::workbench::browser_panel_bars::render_cef_banner(&wb_dl, |_, _| {}, &t, cx);
        assert!(hidden.is_none(), "已内置 CEF 时不应渲染提示横幅");
    })
    .unwrap();
}

#[gpui_kit::test]
async fn browser_panel_gates_default_install_banner_and_surfaces_last_error(
    cx: &mut TestAppContext,
) {
    let store = cx.new(|_| BrowserStore::new());
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(crate::i18n::I18nState {
            locale: crate::i18n::Locale::ZhCn,
        });
        ThemeState::init(
            crate::theme::tokens::ThemePreference::Dark,
            true,
            crate::theme::tokens::UiPrefs::default(),
            None,
            cx,
        );
        cx.set_global(BrowserStoreHandle(store.clone()));
    });

    let mut wb = make_sample_snapshot(false);
    wb.running = false;
    wb.tabs.clear();
    wb.active_tab_id = None;
    wb.cef_runtime = CefRuntimeStatus::default();
    store.update(cx, |s, cx| {
        s.ingest_snapshot(wb.clone(), cx);
    });

    let canvas = cx.new(BrowserCanvasView::new);
    let win = cx.add_window(|window: &mut Window, cx| {
        crate::ui::workbench::BrowserPanelView::new(canvas.clone(), window, cx)
    });

    let mut vcx = gpui_kit::VisualTestContext::from_window(*win, cx);
    vcx.simulate_resize(size(px(900.0), px(700.0)));
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();

    // 1. 本机已存在 Chrome/Chromium 等系统浏览器且未安装 CEF 时，默认不弹窗提示安装
    win.update(cx, |p, _, cx| {
        p.set_has_system_browser(true);
        cx.notify();
    })
    .unwrap();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("br-cef-banner").is_none(),
        "存在系统浏览器时不得默认渲染 CEF 安装横幅"
    );

    // 2. 既无系统浏览器也未安装 CEF 时，才兜底显示按需安装引导横幅
    win.update(cx, |p, _, cx| {
        p.set_has_system_browser(false);
        cx.notify();
    })
    .unwrap();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("br-cef-banner").is_some(),
        "既无 CEF 也无系统浏览器时应渲染安装引导"
    );

    // 3. 即使存在系统浏览器，检测到运行时诊断错误时仍应展示状态横幅
    wb.cef_runtime.has_error = true;
    wb.cef_runtime.message = Some("CEF 启动参数校验异常".into());
    store.update(cx, |s, cx| s.ingest_snapshot(wb.clone(), cx));
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("br-cef-banner").is_some());

    // 4. CEF 内置就绪且无错误后彻底隐藏提示横幅
    wb.cef_runtime.has_error = false;
    wb.cef_runtime.message = None;
    wb.cef_runtime.installed = true;
    wb.cef_runtime.bundled = true;
    store.update(cx, |s, cx| s.ingest_snapshot(wb, cx));
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("br-cef-banner").is_none());

    // 5. 导航/启动失败时渲染可关闭的 br-error-bar，点击关闭后隐藏
    canvas.update(cx, |c, cx| {
        c.last_error = Some("导航失败: net::ERR_NAME_NOT_RESOLVED".into());
        cx.notify();
    });
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();
    let dismiss = vcx
        .debug_bounds("br-error-dismiss")
        .expect("出现浏览器错误时应展示错误条与关闭按钮");
    assert!(vcx.debug_bounds("br-error-bar").is_some());
    vcx.simulate_click(dismiss.center(), Modifiers::default());
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("br-error-bar").is_none(),
        "点击关闭错误条后应清除并隐藏"
    );

    // 6. 实测 url_input 回车提交与画布布局尺寸（含 DockPanelView 内嵌）
    let wb2 = make_sample_snapshot(false);
    let mut jpg_bytes = Vec::new();
    let img = RgbaImage::from_pixel(32, 24, image::Rgba([0x22, 0x88, 0x44, 0xff]));
    image::DynamicImage::ImageRgba8(img)
        .write_to(
            &mut std::io::Cursor::new(&mut jpg_bytes),
            image::ImageFormat::Jpeg,
        )
        .unwrap();
    store.update(cx, |s, cx| {
        s.ingest_snapshot(wb2.clone(), cx);
        s.ingest_frame(
            zhuye_desktop_host::services::browser::BrowserFramePayload::EncodedJpeg {
                tab_id: BrowserTabId::new("tab-1"),
                width: Some(32),
                height: Some(24),
                bytes: Arc::from(jpg_bytes),
            },
            cx,
        );
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();

    let url_box = vcx
        .debug_bounds("br-url-input")
        .expect("br-url-input 应已渲染");
    vcx.simulate_click(url_box.center(), Modifiers::default());
    vcx.run_until_parked();
    win.update(cx, |p, window, cx| {
        p.url_input_set_for_test("bing.com", window, cx);
    })
    .unwrap();
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();

    // 验证画布与帧外框尺寸
    let canvas_bounds = vcx
        .debug_bounds("zhuye-browser-canvas")
        .expect("zhuye-browser-canvas 应存在");
    assert!(
        canvas_bounds.size.height > px(100.0) && canvas_bounds.size.width > px(100.0),
        "浏览器画布区域不应塌陷: {canvas_bounds:?}"
    );
    assert!(
        canvas.read_with(cx, |c, app| c.has_any_frame(app)),
        "EncodedJpeg 帧应异步解码并写入 Store"
    );
}

#[gpui_kit::test]
async fn dock_browser_panel_url_enter_and_go_button_show_immediate_loading_and_keep_full_width(
    cx: &mut TestAppContext,
) {
    let store = cx.new(|_| BrowserStore::new());
    let shell = crate::ui::tests::boot_ui_harness(cx);
    cx.update(|cx| {
        cx.set_global(BrowserStoreHandle(store.clone()));
        crate::ui::nav::ShellActions::open_dock_tab(crate::stores::DockTabKind::Browser, cx);
    });
    let win = cx.windows()[0];
    let mut vcx = gpui_kit::VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(size(px(1360.0), px(860.0)));
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();

    let _ = &shell;
    let url_box = vcx
        .debug_bounds("br-url-input")
        .expect("Dock 内 br-url-input 应渲染");
    assert!(
        url_box.size.width >= px(150.0),
        "双行工具条拆分后地址栏应保持充足可读宽度，实测: {:?}",
        url_box.size
    );
    let go_btn = vcx
        .debug_bounds("br-go")
        .expect("地址栏右侧应提供 br-go 前往按钮");

    // 1. 地址栏输入后按回车，首帧即可见 br-loading-banner，待策略拦截后切换为 br-error-bar
    vcx.simulate_click(url_box.center(), Modifiers::default());
    vcx.run_until_parked();
    vcx.simulate_input("javascript:alert(1)");
    vcx.run_until_parked();
    vcx.simulate_keystrokes("enter");
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        vcx.debug_bounds("br-loading-banner").is_some(),
        "回车触发导航后首帧应立即出现加载提示，不得毫无变化"
    );

    for _ in 0..20 {
        vcx.read(|cx| {
            cx.global::<crate::app::HostRuntime>().block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            });
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        vcx.run_until_parked();
        if vcx.debug_bounds("br-error-bar").is_some() {
            break;
        }
    }
    assert!(vcx.debug_bounds("br-error-bar").is_some());

    // 2. 点击「前往」按钮同样可提交并展示即时加载提示
    let dismiss = vcx.debug_bounds("br-error-dismiss").unwrap();
    vcx.simulate_click(dismiss.center(), Modifiers::default());
    vcx.run_until_parked();
    vcx.simulate_click(url_box.center(), Modifiers::default());
    vcx.run_until_parked();
    vcx.simulate_input("ftp://blocked.example");
    vcx.run_until_parked();
    vcx.simulate_click(go_btn.center(), Modifiers::default());
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        vcx.debug_bounds("br-loading-banner").is_some(),
        "点击 br-go 前往按钮同样应立刻显示加载反馈"
    );
    for _ in 0..20 {
        vcx.read(|cx| {
            cx.global::<crate::app::HostRuntime>().block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            });
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        vcx.run_until_parked();
        if vcx.debug_bounds("br-error-bar").is_some() {
            break;
        }
    }
    assert!(vcx.debug_bounds("br-error-bar").is_some());

    // 3. 注入帧后验证 Dock 内画布尺寸与图片解码生效
    let mut jpg = Vec::new();
    let img = RgbaImage::from_pixel(32, 24, image::Rgba([0x22, 0x88, 0x44, 0xff]));
    image::DynamicImage::ImageRgba8(img)
        .write_to(
            &mut std::io::Cursor::new(&mut jpg),
            image::ImageFormat::Jpeg,
        )
        .unwrap();
    store.update(cx, |s, cx| {
        s.ingest_snapshot(make_sample_snapshot(false), cx);
        s.ingest_frame(
            zhuye_desktop_host::services::browser::BrowserFramePayload::EncodedJpeg {
                tab_id: BrowserTabId::new("tab-1"),
                width: Some(32),
                height: Some(24),
                bytes: Arc::from(jpg),
            },
            cx,
        );
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();
    let canvas_bounds = vcx
        .debug_bounds("zhuye-browser-canvas")
        .expect("Dock 内 zhuye-browser-canvas 应存在");
    assert!(canvas_bounds.size.height > px(200.0) && canvas_bounds.size.width > px(250.0));
    assert!(store.read_with(cx, |s, _| s.frame_for_active().is_some()));

    // 4. 已关闭标签页的在途帧必须被忽略，不得回填 frames / latest_frame
    store.update(cx, |s, cx| {
        s.ingest_frame(
            zhuye_desktop_host::services::browser::BrowserFramePayload::RawBgra {
                tab_id: BrowserTabId::new("tab-closed"),
                width: 2,
                height: 2,
                scale_factor: 1.0,
                bytes: Arc::new(vec![0u8; 16]),
            },
            cx,
        );
    });
    vcx.run_until_parked();
    // 修复后被忽略的已关闭标签页在途帧不再虚增 frame_seq，应维持在有效帧计数 1。
    assert_eq!(store.read_with(cx, |s, _| s.frame_seq()), 1);
}
