//! 纯 Rust GPUI 性能预算与关键热路径回归测试。
//!
//! 覆盖四个决定 120Hz 体感流畅度的热点路径：
//! 1. 事件归约热路径（10,000 条流式 delta/tool 事件连续归约）；
//! 2. 流式 Markdown 分块解析与图片抽取（2,000+ 行混合代码围栏/公式/Mermaid）；
//! 3. 原生终端 ANSI/VT 状态机吞吐（50KB 高密度 ANSI/UTF-8 输出直写 `Term`）；
//! 4. 完整 `HarnessAppShell` 冷启动引导与窗口路由切换帧渲染耗时。

use std::time::{Duration, Instant};

use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext};
use zhuye_protocol::event_msg::{AgentMessageDelta, EventMsg, TurnStartedEvent};
use zhuye_protocol::{Event, TurnId};

use crate::i18n::catalog::catalog;
use crate::stores::reducer::reduce_event;
use crate::stores::types::AgentState;
use crate::ui::harness::inspector_ctx_data::{
    CtxCountState, CtxItem, CtxPart, CtxPartKind, CtxWindowData,
};
use crate::ui::harness::inspector_ctx_die_data::{CtxDieGranularity, build_die_scene};
use crate::ui::harness::inspector_ctx_die_math::{Camera3D, PrismSpec, point_in_quad};
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::tests::boot_ui_harness;
use crate::widgets::markdown::blocks::{extract_images, parse_markdown_segments};
use crate::widgets::terminal::TerminalView;

#[test]
fn reducer_processes_10k_streaming_events_within_budget() {
    let mut state = AgentState::new();
    let sub_id = "perf-sub-1".to_string();
    reduce_event(
        &mut state,
        &Event::new(
            &sub_id,
            EventMsg::TurnStarted(TurnStartedEvent {
                turn_id: TurnId::new(),
                user_message_id: None,
            }),
        ),
    );

    let events: Vec<Event> = (0..10_000)
        .map(|idx| {
            Event::new(
                &sub_id,
                EventMsg::AgentMessageDelta(AgentMessageDelta {
                    delta: format!("token-{idx:04} "),
                }),
            )
        })
        .collect();

    let started = Instant::now();
    for ev in &events {
        let _ = reduce_event(&mut state, ev);
    }
    let elapsed = started.elapsed();
    eprintln!(
        "[perf] reduce_event x10,000 elapsed = {:.2} ms",
        elapsed.as_secs_f64() * 1000.0
    );

    assert_eq!(state.turns().len(), 1);
    assert!(
        elapsed < Duration::from_secs(2),
        "10k streaming delta reductions took {elapsed:?}, exceeded debug budget"
    );
}

#[test]
fn markdown_segmentation_handles_large_document_within_budget() {
    let mut doc = String::with_capacity(120_000);
    for idx in 0..80 {
        doc.push_str(&format!("## Section {idx}\n\n正文与 **高亮** 内容与 [文档](https://zhuye.ai/{idx})。\n\n```rust\nfn step_{idx}() -> usize {{ {idx} * 2 }}\n```\n\n```mermaid\nflowchart LR\nA{idx} --> B{idx}\n```\n\n$$\nx_{{{idx}}} = \\alpha + {idx}\n$$\n\n"));
    }

    let started = Instant::now();
    let segs = parse_markdown_segments(&doc);
    let imgs = extract_images(&doc);
    let elapsed = started.elapsed();
    eprintln!(
        "[perf] markdown segment + image scan ({} bytes, {} segments) = {:.2} ms",
        doc.len(),
        segs.len(),
        elapsed.as_secs_f64() * 1000.0
    );

    assert!(segs.len() >= 240);
    assert!(imgs.is_empty());
    assert!(
        elapsed < Duration::from_secs(2),
        "large markdown parse took {elapsed:?}, exceeded budget"
    );
}

#[gpui_kit::test]
async fn terminal_vte_ingests_high_density_ansi_stream_within_budget(cx: &mut TestAppContext) {
    let view = cx.new(|cx| TerminalView::new_headless(120, 40, cx));
    let mut payload = Vec::with_capacity(64 * 1024);
    for row in 0..800 {
        let line = format!(
            "\x1b[38;5;{}m[LOG {:04}]\x1b[0m 正在编译目标 crate zhuye-gpui · 进度 {}%\r\n",
            (row % 200) + 16,
            row,
            row % 100
        );
        payload.extend_from_slice(line.as_bytes());
    }

    let started = Instant::now();
    view.update(cx, |term, cx| {
        for chunk in payload.chunks(4096) {
            term.feed_bytes(chunk, cx);
        }
    });
    let elapsed = started.elapsed();
    eprintln!(
        "[perf] terminal feed_bytes ({} bytes ANSI/UTF-8) = {:.2} ms",
        payload.len(),
        elapsed.as_secs_f64() * 1000.0
    );

    assert!(
        elapsed < Duration::from_secs(2),
        "terminal VTE ingestion took {elapsed:?}, exceeded budget"
    );
}

#[gpui_kit::test]
async fn harness_boot_and_route_switch_stay_within_budget(cx: &mut TestAppContext) {
    // 预热静态词典并核对 49 个命名空间已合入（1500+ 条目）。
    let dict_started = Instant::now();
    let entries = catalog().len();
    let dict_elapsed = dict_started.elapsed();
    assert!(
        entries >= 1000,
        "i18n catalog unexpectedly small: {entries}"
    );

    let boot_started = Instant::now();
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.run_until_parked();
    let boot_elapsed = boot_started.elapsed();

    let nav_started = Instant::now();
    for route in [
        NavRoute::Chat,
        NavRoute::Models,
        NavRoute::Marketplace,
        NavRoute::Automation,
        NavRoute::Trace,
        NavRoute::Chat,
    ] {
        vcx.update(|_, cx| NavController::navigate(route, cx));
        vcx.run_until_parked();
    }
    let nav_elapsed = nav_started.elapsed();

    eprintln!(
        "[perf] i18n={} entries ({:.2} ms), boot={:.2} ms, 6-route switch={:.2} ms",
        entries,
        dict_elapsed.as_secs_f64() * 1000.0,
        boot_elapsed.as_secs_f64() * 1000.0,
        nav_elapsed.as_secs_f64() * 1000.0
    );

    // 墙钟上限，不是帧时间。热路径仍由同文件其余用例守住。
    // `cargo test` 默认按核数并行；Rosetta amd64 CI（VirtualApple，18 线程）
    // 实测冷启动约 11s、六次路由约 4.5s，本机 arm64 单测约 0.9s / 0.3s。
    // 留出约 2.5 倍余量，避免并行抢核误报，仍能抓住数十秒级回退。
    assert!(
        boot_elapsed < Duration::from_secs(30),
        "harness boot took {boot_elapsed:?}, exceeded debug wall-clock budget"
    );
    assert!(
        nav_elapsed < Duration::from_secs(15),
        "6-route switch took {nav_elapsed:?}, exceeded debug wall-clock budget"
    );
}

#[test]
fn silicon_die_1000_frames_projection_and_hittest_within_budget() {
    let data = CtxWindowData {
        provider: "openai".into(),
        model: "m1".into(),
        session_crumbs: "perf".into(),
        count_state: CtxCountState::Live,
        used_tokens: 542_000,
        window_tokens: 1_000_000,
        turns_count: 14,
        cache_read: 414_000,
        cache_total: 542_000,
        has_cache_data: true,
        headroom_requests: Some(32),
        compacted_note: false,
        parts: vec![
            CtxPart {
                kind: CtxPartKind::System,
                tokens: 12_000,
                items: vec![CtxItem::single("prompt", "system", 12_000)],
            },
            CtxPart {
                kind: CtxPartKind::Tools,
                tokens: 28_000,
                items: vec![CtxItem::single("schema", "tools", 28_000)],
            },
            CtxPart {
                kind: CtxPartKind::Memory,
                tokens: 22_000,
                items: vec![CtxItem::single("reminders", "reminder", 22_000)],
            },
            CtxPart {
                kind: CtxPartKind::Files,
                tokens: 188_000,
                items: (0..12)
                    .map(|i| CtxItem::single(format!("/repo/file_{i}.rs"), "read", 15_600))
                    .collect(),
            },
            CtxPart {
                kind: CtxPartKind::Results,
                tokens: 142_000,
                items: (0..6)
                    .map(|i| CtxItem::single(format!("tool_{i}"), "result", 23_600))
                    .collect(),
            },
            CtxPart {
                kind: CtxPartKind::Chat,
                tokens: 150_000,
                items: vec![CtxItem::single("14", "turn", 150_000)],
            },
        ],
        series: vec![],
    };

    let started = Instant::now();
    let scene = build_die_scene(&data, CtxDieGranularity::Items);
    let mut hit_count = 0usize;
    for frame in 0..1000u32 {
        let cam = Camera3D {
            yaw: 0.76 + (frame as f32 * 0.001).sin() * 0.25,
            pitch: 0.56 + (frame as f32 * 0.001).cos() * 0.12,
            cx: 200.0,
            cy: 150.0,
            scale: 0.78,
        };
        let _slab = cam.project_prism(&PrismSpec {
            x0: -172.0,
            x1: 172.0,
            y0: -16.0,
            y1: 0.0,
            z0: -172.0,
            z1: 172.0,
        });
        for m in &scene.monoliths {
            let cx = m.grid_pos.0 * 60.0;
            let cz = m.grid_pos.1 * 60.0;
            let p = cam.project_prism(&PrismSpec {
                x0: cx - 19.0,
                x1: cx + 19.0,
                y0: 6.0,
                y1: 96.0,
                z0: cz - 19.0,
                z1: cz + 19.0,
            });
            if point_in_quad(200.0, 140.0, &p.face_quad(5)) {
                hit_count += 1;
            }
        }
    }
    let elapsed = started.elapsed();
    eprintln!(
        "[perf] silicon die build + 1,000 frames x {} monoliths = {:.2} ms (hits={hit_count})",
        scene.monoliths.len(),
        elapsed.as_secs_f64() * 1000.0
    );
    assert!(
        elapsed < Duration::from_millis(500),
        "1,000 frames of 3D die projection took {elapsed:?}, exceeded debug budget"
    );
}
