//! 标题栏右上角铃铛通知收件箱抽屉（汇聚挂起交互与最近 Toast）。

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use crate::stores::{AgentStoreHandle, ShellUiHandle};
use crate::theme::tokens::{RADIUS_LG, RADIUS_MD, ZhuyeTheme};
use crate::ui::nav::ShellActions;
use crate::ui::primitives::{badge_pill, pill_btn, theme, tr};

/// 标题栏右上角铃铛通知收件箱抽屉（汇聚挂起交互 + 最近 Toast）。
pub struct InboxOverlay;

impl InboxOverlay {
    /// 构造通知收件箱抽屉实例。
    pub fn new() -> Self {
        Self
    }
}

impl Default for InboxOverlay {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for InboxOverlay {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let open = cx
            .try_global::<ShellUiHandle>()
            .is_some_and(|h| h.0.read(cx).inbox_open);
        if !open {
            return div().into_any_element();
        }
        let t = theme(cx);
        let state = cx
            .try_global::<AgentStoreHandle>()
            .map(|h| h.0.read(cx).state.clone())
            .unwrap_or_default();

        div()
            .id("zhuye-inbox-drawer")
            .absolute()
            .top(px(44.0))
            .right(px(14.0))
            .w(px(340.0))
            .max_h(px(420.0))
            .rounded(px(RADIUS_LG))
            .bg(t.surface_2)
            .border_1()
            .border_color(t.line_2)
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(12.0))
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(t.line)
                    .child(
                        div()
                            .text_size(px(t.fs_sm))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(t.fg)
                            .child("Notifications"),
                    )
                    .child(
                        pill_btn("inbox-close", tr("common.close", cx), false, &t)
                            .on_click(|_, _, cx| ShellActions::toggle_inbox(cx)),
                    ),
            )
            .child(
                div()
                    .id("inbox-scroll")
                    .flex_1()
                    .overflow_y_scrollbar()
                    .p(px(10.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .when(
                        state.pending_approvals.is_empty()
                            && state.pending_questions.is_empty()
                            && state.pending_ask_user.is_empty()
                            && state.pending_plan.is_none()
                            && state.toasts.is_empty(),
                        |this| {
                            this.child(
                                div()
                                    .py(px(24.0))
                                    .flex()
                                    .justify_center()
                                    .text_size(px(t.fs_sm))
                                    .text_color(t.fg_4)
                                    .child(tr("common.none", cx)),
                            )
                        },
                    )
                    .children(
                        state
                            .pending_approvals
                            .iter()
                            .map(|ap| inbox_row("Approval", &ap.title, t.warn, &t)),
                    )
                    .children(state.pending_questions.iter().map(|q| {
                        inbox_row(
                            "Question",
                            q.questions.first().map_or("", |x| x.question.as_str()),
                            t.accent,
                            &t,
                        )
                    }))
                    .when_some(state.pending_plan.clone(), |this, pl| {
                        this.child(inbox_row("Plan", &pl.content, t.accent, &t))
                    })
                    .children(
                        state
                            .toasts
                            .iter()
                            .rev()
                            .take(8)
                            .map(|toast| inbox_row("Toast", &toast.message, t.fg_3, &t)),
                    ),
            )
            .into_any_element()
    }
}

fn inbox_row(tag: &str, text: &str, color: gpui_kit::Hsla, t: &ZhuyeTheme) -> gpui_kit::Div {
    div()
        .p(px(8.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(badge_pill(tag, color.opacity(0.16), color, t))
        .child(
            div()
                .text_size(px(t.fs_xs))
                .text_color(t.fg_2)
                .child(text.to_string()),
        )
}
