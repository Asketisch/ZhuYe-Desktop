//! Traces 经典列表视图与「瀑布图 / 列表」切换按钮组（自 `trace_waterfall.rs` 拆分，保持单文件 ≤ 500 行）。

use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement as _, StatefulInteractiveElement as _, Styled,
    Window, div, px,
};
use zhuye_desktop_host::services::telemetry::{TraceCall, TraceSpan};

use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{badge_pill, pill_btn, tr};

/// 渲染「瀑布图 / 列表」切换按钮组。
pub(crate) fn render_mode_toggle<F>(
    prefix: &str,
    waterfall: bool,
    t: &ZhuyeTheme,
    cx: &App,
    on_change: F,
) -> AnyElement
where
    F: Fn(bool, &mut Window, &mut App) + Clone + 'static,
{
    let cb_wf = on_change.clone();
    let cb_list = on_change;
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(
            pill_btn(
                gpui_kit::SharedString::from(format!("{prefix}-waterfall")),
                tr("trace.wf.modeWaterfall", cx),
                waterfall,
                t,
            )
            .on_click(move |_, w, cx| cb_wf(true, w, cx)),
        )
        .child(
            pill_btn(
                gpui_kit::SharedString::from(format!("{prefix}-list")),
                tr("trace.wf.modeList", cx),
                !waterfall,
                t,
            )
            .on_click(move |_, w, cx| cb_list(false, w, cx)),
        )
        .into_any_element()
}

/// 渲染 Calls 经典列表视图（供模式切换回退）。
pub(crate) fn render_calls_list(calls: &[TraceCall], t: &ZhuyeTheme) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .children(calls.iter().enumerate().map(|(i, call)| {
            div()
                .p(px(10.0))
                .rounded(px(RADIUS_MD))
                .bg(t.surface)
                .border_1()
                .border_color(t.line)
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(t.fg)
                                .child(format!(
                                    "#{} {} ({})",
                                    i + 1,
                                    call.model.model_id,
                                    call.query_source
                                )),
                        )
                        .child(badge_pill(
                            format!("{}ms · {} tok", call.duration_ms, call.usage.total_tokens),
                            t.fill,
                            t.fg_2,
                            t,
                        )),
                )
                .child(
                    div()
                        .text_size(px(t.fs_xs - 1.0))
                        .text_color(t.fg_3)
                        .child(format!(
                            "req_id={} · attempt {}",
                            call.request_id, call.attempt
                        )),
                )
        }))
        .into_any_element()
}

/// 渲染 Spans 经典缩进列表视图（供模式切换回退）。
pub(crate) fn render_spans_list(spans: &[TraceSpan], t: &ZhuyeTheme) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .children(spans.iter().take(120).map(|sp| {
            let indent = (sp.depth.min(6) as f32) * 14.0;
            div()
                .pl(px(10.0 + indent))
                .pr(px(10.0))
                .py(px(6.0))
                .rounded(px(RADIUS_SM))
                .bg(t.surface)
                .border_1()
                .border_color(t.line)
                .flex()
                .items_center()
                .justify_between()
                .text_size(px(t.fs_xs))
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(div().text_color(t.accent).child(sp.event.clone()))
                        .child(div().text_color(t.fg_3).child(sp.module.clone())),
                )
                .child(div().text_color(t.fg_4).child(format!(
                    "{} {}",
                    sp.status.clone().unwrap_or_default(),
                    sp.duration_ms.map(|d| format!("{d}ms")).unwrap_or_default()
                )))
        }))
        .into_any_element()
}
