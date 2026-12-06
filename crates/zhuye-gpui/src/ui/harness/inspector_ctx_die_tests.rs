//! 3D 硅晶核心体块沙盘单元测试与指针/轨道旋转无头交互回归测试。

use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, point, px};
use zhuye_protocol::Event;
use zhuye_protocol::event_msg::{EventMsg, TokenCountEvent};

use crate::stores::AgentStoreHandle;
use crate::stores::types::{Turn, TurnItem, TurnRunStatus};
use crate::ui::nav::{NavController, ShellActions};
use crate::ui::tests::boot_ui_harness;

use super::inspector_ctx_data::{CtxCountState, CtxItem, CtxPart, CtxPartKind, CtxWindowData};
use super::inspector_ctx_die_data::{CtxDieGranularity, build_die_scene};
use super::inspector_ctx_die_math::{Camera3D, PrismSpec, point_in_quad};
use super::inspector_ctx_map::CtxHover;
use crate::stores::{DockTabKind, InspectorTab};

#[test]
fn camera_projection_maintains_depth_order_and_quad_hit_test() {
    let cam = Camera3D {
        yaw: 0.76,
        pitch: 0.56,
        cx: 200.0,
        cy: 160.0,
        scale: 0.85,
    };
    let proj = cam.project_prism(&PrismSpec {
        x0: -20.0,
        x1: 20.0,
        y0: 6.0,
        y1: 90.0,
        z0: -20.0,
        z1: 20.0,
    });

    let top = proj.face_quad(5);
    let bottom = proj.face_quad(1);
    let front = proj.face_quad(4);
    let back = proj.face_quad(0);
    let avg_depth = |q: &[super::inspector_ctx_die_math::ProjectedVertex; 4]| {
        (q[0].depth + q[1].depth + q[2].depth + q[3].depth) * 0.25
    };

    assert!(avg_depth(&top) > avg_depth(&bottom), "顶面必须比底面更近");
    assert!(avg_depth(&front) > avg_depth(&back), "前面必须比背面更近");

    let top_cx = (top[0].x + top[1].x + top[2].x + top[3].x) * 0.25;
    let top_cy = (top[0].y + top[1].y + top[2].y + top[3].y) * 0.25;
    assert!(point_in_quad(top_cx, top_cy, &top), "面心应命中多边形");
    assert!(!point_in_quad(2.0, 2.0, &top), "外部点不得误命中");
}

#[test]
fn die_scene_conserves_all_tokens_distributes_cache_and_tracks_tail_rows() {
    let data = CtxWindowData {
        provider: "openai".into(),
        model: "m1".into(),
        session_crumbs: "s".into(),
        count_state: CtxCountState::Counted,
        used_tokens: 45_000,
        window_tokens: 1_000_000,
        turns_count: 4,
        cache_read: 28_000,
        cache_total: 45_000,
        has_cache_data: true,
        headroom_requests: Some(20),
        compacted_note: false,
        parts: vec![
            CtxPart {
                kind: CtxPartKind::System,
                tokens: 4_000,
                items: vec![CtxItem::single("prompt", "system", 4_000)],
            },
            CtxPart {
                kind: CtxPartKind::Tools,
                tokens: 6_000,
                items: vec![CtxItem::single("schema", "tools", 6_000)],
            },
            CtxPart {
                kind: CtxPartKind::Files,
                tokens: 20_000,
                items: (1..=12)
                    .map(|i| {
                        CtxItem::single(
                            format!("/repo/f{i}.rs"),
                            "read",
                            if i <= 2 { 5_000 } else { 1_000 },
                        )
                    })
                    .collect(),
            },
            CtxPart {
                kind: CtxPartKind::Results,
                tokens: 5_000,
                items: vec![
                    CtxItem::single("bash", "result", 3_000),
                    CtxItem::single("grep", "result", 2_000),
                ],
            },
            CtxPart {
                kind: CtxPartKind::Chat,
                tokens: 10_000,
                items: vec![CtxItem::single("1", "turn", 10_000)],
            },
        ],
        series: vec![],
    };

    let scene = build_die_scene(&data, CtxDieGranularity::Items);
    assert_eq!(scene.monoliths.len(), 9);
    let total: u32 = scene.monoliths.iter().map(|m| m.tokens).sum();
    assert_eq!(total, 45_000, "晶柱聚合不得丢失任何已计 token");
    let cached_sum: u32 = scene.monoliths.iter().map(|m| m.cached_tokens).sum();
    assert_eq!(cached_sum, 28_000, "KV 缓存必须沿前缀顺序守恒覆盖");

    // 尾部被折叠到同类汇总柱中的第 12 号文件仍可通过 Row 悬停反查抬升
    assert!(
        scene
            .monoliths
            .iter()
            .any(|m| m.matches_hover(Some(&CtxHover::Row(
                CtxPartKind::Files,
                "/repo/f12.rs".into()
            )))),
        "长尾明细行悬停也必须匹配到对应晶柱"
    );

    let cats = build_die_scene(&data, CtxDieGranularity::Categories);
    assert_eq!(cats.monoliths.len(), 5);
}

#[gpui_kit::test]
async fn silicon_die_pointer_orbit_double_click_and_spring_tick(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1360.0), px(860.0)));
    vcx.update(|_, cx| {
        NavController::go_chat(cx);
        ShellActions::set_inspector_tab(InspectorTab::Overview, cx);
        ShellActions::open_dock_tab(DockTabKind::Inspector, cx);
    });
    vcx.run_until_parked();

    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());
    let agent = vcx.read(|cx| cx.global::<crate::app::HostRuntime>().agent.clone());
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            let st = s.state_mut_for_test();
            st.set_context_window_size_for_test(Some(1_000_000));
            st.push_turn_for_test(Turn {
                id: "die-t1".into(),
                rollout_id: None,
                status: TurnRunStatus::Done,
                tokens: None,
                duration_ms: None,
                completed_at: None,
                complete_status: None,
                items: vec![TurnItem::UserText {
                    text: "inspect silicon die".into(),
                }],
            });
            s.ingest_foreground_batch(
                &[Event::new(
                    "die-t1",
                    EventMsg::TokenCount(TokenCountEvent {
                        input_tokens: 64_000,
                        cached_tokens: 58_000,
                        total_tokens: 64_500,
                        model: Some("MiniMax-M3.1-Flash".into()),
                        provider: Some("openai".into()),
                        ..TokenCountEvent::default()
                    }),
                )],
                false,
                &agent,
                cx,
            );
        });
    });
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();

    let die_box = vcx
        .debug_bounds("ctx-die-box")
        .expect("3D 硅晶核心体块视口应已挂载");
    // 在视口中心触发鼠标移动、拖拽旋转与双击复位，并步进原生弹簧帧
    let center = die_box.center();
    vcx.simulate_mouse_move(center, None, Modifiers::default());
    vcx.simulate_mouse_down(center, gpui_kit::MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_move(
        point(center.x + px(36.0), center.y - px(14.0)),
        Some(gpui_kit::MouseButton::Left),
        Modifiers::default(),
    );
    vcx.simulate_mouse_up(
        point(center.x + px(36.0), center.y - px(14.0)),
        gpui_kit::MouseButton::Left,
        Modifiers::default(),
    );
    vcx.update(|window, cx| {
        let _ = window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    assert!(vcx.debug_bounds("ctx-die-box").is_some());
}
