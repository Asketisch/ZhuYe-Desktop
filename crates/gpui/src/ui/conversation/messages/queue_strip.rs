//! 排队跟进消息条组件（队列查看、立即发送 steer、移出队列）。

use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, div, px,
};

use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::stores::types::QueuedMessage;
use crate::theme::tokens::{RADIUS_MD, RADIUS_XS, ZhuyeTheme};
use crate::ui::primitives::{pill_btn, tr, with_tooltip};

/// 渲染消息流底部「排队中消息」控制卡片。
pub(crate) fn render_queued_strip(
    queued: Vec<QueuedMessage>,
    t: &ZhuyeTheme,
    cx: &App,
) -> AnyElement {
    if queued.is_empty() {
        return div().into_any_element();
    }
    let count = queued.len();
    let defer_key = cx.try_global::<AgentStoreHandle>().and_then(|h| {
        let store = h.0.read(cx);
        use crate::stores::queue::QueueDeferReason;
        crate::stores::queue::select_queue_defer_reason(store.state(), store.goal_snapshot()).map(
            |reason| match reason {
                QueueDeferReason::GoalActive => "dock.queue.waitingGoal",
                QueueDeferReason::GoalUnfinished => "dock.queue.waitingGoalUnfinished",
                QueueDeferReason::BackgroundTask => "dock.queue.waitingBackground",
                QueueDeferReason::AwaitingContinuation => "dock.queue.waitingContinuation",
                QueueDeferReason::GoalAndBackgroundTask => "dock.queue.waitingGoalAndBackground",
            },
        )
    });
    let header_text = match defer_key {
        Some(key) => format!("{} ({count}) · {}", tr("dock.queue", cx), tr(key, cx)),
        None => format!("{} ({count})", tr("dock.queue", cx)),
    };
    div()
        .id("queued-strip")
        .debug_selector(|| "queued-strip".into())
        .p(px(10.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(t.fs_xs))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(t.fg_3)
                .child(header_text),
        )
        .children(queued.into_iter().map(|q| {
            let qid_steer = q.id.clone();
            let qid_rm = q.id.clone();
            let items = q.items.clone();
            let preview_for_inject = q.preview.clone();
            let ws_for_inject = q.workspace.clone();
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .px(px(8.0))
                .py(px(4.0))
                .rounded(px(RADIUS_XS))
                .bg(t.surface_2)
                .child(
                    div()
                        .flex_1()
                        .overflow_hidden()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_2)
                        .child(q.preview),
                )
                .child(with_tooltip(
                    pill_btn(
                        gpui_kit::SharedString::from(format!("q-steer-{qid_steer}")),
                        tr("dock.queue.pushNow", cx),
                        false,
                        t,
                    )
                    .on_click(move |_, _, cx| {
                        if let (Some(host), Some(h)) = (
                            cx.try_global::<HostRuntime>().cloned(),
                            cx.try_global::<AgentStoreHandle>().cloned(),
                        ) {
                            h.0.update(cx, |s, cx| {
                                s.steer_now_from_queue(
                                    &qid_steer,
                                    preview_for_inject.clone(),
                                    items.clone(),
                                    ws_for_inject.clone(),
                                    host.agent.clone(),
                                    cx,
                                );
                            });
                        }
                    }),
                    tr("dock.queue.pushNowTip", cx),
                ))
                .child(
                    pill_btn(
                        gpui_kit::SharedString::from(format!("q-rm-{qid_rm}")),
                        "×",
                        false,
                        t,
                    )
                    .on_click(move |_, _, cx| {
                        if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                            h.0.update(cx, |s, cx| {
                                s.remove_queued_message(&qid_rm, cx);
                            });
                        }
                    }),
                )
        }))
        .into_any_element()
}
