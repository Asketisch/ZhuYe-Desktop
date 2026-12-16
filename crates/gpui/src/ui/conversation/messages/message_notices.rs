//! 消息流顶部历史提示条组件（对齐对话域视觉语言并守 `message_list.rs` ≤ 500 行预算）。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{App, Div, InteractiveElement as _, ParentElement as _, Stateful, Styled, div, px};

use crate::theme::tokens::{RADIUS_MD, ZhuyeTheme};
use crate::ui::primitives::tr;

/// 渲染历史早期分片因旧版滚动保留上限丢失时的诚实说明横幅（置于消息流最顶端）。
pub(crate) fn render_truncated_history_notice(t: &ZhuyeTheme, cx: &App) -> Stateful<Div> {
    div()
        .id("chat-history-truncated-banner")
        .debug_selector(|| "chat-history-truncated-banner".into())
        .w_full()
        .p(px(12.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface_2)
        .border_1()
        .border_color(t.line_2)
        .flex()
        .items_start()
        .gap(px(10.0))
        .child(
            div().pt(px(1.0)).child(
                Icon::new(IconName::TriangleAlert)
                    .size(px(15.0))
                    .text_color(t.warn),
            ),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(t.fg)
                        .child(tr("chat.historyTruncated.title", cx)),
                )
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_3)
                        .child(tr("chat.historyTruncated.desc", cx)),
                ),
        )
}
