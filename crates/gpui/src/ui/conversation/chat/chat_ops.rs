//! `ChatView` 会话绑定、重放加载、Fork/Rewind/Edit/Regenerate/Continue 动作与轨迹视图渲染。

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    App, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled, Window, div, px,
};
use zhuye_desktop_host::services;
use zhuye_protocol::{ThreadId, TurnId};

use crate::app::HostRuntime;
use crate::i18n::I18nState;
use crate::stores::replay::turns_from_rollout;
use crate::stores::types::TurnItem;
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::theme::tokens::{RADIUS_MD, RADIUS_XS, ZhuyeTheme};
use crate::ui::conversation::activity::{edit_rewind_target_for, rollout_or_turn_id};
use crate::ui::conversation::chat_remote::compute_chat_chrome_key;
use crate::ui::conversation::chat_view::ChatView;
use crate::ui::conversation::message_list::TurnActionHandlers;
use crate::ui::harness::todo_capsule::collect_workspace_git_meta_async;
use crate::ui::nav::NavController;
use crate::ui::primitives::{badge_pill, tr, tr_vars};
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
    pub(crate) fn install_observers(&mut self, cx: &mut Context<Self>) {
        let nav = NavController::entity(cx);
        cx.observe(&nav, |this, _, cx| {
            this.sync_session_binding(cx);
            cx.notify();
        })
        .detach();
        cx.observe_global::<I18nState>(|_, cx| cx.notify()).detach();
        cx.observe_global::<PreferencesStore>(|_, cx| cx.notify())
            .detach();
        if let Some(store) = cx.try_global::<AgentStoreHandle>().map(|h| h.0.clone()) {
            let nav_for_init = nav.clone();
            let nav_for_obs = nav.clone();
            self.last_chrome_key =
                compute_chat_chrome_key(self, nav_for_init.read(cx), store.read(cx));
            cx.observe(&store, move |this, store, cx| {
                let st = store.read(cx);
                let next = compute_chat_chrome_key(this, nav_for_obs.read(cx), st);
                let remote_changed = next.9 != this.last_chrome_key.9;
                let cur_sub_seq = st.state().subagents().progress_seq;
                let sub_progressed =
                    this.bound_sub_id.is_some() && cur_sub_seq != this.last_sub_progress_seq;
                if sub_progressed {
                    this.last_sub_progress_seq = cur_sub_seq;
                    if let Some(cid) = this.bound_sub_id.clone() {
                        if this.sub_loading {
                            this.sub_replay_dirty = true;
                        } else {
                            this.load_subagent_replay(cid, cx);
                        }
                    }
                }
                if next != this.last_chrome_key {
                    this.last_chrome_key = next;
                    if remote_changed {
                        this.refresh_remote_status(cx);
                    }
                    cx.notify();
                }
            })
            .detach();
        }
    }

    pub(crate) fn sync_session_binding(&mut self, cx: &mut Context<Self>) {
        let nav = NavController::entity(cx).read(cx).clone();
        if nav.active_session_id != self.bound_session_id {
            let next_id = nav.active_session_id.clone();
            let already_loaded = next_id.as_ref().is_some_and(|nid| {
                cx.try_global::<AgentStoreHandle>()
                    .is_some_and(|h| h.0.read(cx).state().loaded_session_id() == Some(nid.as_str()))
            });
            self.bound_session_id = next_id.clone();
            if already_loaded {
                self.loading = false;
                self.error = None;
                self.refresh_remote_status(cx);
                return;
            }
            if let Some(sid) = next_id {
                if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                    h.0.update(cx, |store, cx| store.begin_session_switch(&sid, cx));
                }
                self.load_and_bind(sid, cx);
            } else {
                if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                    h.0.update(cx, |store, cx| store.clear_to_home(cx));
                }
                self.loading = false;
                self.error = None;
            }
            self.refresh_remote_status(cx);
        } else {
            self.refresh_remote_status(cx);
        }

        let sub_target = nav.active_sub_session.as_ref().map(|(_, c)| c.clone());
        if sub_target != self.bound_sub_id {
            self.bound_sub_id = sub_target.clone();
            self.sub_replay_dirty = false;
            self.last_sub_progress_seq = cx
                .try_global::<AgentStoreHandle>()
                .map(|h| h.0.read(cx).state().subagents().progress_seq)
                .unwrap_or(0);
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
                .spawn_transition(async move {
                    let (out, records) =
                        services::sessions::bind_session_with_records(&host_clone.agent, tid)
                            .await?;
                    let git_meta = if host_clone.agent.active_workspace().is_some()
                        || host_clone.agent.is_foreground_remote()
                    {
                        collect_workspace_git_meta_async(&host_clone.agent).await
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
                match bind_res
                    .map_err(|e| e.to_string())
                    .and_then(|r| r.map_err(|e| e.msg))
                {
                    Ok((out, records, (branch, summary))) => {
                        this.git_branch = branch;
                        this.git_summary = summary;
                        NavController::notify_workspace_changed(cx);
                        if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                            h.0.update(cx, |store, cx| {
                                store.complete_session_bind(
                                    session_id.clone(),
                                    out,
                                    &records,
                                    &host.agent,
                                    cx,
                                );
                            });
                        }
                    }
                    Err(msg) => {
                        if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                            h.0.update(cx, |s, cx| s.fail_session_switch(&session_id, cx));
                        }
                        this.error = Some(msg);
                    }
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
        self.sub_replay_seq = self.sub_replay_seq.wrapping_add(1);
        let req_seq = self.sub_replay_seq;
        self.sub_loading = true;
        self.sub_error = None;
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn(async move { services::sessions::replay_session_records(tid).await })
                .await;
            let _ = weak.update(cx, |this, cx| {
                // 修复原因/依据：快速切换或关闭子代理视图后丢弃陈旧异步回放结果，避免覆盖当前视图。
                if this.sub_replay_seq != req_seq
                    || this.bound_sub_id.as_deref() != Some(child_id.as_str())
                {
                    return;
                }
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
                if this.sub_replay_dirty {
                    this.sub_replay_dirty = false;
                    this.load_subagent_replay(child_id, cx);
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
            .map(|h| h.0.read(cx).state().turns().to_vec())
            .unwrap_or_default();
        let turn_id = up_to_turn_id
            .map(|id| rollout_or_turn_id(&turns, &id))
            .and_then(|s| TurnId::parse_str(&s).ok());
        cx.spawn(async move |_, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::sessions::fork_session(&agent, tid, Some("manual".into()), turn_id)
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
            .map(|h| rollout_or_turn_id(h.0.read(cx).state().turns(), &turn_id))
            .unwrap_or(turn_id);
        let sid = self.bound_session_id.clone();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::agent::rewind(&agent, Some(target_turn_id)).await
                })
                .await;
            if let Ok(Ok(_)) = res {
                let _ = weak.update(cx, |this, cx| {
                    if let Some(s) = sid
                        && this.bound_session_id.as_deref() == Some(s.as_str())
                    {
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
            .map(|h| h.0.read(cx).state().turns().to_vec())
            .unwrap_or_default();
        if let Some((rewind_id, text)) = edit_rewind_target_for(&turns, &turn_id) {
            self.composer.update(cx, |comp, cx| {
                comp.prefill(text, Some(rewind_id), window, cx);
            });
        }
    }

    pub(crate) fn regenerate_turn(&mut self, turn_id: String, cx: &mut Context<Self>) {
        let (turns, was_running) = cx
            .try_global::<AgentStoreHandle>()
            .map(|h| {
                let st = h.0.read(cx).state();
                (
                    st.turns().to_vec(),
                    crate::stores::queue::select_is_turn_running(st),
                )
            })
            .unwrap_or_default();
        let Some((rewind_id, text)) = edit_rewind_target_for(&turns, &turn_id) else {
            return;
        };
        let workspace = cx
            .try_global::<HostRuntime>()
            .and_then(|host| crate::ui::workspace_tokens::submit_workspace_override(&host.agent));
        let items = vec![zhuye_protocol::UserInputItem::Text { text: text.clone() }];
        crate::stores::session_effects::rewind_and_resubmit(
            crate::stores::session_effects::RewindResubmitRequest {
                rewind_id,
                was_running,
                preview: text,
                items,
                workspace,
                source_command: None,
                plan_task: false,
                goal_arg: None,
            },
            cx,
        );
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
                .spawn_agent(|agent| async move {
                    services::git::git_diff_async(&agent, Some(false))
                        .await
                        .unwrap_or_default()
                })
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
