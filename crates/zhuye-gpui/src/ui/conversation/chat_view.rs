//! 主聊天区域控制器与视图（WorkHead、ViewRing、ContextBanner、Hero <-> Chat 过渡及分屏 Diff）。

use crate::app::HostRuntime;
use crate::stores::queue::{select_has_blocking_form_takeover, select_is_turn_running};
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::theme::tokens::RADIUS_MD;
use crate::ui::conversation::chat_ops::{render_context_warn_banner, render_trajectory_view};
use crate::ui::conversation::home::HomeHeroView;
use crate::ui::conversation::message_list::{MessageListView, TurnActionHandlers};
use crate::ui::conversation::takeovers::TakeoversView;
use crate::ui::harness::plan_dock::render_chat_plan_capsule;
use crate::ui::harness::todo_capsule::{
    CapsulePanelState, apply_capsule_open, render_capsule_toggle_btn, render_chat_capsule_overlay,
    render_chat_goal_capsule, render_chat_todo_capsule, spawn_git_meta_refresh,
};
use crate::ui::input::ComposerView;
use crate::ui::nav::{ChatViewMode, NavController};
use crate::ui::primitives::{badge_pill, icon_btn_tip, pill_btn, status_dot, theme, tr, tr_vars};
use crate::widgets::code_diff::DiffViewerView;
use crate::widgets::markdown::ImageLightbox;
use gpui_kit::component::IconName;
use gpui_kit::{
    AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;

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
    pub(crate) git_branch: Option<String>,
    pub(crate) git_summary: Option<(usize, usize)>,
    pub(crate) bind_seq: u64,
    pub(crate) sub_pop_open: bool,
    pub(crate) todo_pop_open: bool,
    pub(crate) bg_strip_collapsed: bool,
    pub(crate) capsule_sections: CapsulePanelState,
    pub(crate) focus_handle: FocusHandle,
}

impl ChatView {
    pub fn new(
        lightbox: Entity<ImageLightbox>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let composer = cx.new(|cx| ComposerView::new(window, cx));
        let hero = cx.new(HomeHeroView::new);
        let handlers = Self::build_turn_handlers(cx);

        let messages = cx.new(|cx| MessageListView::new(lightbox.clone(), handlers, cx));
        let sub_messages =
            cx.new(|cx| MessageListView::new(lightbox.clone(), TurnActionHandlers::default(), cx));
        let takeovers = cx.new(|cx| TakeoversView::new(window, cx));
        let capsule_open = cx
            .try_global::<PreferencesStore>()
            .is_some_and(|p| p.snapshot().shell_ui.capsule_open);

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
            git_branch: None,
            git_summary: None,
            bind_seq: 0,
            sub_pop_open: false,
            todo_pop_open: capsule_open,
            bg_strip_collapsed: false,
            capsule_sections: CapsulePanelState::default(),
            focus_handle: cx.focus_handle(),
        };
        this.install_observers(cx);
        this.sync_session_binding(cx);
        this.refresh_split_diff(cx);
        spawn_git_meta_refresh(cx);
        this
    }
}

impl Render for ChatView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let nav = NavController::entity(cx).read(cx).clone();
        let (state, stored_goal_snapshot, has_turns, has_takeover, running) = cx
            .try_global::<AgentStoreHandle>()
            .map(|h| {
                let s = h.0.read(cx);
                let st = s.state();
                let include_turns = nav.view_mode == ChatViewMode::Trajectory || self.todo_pop_open;
                (
                    st.clone_chrome(include_turns),
                    s.goal_snapshot.clone(),
                    !st.turns().is_empty(),
                    select_has_blocking_form_takeover(st),
                    select_is_turn_running(st),
                )
            })
            .unwrap_or_default();
        let goal_snapshot = cx
            .try_global::<HostRuntime>()
            .and_then(|rt| services::agent::goal_snapshot(&rt.agent))
            .or(stored_goal_snapshot);

        let split_on = cx
            .try_global::<PreferencesStore>()
            .is_some_and(|p| p.snapshot().ui_prefs.chat_diff_split);
        let is_hero = !self.loading && self.error.is_none() && !has_turns;
        let running_subs = state
            .subagents()
            .last_status
            .as_ref()
            .map(|list| list.len())
            .unwrap_or(0);
        let ctx_warn_pct = state
            .tokens()
            .zip(state.context_window_size())
            .and_then(|(tk, win)| {
                (win > 0).then(|| {
                    let used = tk.current_context_input();
                    ((used as f64 / win as f64) * 100.0).min(100.0) as u32
                })
            })
            .filter(|pct| *pct >= 80);

        let title = state
            .loaded_session_id()
            .map(|id| {
                tr_vars(
                    "chat.sessionTitle",
                    &[("id", id[..id.len().min(8)].to_string())],
                    cx,
                )
            })
            .unwrap_or_else(|| tr("nav.newChat", cx));

        div()
            .id("chat-view-root")
            .debug_selector(|| "chat-view-root".into())
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                if this.todo_pop_open && ev.keystroke.key.as_str() == "escape" {
                    apply_capsule_open(this, false, cx);
                }
            }))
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
                            .when(running, |row| {
                                row.child(status_dot("chat-head-running-dot", 6.0, t.accent, true))
                            })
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
                            .children(render_chat_todo_capsule(
                                &state,
                                self.todo_pop_open,
                                &t,
                                cx,
                                cx.entity().downgrade(),
                            ))
                            .children(render_chat_goal_capsule(
                                &state,
                                goal_snapshot.as_ref(),
                                self.todo_pop_open,
                                &t,
                                cx,
                                cx.entity().downgrade(),
                            ))
                            .children(render_chat_plan_capsule(&state, &t, cx))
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
                                icon_btn_tip(
                                    "head-split",
                                    IconName::LayoutDashboard,
                                    split_on,
                                    tr("chat.toggleSplit", cx),
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        if let Some(p) = cx.try_global::<PreferencesStore>() {
                                            p.update(|d| {
                                                d.ui_prefs.chat_diff_split =
                                                    !d.ui_prefs.chat_diff_split
                                            });
                                        }
                                        this.refresh_split_diff(cx);
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(render_capsule_toggle_btn(
                                self.todo_pop_open,
                                &t,
                                cx,
                                cx.entity().downgrade(),
                            )),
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
                    .child(
                        div()
                            .flex_1()
                            .min_h(px(0.0))
                            .w_full()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(self.sub_messages.clone()),
                    )
                    .into_any_element()
            } else if nav.view_mode == ChatViewMode::Trajectory {
                render_trajectory_view(state.turns(), &t, cx)
            } else {
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .flex()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex_1()
                            .min_h(px(0.0))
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
                                col.child(render_context_warn_banner(pct, &t, cx))
                            })
                            .child(if is_hero {
                                div()
                                    .flex_1()
                                    .min_h(px(0.0))
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_center()
                                    .overflow_hidden()
                                    .child(self.hero.clone())
                                    .into_any_element()
                            } else {
                                div()
                                    .flex_1()
                                    .min_h(px(0.0))
                                    .w_full()
                                    .overflow_hidden()
                                    .flex()
                                    .flex_col()
                                    .child(self.messages.clone())
                                    .into_any_element()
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
                            .when(!state.background_tasks().is_empty(), |col| {
                                col.child(
                                    crate::ui::conversation::background_strip::render_background_strip(
                                        state.background_tasks(),
                                        self.bg_strip_collapsed,
                                        cx.entity(),
                                        &t,
                                        cx,
                                    ),
                                )
                            })
                            .child(if has_takeover {
                                div()
                                    .flex_shrink_0()
                                    .w_full()
                                    .flex()
                                    .justify_center()
                                    .px(px(16.0))
                                    .pb(px(12.0))
                                    .child(self.takeovers.clone())
                                    .into_any_element()
                            } else {
                                div()
                                    .flex_shrink_0()
                                    .w_full()
                                    .child(self.composer.clone())
                                    .into_any_element()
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
            .children(render_chat_capsule_overlay(
                self,
                &state,
                goal_snapshot.as_ref(),
                &t,
                cx,
            ))
            .child(self.lightbox.clone())
    }
}
