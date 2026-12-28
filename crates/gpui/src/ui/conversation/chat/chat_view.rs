//! 主聊天区域控制器与视图（WorkHead、ViewRing、ContextBanner、Hero <-> Chat 过渡及分屏 Diff）。

use zhuye_desktop_host::services::connect::RemoteSessionInfo;

use crate::app::HostRuntime;
use crate::stores::queue::{select_has_blocking_form_takeover, select_is_turn_running};
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::theme::tokens::RADIUS_MD;
use crate::ui::connect::known_hosts_dialog::KnownHostsPrompt;
use crate::ui::conversation::chat_goal::render_goal_resume_banner;
use crate::ui::conversation::chat_header::{
    ChatHeaderOpts, render_chat_header, render_context_warn_banner, render_split_diff_panel,
    render_subagent_view,
};
use crate::ui::conversation::chat_ops::render_trajectory_view;
use crate::ui::conversation::home::HomeHeroView;
use crate::ui::conversation::message_list::{MessageListView, TurnActionHandlers};
use crate::ui::conversation::takeovers::TakeoversView;
use crate::ui::harness::todo_capsule::{
    CapsulePanelState, apply_capsule_open, render_chat_capsule_overlay, spawn_git_meta_refresh,
};
use crate::ui::input::ComposerView;
use crate::ui::nav::{ChatViewMode, NavController};
use crate::ui::primitives::{badge_pill, pill_btn, theme, tr, tr_vars};
use crate::widgets::code_diff::DiffViewerView;
use crate::widgets::markdown::ImageLightbox;
use gpui_kit::{
    AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;

pub(crate) type ChatChromeKey = (
    Option<String>,
    bool,
    usize,
    bool,
    bool,
    bool,
    usize,
    Option<usize>,
    Option<u32>,
    u64,
    Option<String>,
    Option<String>,
);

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
    pub(crate) sub_replay_seq: u64,
    pub(crate) last_sub_progress_seq: u64,
    pub(crate) sub_replay_dirty: bool,
    pub(crate) todo_pop_open: bool,
    pub(crate) capsule_sections: CapsulePanelState,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) remote_session: Option<RemoteSessionInfo>,
    pub(crate) remote_kh_prompt: Option<KnownHostsPrompt>,
    pub(crate) remote_reconnecting: bool,
    pub(crate) last_chrome_key: ChatChromeKey,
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
            sub_replay_seq: 0,
            last_sub_progress_seq: 0,
            sub_replay_dirty: false,
            todo_pop_open: capsule_open,
            capsule_sections: CapsulePanelState::default(),
            focus_handle: cx.focus_handle(),
            remote_session: None,
            remote_kh_prompt: None,
            remote_reconnecting: false,
            last_chrome_key: (
                None, true, 0, false, false, false, 0, None, None, 0, None, None,
            ),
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
                    s.goal_snapshot().cloned(),
                    !st.turns().is_empty(),
                    select_has_blocking_form_takeover(st),
                    select_is_turn_running(st),
                )
            })
            .unwrap_or_default();
        let goal_snapshot = cx
            .try_global::<HostRuntime>()
            .filter(|rt| {
                state.loaded_session_id().is_some_and(|loaded| {
                    rt.agent
                        .bound_session_id()
                        .is_none_or(|bid| bid.to_string() == loaded)
                })
            })
            .and_then(|rt| services::agent::goal_snapshot(&rt.agent))
            .or(stored_goal_snapshot);
        let recoverable_goal = (!state.goal_active() && goal_snapshot.is_none())
            .then(|| state.recoverable_goal().cloned())
            .flatten();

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
            .child(render_chat_header(
                self,
                ChatHeaderOpts {
                    state: &state,
                    goal_snapshot: goal_snapshot.as_ref(),
                    view_mode: nav.view_mode,
                    running,
                    split_on,
                    theme: &t,
                },
                cx,
            ))
            .child(if let Some((_, child_id)) = nav.active_sub_session {
                render_subagent_view(child_id, self.sub_messages.clone(), &t, cx)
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
                            .when_some(state.plan_failover(), |col, banner| {
                                col.child(
                                    crate::ui::conversation::chat_goal::render_plan_failover_banner(
                                        banner, &t, cx,
                                    ),
                                )
                            })
                            .when_some(self.render_remote_disconnect_banner(&t, cx), |col, b| {
                                col.child(b)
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
                                                            self.todo_pop_open
                                                                && self
                                                                    .capsule_sections
                                                                    .subagents_open,
                                                            &t,
                                                        )
                                                        .on_click(cx.listener(
                                                            |this, _, window, cx| {
                                                                let next = !(this.todo_pop_open
                                                                    && this
                                                                        .capsule_sections
                                                                        .subagents_open);
                                                                this.capsule_sections
                                                                    .subagents_open = true;
                                                                apply_capsule_open(this, next, cx);
                                                                if next {
                                                                    this.focus_handle
                                                                        .focus(window, cx);
                                                                }
                                                            },
                                                        )),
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
                            .when(!running && !has_takeover, |col| {
                                col.children(
                                    recoverable_goal
                                        .as_ref()
                                        .map(|rec| render_goal_resume_banner(rec, &t, cx)),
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
                        row.child(render_split_diff_panel(
                            self.split_diff.clone().expect("checked"),
                            &t,
                            cx,
                        ))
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
            .when_some(self.render_remote_kh_overlay(&t, cx), |root, modal| {
                root.child(modal)
            })
            .child(self.lightbox.clone())
    }
}
