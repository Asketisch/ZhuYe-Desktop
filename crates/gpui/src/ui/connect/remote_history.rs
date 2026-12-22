//! 远端历史会话与断线/活跃会话展示条渲染（从 `remote_ssh.rs` 拆分以严格遵守 ≤ 500 行上限）。

use gpui_kit::{
    Context, ParentElement as _, StatefulInteractiveElement as _, Styled, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::connect::{RemoteHistorySession, RemoteSessionInfo};

use super::remote_page::RemotePageView;
use crate::theme::tokens::{RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{badge_pill, pill_btn, tr};

impl RemotePageView {
    pub(super) fn render_remote_session_row(
        &self,
        s: &RemoteSessionInfo,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let sid_b = s.sid.clone();
        let sid_c = s.sid.clone();
        let sid_r = s.sid.clone();
        let host_r = s.host.clone();
        let cwd_r = s.cwd.clone();
        let sid_d = s.sid.clone();
        div()
            .px(px(12.0))
            .py(px(9.0))
            .rounded(px(RADIUS_SM))
            .bg(t.surface_2)
            .border_1()
            .border_color(if s.is_foreground { t.accent } else { t.line })
            .when(s.is_foreground, |el| el.border_l_2())
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(180.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .w(px(7.0))
                                    .h(px(7.0))
                                    .rounded_full()
                                    .bg(if s.connected { t.ok } else { t.danger }),
                            )
                            .child(
                                div()
                                    .text_size(px(t.fs_sm))
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .text_color(t.fg)
                                    .truncate()
                                    .child(format!("{} · {}", s.host, s.sid)),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_3)
                            .truncate()
                            .child(s.cwd.clone()),
                    )
                    .when(!s.connected, |col| {
                        col.when_some(s.disconnect_reason.clone(), |col, msg| {
                            col.child(div().text_size(px(t.fs_xs)).text_color(t.danger).child(msg))
                        })
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(5.0))
                    .when(s.is_foreground, |r| {
                        r.child(badge_pill(
                            tr("remote.ssh.foreground", cx),
                            t.accent_soft,
                            t.accent,
                            t,
                        ))
                    })
                    .when(!s.connected, |r| {
                        r.child(badge_pill(
                            tr("remote.ssh.disconnectedBadge", cx),
                            t.danger_bg,
                            t.danger,
                            t,
                        ))
                        .child(
                            pill_btn(
                                gpui_kit::SharedString::from(format!("rs-resume-{}", s.sid)),
                                tr("remote.ssh.resumeBtn", cx),
                                true,
                                t,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.resume_ssh_session(
                                        host_r.clone(),
                                        sid_r.clone(),
                                        Some(cwd_r.clone()),
                                        false,
                                        cx,
                                    );
                                },
                            )),
                        )
                    })
                    .when(s.connected, |r| {
                        r.child(
                            pill_btn(
                                gpui_kit::SharedString::from(format!("rs-bind-{}", s.sid)),
                                tr("remote.ssh.setForeground", cx),
                                !s.is_foreground,
                                t,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| this.bind_remote_session(sid_b.clone(), cx),
                            )),
                        )
                    })
                    .child(
                        pill_btn(
                            gpui_kit::SharedString::from(format!("rs-chat-{}", s.sid)),
                            tr("remote.ssh.openChat", cx),
                            true,
                            t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_remote_chat(sid_c.clone(), cx)
                        })),
                    )
                    .child(
                        pill_btn(
                            gpui_kit::SharedString::from(format!("rs-disc-{}", s.sid)),
                            tr("remote.ssh.disconnect", cx),
                            false,
                            t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.disconnect_remote_session(sid_d.clone(), cx)
                        })),
                    ),
            )
    }

    pub(super) fn render_remote_history_section(
        &self,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .pt(px(4.0))
            .child(
                div()
                    .text_size(px(t.fs_xs))
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(t.fg_3)
                    .child(tr("remote.ssh.historyTitle", cx)),
            )
            .when(self.history.is_empty(), |col| {
                col.child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_4)
                        .child(tr("remote.ssh.noHistory", cx)),
                )
            })
            .children(
                self.history
                    .iter()
                    .map(|h| self.render_history_row(h, t, cx)),
            )
    }

    fn render_history_row(
        &self,
        h: &RemoteHistorySession,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let host_c = h.host.clone();
        let sid_c = h.sid.clone();
        let cwd_c = h.cwd.clone();
        let label = h.title.as_deref().unwrap_or(&h.sid);
        let meta = format!(
            "{} · {} · {} msgs",
            h.host,
            if h.cwd.is_empty() { "~" } else { &h.cwd },
            h.message_count
        );
        div()
            .px(px(12.0))
            .py(px(8.0))
            .rounded(px(RADIUS_SM))
            .bg(t.bg_2)
            .border_1()
            .border_color(t.line)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(t.fs_sm))
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .text_color(t.fg)
                            .truncate()
                            .child(label.to_string()),
                    )
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_4)
                            .truncate()
                            .child(meta),
                    ),
            )
            .child(
                pill_btn(
                    gpui_kit::SharedString::from(format!("rhist-res-{}", h.sid)),
                    tr("remote.ssh.resumeBtn", cx),
                    true,
                    t,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.resume_ssh_session(
                        host_c.clone(),
                        sid_c.clone(),
                        (!cwd_c.is_empty()).then_some(cwd_c.clone()),
                        true,
                        cx,
                    );
                })),
            )
    }
}
