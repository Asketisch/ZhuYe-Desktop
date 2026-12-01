//! 主聊天区域控制器与视图（WorkHead、ViewRing、ContextBanner、Hero <-> Chat 过渡及分屏 Diff）。

use gpui_kit::component::IconName;
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;

use crate::app::HostRuntime;
use crate::stores::queue::{select_has_pending_interaction, select_is_turn_running};
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM};
use crate::ui::conversation::chat_ops::render_trajectory_view;
use crate::ui::conversation::home::HomeHeroView;
use crate::ui::conversation::message_list::{MessageListView, TurnActionHandlers};
use crate::ui::conversation::takeovers::TakeoversView;
use crate::ui::input::ComposerView;
use crate::ui::nav::{ChatViewMode, NavController, NavRoute};
use crate::ui::primitives::{badge_pill, icon_btn, pill_btn, theme, tr, tr_vars};
use crate::widgets::code_diff::DiffViewerView;
use crate::widgets::markdown::ImageLightbox;

/// 主对话容器（统一管理首页英雄态、活动对话流、子代理只读查看、轨迹模式及 Diff 分屏）。
pub struct ChatView {
    pub(crate) hero: Entity<HomeHeroView>,
    pub(crate) messages: Entity<MessageListView>,
    pub(crate) sub_messages: Entity<MessageListView>,
    pub(crate) takeovers: Entity<TakeoversView>,
    pub composer: Entity<ComposerView>,
    pub(crate) split_diff: Option<Entity<DiffViewerView>>,
    pub(crate) lightbox: Entity<ImageLightbox>,
    pub(crate) bound_session_id: Option<String>,
    pub(crate) loading: bool,
    pub(crate) error: Option<String>,
    pub(crate) bound_sub_id: Option<String>,
    pub(crate) sub_loading: bool,
    pub(crate) sub_error: Option<String>,
    pub(crate) git_summary: Option<(usize, usize)>,
    pub(crate) bind_seq: u64,
    pub(crate) sub_pop_open: bool,
}

impl ChatView {
    pub fn new(
        lightbox: Entity<ImageLightbox>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let composer = cx.new(|cx| ComposerView::new(window, cx));
        let composer_prefill = composer.downgrade();
        let hero = cx.new(|cx| {
            HomeHeroView::new(
                move |text, window, cx| {
                    let _ = composer_prefill.update(cx, |comp, cx| {
                        comp.prefill(text, None, window, cx);
                    });
                },
                cx,
            )
        });

        let chat_weak = cx.entity().downgrade();
        let handlers = TurnActionHandlers {
            on_fork: Some(std::rc::Rc::new({
                let w = chat_weak.clone();
                move |turn_id, _, cx| {
                    let _ = w.update(cx, |this, cx| this.fork_active(Some(turn_id), cx));
                }
            })),
            on_rewind: Some(std::rc::Rc::new({
                let w = chat_weak.clone();
                move |turn_id, _, cx| {
                    let _ = w.update(cx, |this, cx| this.rewind_to(turn_id, cx));
                }
            })),
            on_edit: Some(std::rc::Rc::new({
                let w = chat_weak.clone();
                move |turn_id, window, cx| {
                    let _ = w.update(cx, |this, cx| this.edit_turn(turn_id, window, cx));
                }
            })),
            on_regenerate: Some(std::rc::Rc::new({
                let w = chat_weak.clone();
                move |turn_id, _, cx| {
                    let _ = w.update(cx, |this, cx| this.regenerate_turn(turn_id, cx));
                }
            })),
            on_continue: Some(std::rc::Rc::new({
                let w = chat_weak.clone();
                move |_, cx| {
                    let _ = w.update(cx, |this, cx| this.continue_turn(cx));
                }
            })),
        };

        let messages = cx.new(|_| MessageListView::new(lightbox.clone(), handlers));
        let sub_messages =
            cx.new(|_| MessageListView::new(lightbox.clone(), TurnActionHandlers::default()));
        let takeovers = cx.new(|cx| TakeoversView::new(window, cx));

        let mut this = Self {
            hero,
            messages,
            sub_messages,
            takeovers,
            composer,
            split_diff: None,
            lightbox,
            bound_session_id: None,
            loading: false,
            error: None,
            bound_sub_id: None,
            sub_loading: false,
            sub_error: None,
            git_summary: None,
            bind_seq: 0,
            sub_pop_open: false,
        };
        this.refresh_split_diff(cx);
        this
    }
}

impl Render for ChatView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_session_binding(cx);

        let t = theme(cx);
        let nav = NavController::entity(cx).read(cx).clone();
        let state = cx
            .try_global::<AgentStoreHandle>()
            .map(|h| h.0.read(cx).state.clone())
            .unwrap_or_default();

        let split_on = cx
            .try_global::<PreferencesStore>()
            .is_some_and(|p| p.snapshot().ui_prefs.chat_diff_split);
        let is_hero = !self.loading && self.error.is_none() && state.turns.is_empty();
        let has_takeover = select_has_pending_interaction(&state);
        let running = select_is_turn_running(&state);
        let running_subs = state
            .subagents
            .last_status
            .as_ref()
            .map(|list| list.len())
            .unwrap_or(0);
        let ctx_warn_pct = state
            .tokens
            .as_ref()
            .zip(state.context_window_size)
            .and_then(|(tk, win)| {
                (win > 0).then(|| {
                    let used = tk.last_call_input.max(tk.turn.input);
                    ((used as f64 / win as f64) * 100.0).min(100.0) as u32
                })
            })
            .filter(|pct| *pct >= 80);

        let title = state
            .loaded_session_id
            .as_deref()
            .map(|id| {
                tr_vars(
                    "chat.sessionTitle",
                    &[("id", id[..id.len().min(8)].to_string())],
                    cx,
                )
            })
            .unwrap_or_else(|| tr("nav.newChat", cx));

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(16.0))
                    .py(px(7.0))
                    .border_b_1()
                    .border_color(t.line)
                    .bg(t.bg)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(t.fs_sm))
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .text_color(t.fg)
                                    .child(title),
                            )
                            .when_some(self.git_summary, |row, (a, d)| {
                                row.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .text_size(px(t.fs_xs))
                                        .child(
                                            div().text_color(t.diff_add_fg).child(format!("+{a}")),
                                        )
                                        .child(
                                            div().text_color(t.diff_del_fg).child(format!("−{d}")),
                                        ),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                pill_btn(
                                    "viewring-chat",
                                    tr("view.chat", cx),
                                    nav.view_mode == ChatViewMode::Chat,
                                    &t,
                                )
                                .on_click(|_, _, cx| {
                                    NavController::set_view_mode(ChatViewMode::Chat, cx)
                                }),
                            )
                            .child(
                                pill_btn(
                                    "viewring-traj",
                                    tr("view.traj", cx),
                                    nav.view_mode == ChatViewMode::Trajectory,
                                    &t,
                                )
                                .on_click(|_, _, cx| {
                                    NavController::set_view_mode(ChatViewMode::Trajectory, cx)
                                }),
                            )
                            .when(self.bound_session_id.is_some(), |row| {
                                row.child(
                                    pill_btn("head-fork", tr("head.fork", cx), false, &t).on_click(
                                        cx.listener(|this, _, _, cx| this.fork_active(None, cx)),
                                    ),
                                )
                            })
                            .child(
                                icon_btn("head-split", IconName::LayoutDashboard, split_on, &t)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(p) = cx.try_global::<PreferencesStore>() {
                                            p.update(|d| {
                                                d.ui_prefs.chat_diff_split =
                                                    !d.ui_prefs.chat_diff_split
                                            });
                                        }
                                        this.refresh_split_diff(cx);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                icon_btn("head-settings", IconName::Settings, false, &t).on_click(
                                    |_, _, cx| NavController::navigate(NavRoute::Settings, cx),
                                ),
                            ),
                    ),
            )
            .child(if let Some((_, child_id)) = nav.active_sub_session {
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(px(16.0))
                            .py(px(6.0))
                            .bg(t.accent_bg)
                            .border_b_1()
                            .border_color(t.accent_line)
                            .child(
                                div()
                                    .text_size(px(t.fs_xs))
                                    .text_color(t.accent)
                                    .child(tr_vars("chat.subagentBanner", &[("id", child_id)], cx)),
                            )
                            .child(
                                pill_btn("sub-back", tr("chat.backToParent", cx), false, &t)
                                    .on_click(|_, _, cx| NavController::close_sub_session(cx)),
                            ),
                    )
                    .child(self.sub_messages.clone())
                    .into_any_element()
            } else if nav.view_mode == ChatViewMode::Trajectory {
                render_trajectory_view(&state.turns, &t, cx)
            } else {
                div()
                    .flex_1()
                    .flex()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .when(self.loading, |col| {
                                col.child(badge_pill(tr("chat.loading", cx), t.fill, t.fg_3, &t))
                            })
                            .when_some(self.error.clone(), |col, err| {
                                col.child(
                                    div()
                                        .m(px(12.0))
                                        .p(px(10.0))
                                        .rounded(px(RADIUS_MD))
                                        .bg(t.danger_bg)
                                        .text_color(t.danger)
                                        .child(err),
                                )
                            })
                            .when_some(ctx_warn_pct, |col, pct| {
                                col.child(
                                    div()
                                        .mx(px(16.0))
                                        .mt(px(8.0))
                                        .px(px(10.0))
                                        .py(px(6.0))
                                        .rounded(px(RADIUS_SM))
                                        .bg(t.warn_bg)
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div().text_size(px(t.fs_xs)).text_color(t.warn).child(
                                                tr_vars(
                                                    "chat.contextWarn",
                                                    &[("pct", pct.to_string())],
                                                    cx,
                                                ),
                                            ),
                                        )
                                        .child(
                                            pill_btn(
                                                "ctx-compact",
                                                tr("chat.compactBtn", cx),
                                                false,
                                                &t,
                                            )
                                            .on_click(
                                                |_, _, cx| {
                                                    if let Some(host) =
                                                        cx.try_global::<HostRuntime>().cloned()
                                                    {
                                                        cx.spawn(async move |_| {
                                                            let _ = host
                                                                .tokio
                                                                .spawn(async move {
                                                                    services::agent::compact(
                                                                        &host.agent,
                                                                        None,
                                                                    )
                                                                    .await
                                                                })
                                                                .await;
                                                        })
                                                        .detach();
                                                    }
                                                },
                                            ),
                                        ),
                                )
                            })
                            .child(if is_hero {
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_center()
                                    .overflow_hidden()
                                    .child(self.hero.clone())
                                    .into_any_element()
                            } else {
                                self.messages.clone().into_any_element()
                            })
                            .when(running_subs > 0 || running, |col| {
                                col.child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .justify_center()
                                        .px(px(16.0))
                                        .pb(px(4.0))
                                        .child(
                                            div()
                                                .w_full()
                                                .max_w(px(780.0))
                                                .flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .when(running_subs > 0, |row| {
                                                    row.child(
                                                        pill_btn(
                                                            "session-dock-subagents",
                                                            tr_vars(
                                                                "chat.subagentsBtn",
                                                                &[(
                                                                    "count",
                                                                    running_subs.to_string(),
                                                                )],
                                                                cx,
                                                            ),
                                                            self.sub_pop_open,
                                                            &t,
                                                        )
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.sub_pop_open = !this.sub_pop_open;
                                                            cx.notify();
                                                        })),
                                                    )
                                                })
                                                .when(running, |row| {
                                                    row.child(badge_pill(
                                                        tr("chat.streamingBadge", cx),
                                                        t.accent_bg,
                                                        t.accent,
                                                        &t,
                                                    ))
                                                }),
                                        ),
                                )
                            })
                            .child(if has_takeover {
                                div()
                                    .w_full()
                                    .flex()
                                    .justify_center()
                                    .px(px(16.0))
                                    .pb(px(12.0))
                                    .child(self.takeovers.clone())
                                    .into_any_element()
                            } else {
                                self.composer.clone().into_any_element()
                            }),
                    )
                    .when(split_on && !is_hero && self.split_diff.is_some(), |row| {
                        row.child(
                            div()
                                .w(px(380.0))
                                .h_full()
                                .border_l_1()
                                .border_color(t.line)
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .px(px(10.0))
                                        .py(px(6.0))
                                        .border_b_1()
                                        .border_color(t.line)
                                        .text_size(px(t.fs_xs))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(t.fg_3)
                                        .child(tr("chat.diffHeader", cx)),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .overflow_hidden()
                                        .child(self.split_diff.clone().expect("checked")),
                                ),
                        )
                    })
                    .into_any_element()
            })
            .child(self.lightbox.clone())
    }
}
