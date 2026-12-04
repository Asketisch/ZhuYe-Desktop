//! `ChatView` 会话绑定、重放加载、Fork/Rewind/Edit/Regenerate/Continue 动作与轨迹视图渲染。

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled, Window, div, px,
};
use zhuye_desktop_host::services;
use zhuye_protocol::{ThreadId, TurnId};

use crate::app::HostRuntime;
use crate::i18n::I18nState;
use crate::stores::replay::turns_from_rollout;
use crate::stores::types::TurnItem;
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::conversation::activity::{edit_rewind_target_for, rollout_or_turn_id};
use crate::ui::conversation::chat_view::ChatView;
use crate::ui::conversation::message_list::TurnActionHandlers;
use crate::ui::harness::todo_capsule::collect_workspace_git_meta;
use crate::ui::nav::NavController;
use crate::ui::primitives::{badge_pill, pill_btn, tr, tr_vars};
use crate::widgets::code_diff::DiffViewerView;

impl ChatView {
    /// 构造消息流 Turn 操作回调（连接 `ChatView` 的 Fork/Rewind/Edit/Regenerate/Continue）。
    pub(crate) fn build_turn_handlers(cx: &Context<Self>) -> TurnActionHandlers {
        let chat_weak = cx.entity().downgrade();
        let make = |f: fn(&mut Self, String, &mut gpui_kit::Window, &mut Context<Self>)| {
            Some(std::rc::Rc::new({
                let w = chat_weak.clone();
                move |turn_id, window: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
                    let _ = w.update(cx, |this, cx| f(this, turn_id, window, cx));
                }
            })
                as crate::ui::conversation::message_list::TurnTargetCallback)
        };
        TurnActionHandlers {
            on_fork: make(|this, id, _, cx| this.fork_active(Some(id), cx)),
            on_rewind: make(|this, id, _, cx| this.rewind_to(id, cx)),
            on_edit: make(|this, id, window, cx| this.edit_turn(id, window, cx)),
            on_regenerate: make(|this, id, _, cx| this.regenerate_turn(id, cx)),
            on_continue: Some(std::rc::Rc::new(move |_, cx| {
                let _ = chat_weak.update(cx, |this, cx| this.continue_turn(cx));
            })),
        }
    }

    /// 订阅导航/状态库/语言切换通知，确保 `gpui-fast` 保留渲染树在切换与流式期间及时重绘。
    pub(crate) fn install_observers(&self, cx: &mut Context<Self>) {
        let nav = NavController::entity(cx);
        cx.observe(&nav, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<I18nState>(|_, cx| cx.notify()).detach();
        cx.observe_global::<PreferencesStore>(|_, cx| cx.notify())
            .detach();
        if let Some(store) = cx.try_global::<AgentStoreHandle>().map(|h| h.0.clone()) {
            cx.observe(&store, |_, _, cx| cx.notify()).detach();
        }
    }

    pub(crate) fn sync_session_binding(&mut self, cx: &mut Context<Self>) {
        let nav = NavController::entity(cx).read(cx).clone();
        if nav.active_session_id != self.bound_session_id {
            let next_id = nav.active_session_id.clone();
            let already_loaded = next_id.as_ref().is_some_and(|nid| {
                cx.try_global::<AgentStoreHandle>().is_some_and(|h| {
                    h.0.read(cx).state.loaded_session_id.as_deref() == Some(nid.as_str())
                })
            });
            self.bound_session_id = next_id.clone();
            if already_loaded {
                self.loading = false;
                self.error = None;
                return;
            }
            if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                h.0.update(cx, |store, cx| {
                    if let Some(prev) = store.state.loaded_session_id.clone() {
                        let has_pending = !store.state.pending_approvals.is_empty()
                            || !store.state.pending_questions.is_empty()
                            || !store.state.pending_ask_user.is_empty()
                            || !store.state.pending_elicitations.is_empty()
                            || store.state.pending_plan.is_some();
                        if !store.state.turns.is_empty() || has_pending {
                            store.background.demote(&prev, &store.state);
                        } else {
                            store.background.clear(&prev);
                        }
                    }
                    store.clear_to_home(cx);
                });
            }
            if let Some(sid) = next_id {
                self.load_and_bind(sid, cx);
            } else {
                self.loading = false;
                self.error = None;
                self.hero.update(cx, |h, cx| h.refresh_recent(cx));
            }
        }

        let sub_target = nav.active_sub_session.as_ref().map(|(_, c)| c.clone());
        if sub_target != self.bound_sub_id {
            self.bound_sub_id = sub_target.clone();
            if let Some(cid) = sub_target {
                self.load_subagent_replay(cid, cx);
            } else {
                self.sub_loading = false;
                self.sub_error = None;
                self.sub_messages
                    .update(cx, |m, cx| m.set_override_turns(None, cx));
            }
        }
    }

    pub(crate) fn load_and_bind(&mut self, session_id: String, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let Ok(tid) = ThreadId::parse_str(&session_id) else {
            self.error = Some(tr_vars("chat.loadErrorWithMsg", &[("msg", session_id)], cx));
            return;
        };
        self.bind_seq = self.bind_seq.saturating_add(1);
        let my_seq = self.bind_seq;
        self.loading = true;
        self.error = None;

        cx.spawn(async move |weak, cx| {
            let host_clone = host.clone();
            let bind_res = host
                .tokio
                .spawn(async move {
                    let out = services::sessions::bind_session(&host_clone.agent, tid).await?;
                    let records = services::sessions::replay_session_records(tid).await?;
                    let git_meta = if host_clone.agent.active_workspace().is_some() {
                        collect_workspace_git_meta()
                    } else {
                        (None, None)
                    };
                    Ok::<_, zhuye_desktop_host::error::HostError>((out, records, git_meta))
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.bind_seq != my_seq {
                    return;
                }
                this.loading = false;
                match bind_res {
                    Ok(Ok((out, records, (branch, summary)))) => {
                        let has_records = !records.is_empty();
                        this.git_branch = branch;
                        this.git_summary = summary;
                        NavController::notify_workspace_changed(cx);
                        if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                            h.0.update(cx, |store, cx| {
                                store.state.permission_mode = out.permission_mode.clone();
                                store.hydrate_session_typed(
                                    session_id.clone(),
                                    &records,
                                    &host.agent,
                                    cx,
                                );
                                if !out.pending_gates.is_empty() {
                                    store.hydrate_pending_gates(&out.pending_gates, cx);
                                }
                                store.sync_new_session_policies(
                                    &session_id,
                                    has_records,
                                    &host.agent,
                                    cx,
                                );
                            });
                        }
                    }
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn load_subagent_replay(&mut self, child_id: String, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let Ok(tid) = ThreadId::parse_str(&child_id) else {
            self.sub_error = Some(format!("Invalid subagent session: {child_id}"));
            return;
        };
        self.sub_loading = true;
        self.sub_error = None;
        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(async move { services::sessions::replay_session_records(tid).await })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.sub_loading = false;
                match res {
                    Ok(Ok(records)) => {
                        let (turns, _) = turns_from_rollout(&records);
                        this.sub_messages
                            .update(cx, |m, cx| m.set_override_turns(Some(turns), cx));
                    }
                    Ok(Err(e)) => this.sub_error = Some(e.msg),
                    Err(e) => this.sub_error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn fork_active(&mut self, up_to_turn_id: Option<String>, cx: &mut Context<Self>) {
        let Some(sid) = self.bound_session_id.clone() else {
            return;
        };
        let Ok(tid) = ThreadId::parse_str(&sid) else {
            return;
        };
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let turns = cx
            .try_global::<AgentStoreHandle>()
            .map(|h| h.0.read(cx).state.turns.clone())
            .unwrap_or_default();
        let turn_id = up_to_turn_id
            .map(|id| rollout_or_turn_id(&turns, &id))
            .and_then(|s| TurnId::parse_str(&s).ok());
        cx.spawn(async move |_, cx| {
            let res = host
                .tokio
                .spawn(async move {
                    services::sessions::fork_session(
                        &host.agent,
                        tid,
                        Some("manual".into()),
                        turn_id,
                    )
                    .await
                })
                .await;
            if let Ok(Ok(child)) = res {
                cx.update(|cx| {
                    NavController::open_session(child, cx);
                    NavController::trigger_session_refresh(cx);
                });
            }
        })
        .detach();
    }

    pub(crate) fn rewind_to(&mut self, turn_id: String, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let target_turn_id = cx
            .try_global::<AgentStoreHandle>()
            .map(|h| rollout_or_turn_id(&h.0.read(cx).state.turns, &turn_id))
            .unwrap_or(turn_id);
        let sid = self.bound_session_id.clone();
        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(
                    async move { services::agent::rewind(&host.agent, Some(target_turn_id)).await },
                )
                .await;
            if let Ok(Ok(_)) = res {
                let _ = weak.update(cx, |this, cx| {
                    if let Some(s) = sid {
                        this.load_and_bind(s, cx);
                    }
                });
            }
        })
        .detach();
    }

    pub(crate) fn edit_turn(
        &mut self,
        turn_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let turns = cx
            .try_global::<AgentStoreHandle>()
            .map(|h| h.0.read(cx).state.turns.clone())
            .unwrap_or_default();
        if let Some((rewind_id, text)) = edit_rewind_target_for(&turns, &turn_id) {
            self.composer.update(cx, |comp, cx| {
                comp.prefill(text, Some(rewind_id), window, cx);
            });
        }
    }

    pub(crate) fn regenerate_turn(&mut self, turn_id: String, cx: &mut Context<Self>) {
        let turns = cx
            .try_global::<AgentStoreHandle>()
            .map(|h| h.0.read(cx).state.turns.clone())
            .unwrap_or_default();
        let Some((rewind_id, text)) = edit_rewind_target_for(&turns, &turn_id) else {
            return;
        };
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let Some(store_h) = cx.try_global::<AgentStoreHandle>().cloned() else {
            return;
        };
        let agent = host.agent.clone();
        let rt = host.tokio.clone();
        cx.spawn(async move |_, cx| {
            let rewind_bg = rewind_id.clone();
            let res = rt
                .spawn(async move { services::agent::rewind(&agent, Some(rewind_bg)).await })
                .await;
            if let Ok(Ok(_)) = res {
                let items = vec![zhuye_protocol::UserInputItem::Text { text: text.clone() }];
                store_h.0.update(cx, |store, cx| {
                    store.apply_optimistic_rewind(&rewind_id);
                    store.submit_user_input(text, items, None, None, host.agent.clone(), cx);
                });
            }
        })
        .detach();
    }

    pub(crate) fn continue_turn(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let Some(store_h) = cx.try_global::<AgentStoreHandle>().cloned() else {
            return;
        };
        let text = tr("chat.continuePrompt", cx);
        let items = vec![zhuye_protocol::UserInputItem::Text { text: text.clone() }];
        store_h.0.update(cx, |store, cx| {
            store.submit_user_input(text, items, None, None, host.agent.clone(), cx);
        });
    }

    pub(crate) fn refresh_split_diff(&mut self, cx: &mut Context<Self>) {
        let enabled = cx
            .try_global::<PreferencesStore>()
            .is_some_and(|p| p.snapshot().ui_prefs.chat_diff_split);
        if !enabled {
            self.split_diff = None;
            return;
        }
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let patch = host
                .tokio
                .spawn(async move { services::git::git_diff(Some(false)).unwrap_or_default() })
                .await
                .unwrap_or_default();
            let _ = weak.update(cx, |this, cx| {
                let empty = tr("git.clean", cx);
                match &this.split_diff {
                    Some(d) => d.update(cx, |v, cx| v.set_patch(&patch, None, cx)),
                    None => {
                        let d = cx.new(|cx| DiffViewerView::new(&patch, None, false, empty, cx));
                        this.split_diff = Some(d);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

pub(crate) fn render_trajectory_view(
    turns: &[crate::stores::Turn],
    t: &ZhuyeTheme,
    cx: &App,
) -> gpui_kit::AnyElement {
    div()
        .id("traj-scroll")
        .flex_1()
        .overflow_y_scrollbar()
        .p(px(20.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .children(turns.iter().enumerate().map(|(idx, turn)| {
            let step_count = turn
                .items
                .iter()
                .filter(|it| matches!(it, TurnItem::ToolCall { .. }))
                .count();
            div()
                .p(px(10.0))
                .rounded(px(RADIUS_MD))
                .bg(t.surface)
                .border_1()
                .border_color(t.line)
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(t.fs_sm))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(t.fg)
                                .child(format!(
                                    "{} #{} ({})",
                                    tr("traj.foldTurns", cx),
                                    idx + 1,
                                    turn.id
                                )),
                        )
                        .child(badge_pill(
                            format!("{} {step_count}", tr("usage.toolCalls", cx)),
                            t.fill,
                            t.fg_3,
                            t,
                        )),
                )
                .children(turn.items.iter().map(|it| {
                    match it {
                        TurnItem::ToolCall {
                            tool_name,
                            args_summary,
                            ..
                        } => div()
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(RADIUS_XS))
                            .bg(t.bg_2)
                            .text_size(px(t.fs_xs))
                            .text_color(t.accent)
                            .child(format!("⚙ {tool_name}({args_summary})"))
                            .into_any_element(),
                        TurnItem::AssistantText { text, .. } => div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_2)
                            .child(text.chars().take(160).collect::<String>())
                            .into_any_element(),
                        _ => div().into_any_element(),
                    }
                }))
        }))
        .into_any_element()
}

/// 渲染主聊天区顶部上下文接近上限警告条与快速压缩按钮。
pub(crate) fn render_context_warn_banner(pct: u32, t: &ZhuyeTheme, cx: &App) -> AnyElement {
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
            div()
                .text_size(px(t.fs_xs))
                .text_color(t.warn)
                .child(tr_vars("chat.contextWarn", &[("pct", pct.to_string())], cx)),
        )
        .child(
            pill_btn("ctx-compact", tr("chat.compactBtn", cx), false, t).on_click(|_, _, cx| {
                if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
                    cx.spawn(async move |_| {
                        let _ = host
                            .tokio
                            .spawn(async move { services::agent::compact(&host.agent, None).await })
                            .await;
                    })
                    .detach();
                }
            }),
        )
        .into_any_element()
}
