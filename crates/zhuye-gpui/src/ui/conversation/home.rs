//! 对话英雄态主页视图（烛夜动态徽记 + 问候语 + 最近会话速览）。

use chrono::Timelike as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_protocol::SessionInfo;

use crate::app::HostRuntime;
use crate::theme::tokens::RADIUS_LG;
use crate::ui::harness::sidebar_row::session_display_title;
use crate::ui::nav::NavController;
use crate::ui::primitives::{badge_pill, theme, tr};
use crate::widgets::emblem::ZhuyeEmblemView;

/// 居中英雄态渲染视图（在 `turns.is_empty()` 时显示于输入框上方）。
pub struct HomeHeroView {
    pub(crate) emblem: Entity<ZhuyeEmblemView>,
    recent_sessions: Vec<SessionInfo>,
    last_workspace_rev: u64,
    last_session_reload_seq: u64,
}

impl HomeHeroView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let emblem = cx.new(|cx| ZhuyeEmblemView::new(px(230.0), false, cx));
        let nav = NavController::entity(cx);
        let nav_snap = nav.read(cx);
        let initial_rev = nav_snap.workspace_rev;
        let initial_reload_seq = nav_snap.session_reload_seq;
        let mut this = Self {
            emblem,
            recent_sessions: Vec::new(),
            last_workspace_rev: initial_rev,
            last_session_reload_seq: initial_reload_seq,
        };
        cx.observe(&nav, |this, nav, cx| {
            let snap = nav.read(cx);
            let rev = snap.workspace_rev;
            let reload_seq = snap.session_reload_seq;
            if rev != this.last_workspace_rev || reload_seq != this.last_session_reload_seq {
                this.last_workspace_rev = rev;
                this.last_session_reload_seq = reload_seq;
                this.refresh_recent(cx);
            }
            cx.notify();
        })
        .detach();
        cx.observe_global::<crate::i18n::I18nState>(|_, cx| cx.notify())
            .detach();
        if let Some(agent_store) = cx
            .try_global::<crate::stores::AgentStoreHandle>()
            .map(|h| h.0.clone())
        {
            cx.observe(&agent_store, |_, _, cx| cx.notify()).detach();
        }
        this.refresh_recent(cx);
        this
    }

    pub fn refresh_recent(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let list = host
                .spawn(async move {
                    services::sessions::list_sessions(None, Some(4), Some(0)).unwrap_or_default()
                })
                .await
                .unwrap_or_default();
            let _ = weak.update(cx, |this, cx| {
                this.recent_sessions = list;
                cx.notify();
            });
        })
        .detach();
    }

    #[cfg(all(test, feature = "test-support"))]
    pub(crate) fn last_session_reload_seq(&self) -> u64 {
        self.last_session_reload_seq
    }

    fn greeting(cx: &App) -> String {
        let hour = chrono::Local::now().hour();
        if hour < 12 {
            tr("home.greeting.morning", cx)
        } else if hour < 18 {
            tr("home.greeting.afternoon", cx)
        } else {
            tr("home.greeting.evening", cx)
        }
    }
}

impl Render for HomeHeroView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let active_ws = cx
            .try_global::<HostRuntime>()
            .and_then(|rt| rt.agent.active_workspace());
        let ws = active_ws
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let ws_short = if ws.is_empty() {
            tr("composer.top.noWorkspace", cx)
        } else {
            ws.rsplit(['/', '\\'])
                .find(|s| !s.is_empty())
                .unwrap_or(&ws)
                .to_string()
        };
        let has_ws = active_ws.is_some();
        let fill_2 = t.fill_2;

        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(14.0))
            .px(px(20.0))
            .py(px(20.0))
            .child(self.emblem.clone())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(t.fs_2xl))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(t.fg)
                            .child(Self::greeting(cx)),
                    )
                    .when(!ws_short.is_empty(), |this| {
                        this.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(px(t.fs_sm))
                                .text_color(if has_ws { t.fg_3 } else { t.fg_4 })
                                .child(
                                    Icon::new(IconName::Folder)
                                        .size(px(13.0))
                                        .text_color(if has_ws { t.accent } else { t.fg_4 }),
                                )
                                .child(ws_short),
                        )
                    }),
            )
            // 最近会话快速接续卡片
            .when(!self.recent_sessions.is_empty(), |this| {
                this.child(
                    div()
                        .w_full()
                        .max_w(px(620.0))
                        .mt(px(4.0))
                        .flex()
                        .flex_wrap()
                        .justify_center()
                        .gap(px(8.0))
                        .children(self.recent_sessions.iter().map(|sess| {
                            let sid = sess.session_id.to_string();
                            let title = session_display_title(sess, cx);
                            div()
                                .id(gpui_kit::SharedString::from(format!("hero-rec-{sid}")))
                                .px(px(10.0))
                                .py(px(6.0))
                                .rounded(px(RADIUS_LG))
                                .bg(t.surface_2)
                                .border_1()
                                .border_color(t.line)
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .cursor_pointer()
                                .hover(move |s| s.bg(fill_2))
                                .on_click(move |_, _, cx| {
                                    NavController::open_session(sid.clone(), cx);
                                })
                                .child(
                                    div()
                                        .max_w(px(180.0))
                                        .overflow_hidden()
                                        .text_size(px(t.fs_xs))
                                        .text_color(t.fg_2)
                                        .child(title),
                                )
                                .child(badge_pill(
                                    format!("{}m", sess.message_count),
                                    t.fill,
                                    t.fg_4,
                                    &t,
                                ))
                        })),
                )
            })
    }
}
