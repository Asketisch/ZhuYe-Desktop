//! `TracePageView`（`NavRoute::Trace`）端到端测试：LLM Calls / Span 树 / Activity / Media / Plugins 全链路。

use std::fs;
use std::path::PathBuf;

use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, px};
use zhuye_desktop_host::services;
use zhuye_protocol::Actor;
use zhuye_telemetry::{
    ActivityEvent, ActivityKind, ActivityLevel, ModelRef, SpanStatus, TelemetrySink, UsageSnapshot,
    resolve_traces_dir,
};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::telemetry::trace_page::TraceTab;
use crate::ui::tests::boot_ui_harness;

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();
}

fn click(vcx: &mut VisualTestContext, id: &'static str) {
    let pt = vcx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("应存在按钮 `{id}`"))
        .center();
    vcx.simulate_click(pt, Modifiers::default());
    settle(vcx);
}

struct TraceFileCleanup(PathBuf);
impl Drop for TraceFileCleanup {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[gpui_kit::test]
async fn trace_page_renders_calls_spans_activity_media_and_plugins_end_to_end(
    cx: &mut TestAppContext,
) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
    });

    // 1. 构造隔离工作区与真实遥测记录（model-io + span + activity + 图片资产）
    let tmp_ws = tempfile::tempdir().expect("temp trace workspace");
    let demo_png = tmp_ws.path().join("demo.png");
    let out_webp = tmp_ws.path().join("converted.webp");
    let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([220, 120, 40, 255]));
    img.save(&demo_png).expect("save demo.png");

    let sid = zhuye_protocol::ThreadId::new().to_string();
    let traces_dir = resolve_traces_dir(None);
    let _cleanup = TraceFileCleanup(
        traces_dir
            .join("model-io")
            .join(format!("model-io-sess_{sid}.jsonl")),
    );

    let sink = TelemetrySink::new(&traces_dir, &sid);
    {
        let turn_span = sink.enter_turn("turn-e2e-1");
        sink.record_model_call(
            None,
            Some("turn-e2e-1"),
            ModelRef {
                model_id: "e2e-trace-model".into(),
                provider_id: Some("mock".into()),
                role: None,
                source: Some("main_turn".into()),
            },
            serde_json::json!({"messages": [{"role": "user", "content": "hi"}]}),
            serde_json::json!({"text": "hello", "finish_reason": "stop"}),
            UsageSnapshot {
                input_tokens: 12,
                output_tokens: 8,
                cached_tokens: 2,
                cache_write_tokens: 0,
                total_tokens: 20,
                cost_usd: Some(0.001),
            },
            42,
            1,
            SpanStatus::Completed,
            "main_turn",
        );
        turn_span.complete(SpanStatus::Completed, serde_json::json!({"ok": true}));
    }

    let rt = vcx.read(|cx| cx.global::<HostRuntime>().clone());
    rt.agent.set_workspace(tmp_ws.path().to_path_buf());
    rt.agent
        .activity_log()
        .record(ActivityEvent::new(
            ActivityKind::ToolCallBegin,
            Actor::agent("main", "coder"),
            "e2e-trace-warn-entry",
            ActivityLevel::Warn,
        ))
        .expect("record warn activity");
    rt.agent
        .activity_log()
        .record(ActivityEvent::new(
            ActivityKind::AgentMessage,
            Actor::user(),
            "e2e-trace-info-entry",
            ActivityLevel::Info,
        ))
        .expect("record info activity");

    // 2. 导航到 TracePageView，验证 Calls 与会话选择
    vcx.update(|_, cx| NavController::navigate(NavRoute::Trace, cx));
    settle(&mut vcx);

    let trace_ent = vcx.read(|cx| {
        shell
            .read(cx)
            .trace_page
            .clone()
            .expect("trace_page mounted")
    });
    let sess_btn_id: &'static str = Box::leak(format!("tr-s-{sid}").into_boxed_str());
    click(&mut vcx, sess_btn_id);

    let calls_ok = !services::telemetry::get_trace(&sid)
        .expect("trace readable")
        .is_empty();
    assert!(calls_ok, "应从磁盘读出本会话的 model-io 记录");

    // 3. 切换到 Spans 页签并校验当日 span 文件与事件
    click(&mut vcx, "tr-tab-Spans");
    vcx.read(|cx| assert_eq!(trace_ent.read(cx).tab, TraceTab::Spans));
    let span_files = services::telemetry::list_span_logs(Some(7));
    assert!(!span_files.is_empty(), "应生成当日 span 日志文件");
    let day = span_files[0].day.clone();
    let day_btn: &'static str = Box::leak(format!("sp-d-{day}").into_boxed_str());
    click(&mut vcx, day_btn);
    assert!(
        services::telemetry::read_span_log(&day, Some(&sid))
            .iter()
            .any(|sp| sp.event == "model.request.completed"),
        "span 日志应包含本会话写入的 model.request.completed"
    );

    // 4. 切换到 Activity 页签：验证级别过滤、检索与清空内存缓冲
    click(&mut vcx, "tr-tab-Activity");
    vcx.read(|cx| assert_eq!(trace_ent.read(cx).tab, TraceTab::Activity));
    let act_ent = vcx.read(|cx| trace_ent.read(cx).activity.clone());
    vcx.read(|cx| {
        assert!(
            act_ent.read(cx).events.len() >= 2,
            "Activity 应加载两条审计事件"
        );
    });
    click(&mut vcx, "act-lvl-Warn");
    vcx.read(|cx| {
        let evs = &act_ent.read(cx).events;
        assert!(
            !evs.is_empty() && evs.iter().all(|e| e.level == ActivityLevel::Warn),
            "点击 Warn 过滤后仅保留 Warn 级别事件"
        );
    });
    click(&mut vcx, "act-lvl-All");
    click(&mut vcx, "act-clear");
    vcx.read(|cx| {
        assert!(act_ent.read(cx).events.is_empty(), "清空后内存缓冲应归零");
    });

    // 5. 切换到 Media 页签：扫描工作区图片资产并用真实 image 后端导出 .webp
    click(&mut vcx, "tr-tab-Media");
    vcx.read(|cx| assert_eq!(trace_ent.read(cx).tab, TraceTab::Media));
    let med_ent = vcx.read(|cx| trace_ent.read(cx).media.clone());
    let ws_str = tmp_ws.path().display().to_string();
    let out_str = out_webp.display().to_string();
    vcx.update(|window, cx| {
        med_ent.update(cx, |m, cx| {
            m.dir_in
                .update(cx, |st, cx| st.set_value(ws_str, window, cx));
            m.out_in
                .update(cx, |st, cx| st.set_value(out_str, window, cx));
            m.scan(cx);
        });
    });
    settle(&mut vcx);
    click(&mut vcx, "media-scan");
    vcx.read(|cx| {
        assert!(
            med_ent
                .read(cx)
                .assets
                .iter()
                .any(|a| a.filename == "demo.png"),
            "MediaTab 应扫出工作区内的 demo.png"
        );
    });
    click(&mut vcx, "med-sel-demo.png");
    click(&mut vcx, "media-proc");
    assert!(out_webp.is_file(), "点击转换后应真实输出 converted.webp");
    assert!(image::open(&out_webp).is_ok(), "导出的 webp 应能被正常解码");

    // 6. 切换到 Plugins 页签
    click(&mut vcx, "tr-tab-Plugins");
    vcx.read(|cx| assert_eq!(trace_ent.read(cx).tab, TraceTab::Plugins));
}
