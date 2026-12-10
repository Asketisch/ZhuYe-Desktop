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

    // 验证多路加速下载进度条 / 错误重试 / 已安装态横幅装配无 panic 且严格区分显示条件。
    let mut wb_dl = make_sample_snapshot(false);
    wb_dl.cef_runtime.installed = false;
    wb_dl.cef_runtime.install_progress_pct = Some(64);
    wb_dl.cef_runtime.active_mirror = Some("gh-proxy.com".into());
    wb_dl.cef_runtime.speed_kbps = Some(4096);
    win.update(cx, |_, _, cx| {
        let t = ThemeState::current(cx);
        let banner = crate::ui::workbench::browser_panel_bars::render_cef_banner(
            canvas.clone(),
            &wb_dl,
            |_, _| {},
            &t,
            cx,
        );
        assert!(banner.is_some(), "未安装且下载中应渲染带镜像速率的进度条");

        assert!(
            crate::ui::workbench::browser_panel_bars::is_cef_status_error(Some(
                "获取浏览器运行时清单失败（Asketisch/ZhuYe-Desktop）：HTTP 404 Not Found"
            ))
        );
        assert!(
            crate::ui::workbench::browser_panel_bars::is_cef_status_error(Some(
                "所有浏览器运行时清单源均不可达：gh-proxy.com -> HTTP 404 Not Found"
            ))
        );
        assert!(
            !crate::ui::workbench::browser_panel_bars::is_cef_status_error(Some(
                "正在获取最新浏览器运行时清单…"
            ))
        );

        wb_dl.cef_runtime.install_progress_pct = None;
        wb_dl.cef_runtime.message = Some("获取浏览器运行时清单失败：HTTP 404 Not Found".into());
        let err_banner = crate::ui::workbench::browser_panel_bars::render_cef_banner(
            canvas.clone(),
            &wb_dl,
            |_, _| {},
            &t,
            cx,
        );
        assert!(err_banner.is_some(), "失败态应渲染带重试按钮的错误横幅");

        wb_dl.cef_runtime.installed = true;
        wb_dl.cef_runtime.install_progress_pct = None;
        let hidden = crate::ui::workbench::browser_panel_bars::render_cef_banner(
            canvas.clone(),
            &wb_dl,
            |_, _| {},
            &t,
            cx,
        );
        assert!(hidden.is_none(), "已安装 CEF 时不应渲染安装横幅");
    })
    .unwrap();
}
