//! 标题栏右上角铃铛通知收件箱抽屉（复刻 affectUI Pro Agent Inbox：分类筛选、就地批准/拒绝、直达会话）。

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_protocol::ReviewDecision;

use crate::stores::{AgentStoreHandle, ShellUiHandle};
use crate::theme::tokens::{RADIUS_LG, RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::conversation::takeover::approval_chrome::{
    approval_risk_badge, approval_risk_spec, respond_approval,
};
use crate::ui::nav::{NavController, ShellActions};
use crate::ui::primitives::{badge_pill, danger_btn, pill_btn, theme, tr};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum InboxFilter {
    #[default]
    All,
    Pending,
    Notices,
}

type InboxSig = (
    Vec<String>,
    Vec<String>,
    Vec<String>,
    Vec<String>,
    Option<String>,
    (usize, Option<String>, Option<String>),
);

fn compute_inbox_sig(st: &crate::stores::types::AgentState) -> InboxSig {
    (
        st.pending_approvals()
            .iter()
            .map(|a| a.id.clone())
            .collect(),
        st.pending_questions()
            .iter()
            .map(|q| q.id.clone())
            .collect(),
        st.pending_ask_user().iter().map(|u| u.id.clone()).collect(),
        st.pending_elicitations()
            .iter()
            .map(|e| e.id.clone())
            .collect(),
        st.pending_plan().map(|p| p.id.clone()),
        crate::ui::nav::toast_sig(st.toasts()),
    )
}

/// 标题栏右上角铃铛通知收件箱抽屉（支持筛选、就地审批与跳转）。
pub struct InboxOverlay {
    filter: InboxFilter,
    last_open: bool,
    last_sig: InboxSig,
}

impl InboxOverlay {
    /// 构造通知收件箱抽屉实例并监听开关与待处理状态变更。
    pub fn new(cx: &mut Context<Self>) -> Self {
        let initial_open = cx
            .try_global::<ShellUiHandle>()
            .is_some_and(|h| h.0.read(cx).inbox_open);
        let initial_sig = cx
            .try_global::<AgentStoreHandle>()
            .map(|h| compute_inbox_sig(h.0.read(cx).state()))
            .unwrap_or_default();
        if let Some(shell) = cx.try_global::<ShellUiHandle>().map(|h| h.0.clone()) {
            cx.observe(&shell, |this, sh, cx| {
                let open = sh.read(cx).inbox_open;
                if open != this.last_open {
                    this.last_open = open;
                    if open && let Some(st) = cx.try_global::<AgentStoreHandle>() {
                        this.last_sig = compute_inbox_sig(st.0.read(cx).state());
                    }
                    cx.notify();
                }
            })
            .detach();
        }
        if let Some(store) = cx.try_global::<AgentStoreHandle>().map(|h| h.0.clone()) {
            cx.observe(&store, |this, ent, cx| {
                if !this.last_open {
                    return;
                }
                let next = compute_inbox_sig(ent.read(cx).state());
                if next != this.last_sig {
                    this.last_sig = next;
                    cx.notify();
                }
            })
            .detach();
        }
        Self {
            filter: InboxFilter::All,
            last_open: initial_open,
            last_sig: initial_sig,
        }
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
        let snap = cx
            .try_global::<AgentStoreHandle>()
            .map(|h| h.0.read(cx).state().inbox_snapshot())
            .unwrap_or_default();

        let pending_count = snap.pending_approvals.len()
            + snap.pending_questions.len()
            + snap.pending_ask_user.len()
            + snap.pending_elicitations.len()
            + usize::from(snap.pending_plan.is_some());
        let show_pending = matches!(self.filter, InboxFilter::All | InboxFilter::Pending);
        let show_notices = matches!(self.filter, InboxFilter::All | InboxFilter::Notices);
        let visible_empty =
            (!show_pending || pending_count == 0) && (!show_notices || snap.toasts.is_empty());

        let tabs = [
            (InboxFilter::All, tr("inbox.filter.all", cx)),
            (
                InboxFilter::Pending,
                format!("{} ({pending_count})", tr("inbox.filter.pending", cx)),
            ),
            (
                InboxFilter::Notices,
                format!("{} ({})", tr("inbox.filter.notices", cx), snap.toasts.len()),
            ),
        ];

        div()
            .id("zhuye-inbox-drawer")
            .absolute()
            .top(px(44.0))
            .right(px(14.0))
            .w(px(368.0))
            .max_h(px(460.0))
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
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(t.fs_sm))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(tr("notifications.title", cx)),
                            )
                            .when(pending_count > 0, |r| {
                                r.child(badge_pill(
                                    pending_count.to_string(),
                                    t.warn_bg,
                                    t.warn,
                                    &t,
                                ))
                            }),
                    )
                    .child(
                        pill_btn("inbox-close", tr("common.close", cx), false, &t)
                            .on_click(|_, _, cx| ShellActions::toggle_inbox(cx)),
                    ),
            )
            .child(
                div()
                    .px(px(10.0))
                    .py(px(6.0))
                    .border_b_1()
                    .border_color(t.line.opacity(0.65))
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .children(tabs.into_iter().map(|(kind, label)| {
                        pill_btn(
                            SharedString::from(format!("inbox-tab-{kind:?}")),
                            label,
                            self.filter == kind,
                            &t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.filter = kind;
                            cx.notify();
                        }))
                    })),
            )
            .child(
                div()
                    .id("inbox-scroll")
                    .flex_1()
                    .overflow_y_scrollbar()
                    .p(px(10.0))
                    .flex()
                    .flex_col()
                    .gap(px(7.0))
                    .when(visible_empty, |this| {
                        this.child(
                            div()
                                .py(px(24.0))
                                .flex()
                                .justify_center()
                                .text_size(px(t.fs_sm))
                                .text_color(t.fg_4)
                                .child(tr("common.none", cx)),
                        )
                    })
                    .when(show_pending, |list| {
                        list.children(snap.pending_approvals.iter().map(|ap| {
                            let is_hook =
                                matches!(ap.kind, crate::stores::types::PendingApprovalKind::Hook);
                            let (_, _, risk_fg) = approval_risk_spec(ap.risk, &t);
                            let id_a = ap.id.clone();
                            let id_d = ap.id.clone();
                            div()
                                .p(px(9.0))
                                .rounded(px(RADIUS_MD))
                                .bg(t.surface)
                                .border_1()
                                .border_color(risk_fg.opacity(0.42))
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .flex_wrap()
                                        .child(badge_pill(
                                            tr("composer.controls.approval", cx),
                                            t.warn_bg,
                                            t.warn,
                                            &t,
                                        ))
                                        .child(approval_risk_badge(ap.risk, &t, cx)),
                                )
                                .child(
                                    div()
                                        .text_size(px(t.fs_xs))
                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                        .text_color(t.fg)
                                        .child(ap.title.clone()),
                                )
                                .when(!ap.preview.trim().is_empty(), |card| {
                                    card.child(
                                        div()
                                            .px(px(7.0))
                                            .py(px(5.0))
                                            .rounded(px(RADIUS_SM))
                                            .bg(t.bg)
                                            .text_size(px(t.fs_xs - 1.0))
                                            .text_color(t.fg_3)
                                            .truncate()
                                            .child(ap.preview.clone()),
                                    )
                                })
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            pill_btn(
                                                SharedString::from(format!("inbox-ok-{}", ap.id)),
                                                tr("approval.approve", cx),
                                                true,
                                                &t,
                                            )
                                            .on_click(
                                                move |_, _, cx| {
                                                    respond_approval(
                                                        id_a.clone(),
                                                        is_hook,
                                                        ReviewDecision::Approve,
                                                        cx,
                                                    );
                                                },
                                            ),
                                        )
                                        .child(
                                            danger_btn(
                                                SharedString::from(format!("inbox-no-{}", ap.id)),
                                                tr("approval.deny", cx),
                                                &t,
                                            )
                                            .on_click(
                                                move |_, _, cx| {
                                                    respond_approval(
                                                        id_d.clone(),
                                                        is_hook,
                                                        ReviewDecision::Deny {
                                                            reason: tr("approval.deniedByUser", cx),
                                                        },
                                                        cx,
                                                    );
                                                },
                                            ),
                                        ),
                                )
                        }))
                        .children(snap.pending_questions.iter().map(|q| {
                            jump_inbox_row(
                                SharedString::from(format!("inbox-q-{}", q.id)),
                                &tr("harness.inbox.kindAsk", cx),
                                q.questions.first().map_or("", |x| x.question.as_str()),
                                t.accent,
                                &t,
                                cx,
                            )
                        }))
                        .children(snap.pending_ask_user.iter().map(|u| {
                            jump_inbox_row(
                                SharedString::from(format!("inbox-ask-{}", u.id)),
                                &tr("harness.inbox.kindAsk", cx),
                                &u.prompt,
                                t.accent,
                                &t,
                                cx,
                            )
                        }))
                        .children(snap.pending_elicitations.iter().map(|el| {
                            let msg = format!("{}: {}", el.server, el.message);
                            jump_inbox_row(
                                SharedString::from(format!("inbox-mcp-{}", el.id)),
                                "MCP",
                                &msg,
                                t.warn,
                                &t,
                                cx,
                            )
                        }))
                        .when_some(
                            snap.pending_plan.clone(),
                            |this, pl| {
                                this.child(jump_inbox_row(
                                    SharedString::from("inbox-plan"),
                                    &tr("plan.title", cx),
                                    &pl.content,
                                    t.accent,
                                    &t,
                                    cx,
                                ))
                            },
                        )
                    })
                    .when(show_notices, |list| {
                        list.children(snap.toasts.iter().rev().take(8).map(|toast| {
                            inbox_row(&tr("inbox.toast", cx), &toast.message, t.fg_3, &t)
                        }))
                    }),
            )
            .into_any_element()
    }
}

fn jump_inbox_row(
    id: SharedString,
    tag: &str,
    text: &str,
    color: gpui_kit::Hsla,
    t: &ZhuyeTheme,
    cx: &App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let hover = t.fill;
    div()
        .id(id)
        .p(px(8.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(|_, _, cx| {
            ShellActions::toggle_inbox(cx);
            NavController::go_chat(cx);
        })
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(badge_pill(tag, color.opacity(0.16), color, t))
                .child(
                    div()
                        .text_size(px(t.fs_xs - 1.5))
                        .text_color(t.accent)
                        .child(tr("inbox.jumpToChat", cx)),
                ),
        )
        .child(
            div()
                .text_size(px(t.fs_xs))
                .text_color(t.fg_2)
                .child(text.to_string()),
        )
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
