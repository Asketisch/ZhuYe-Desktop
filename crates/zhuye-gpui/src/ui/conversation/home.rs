//! 对话英雄态主页视图（烛夜动态徽记 + 问候语 + 快捷提示词模板 + 最近会话速览）。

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
use crate::theme::tokens::{RADIUS_LG, RADIUS_MD};
use crate::ui::harness::sidebar_row::session_display_title;
use crate::ui::nav::NavController;
use crate::ui::primitives::{badge_pill, theme, tr};
use crate::widgets::emblem::ZhuyeEmblemView;

type PrefillHandler = Box<dyn Fn(String, &mut Window, &mut App) + 'static>;

/// 居中英雄态渲染视图（在 `turns.is_empty()` 时显示于输入框上方）。
pub struct HomeHeroView {
    emblem: Entity<ZhuyeEmblemView>,
    recent_sessions: Vec<SessionInfo>,
    on_prefill: Option<PrefillHandler>,
}

impl HomeHeroView {
    pub fn new(
        on_prefill: impl Fn(String, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let emblem = cx.new(|cx| ZhuyeEmblemView::new(px(92.0), false, cx));
        let mut this = Self {
            emblem,
            recent_sessions: Vec::new(),
            on_prefill: Some(Box::new(on_prefill)),
        };
        this.refresh_recent(cx);
        this
    }

    pub fn refresh_recent(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let list = host
                .tokio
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
        let ws = cx
            .try_global::<HostRuntime>()
            .map(|rt| rt.agent.workspace().display().to_string())
            .unwrap_or_default();
        let ws_short = ws
            .rsplit(['/', '\\'])
            .find(|s| !s.is_empty())
            .unwrap_or(&ws)
            .to_string();
        let fill = t.fill;
        let fill_2 = t.fill_2;

        let starters: [(&'static str, &'static str); 4] = [
            (
                "home.starter.explain.label",
                "Explain the project architecture and key entry points.",
            ),
            (
                "home.starter.tests.label",
                "Run the test suite and investigate any failing test.",
            ),
            (
                "home.starter.review.label",
                "Review uncommitted git diff for correctness and style.",
            ),
            (
                "home.starter.refactor.label",
                "Identify overly large modules and propose clean splits.",
            ),
        ];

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
                                .text_color(t.fg_3)
                                .child(
                                    Icon::new(IconName::Folder)
                                        .size(px(13.0))
                                        .text_color(t.accent),
                                )
                                .child(ws_short),
                        )
                    }),
            )
            // 快捷提示词芯片行
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(px(8.0))
                    .max_w(px(640.0))
                    .children(
                        starters
                            .into_iter()
                            .enumerate()
                            .map(|(idx, (key, prompt))| {
                                let label = tr(key, cx);
                                let p_text = prompt.to_string();
                                div()
                                    .id(gpui_kit::SharedString::from(format!("hero-starter-{idx}")))
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .rounded(px(RADIUS_MD))
                                    .bg(t.surface)
                                    .border_1()
                                    .border_color(t.line)
                                    .text_size(px(t.fs_sm))
                                    .text_color(t.fg_2)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(fill))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if let Some(cb) = &this.on_prefill {
                                            cb(p_text.clone(), window, cx);
                                        }
                                    }))
                                    .child(label)
                            }),
                    ),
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
