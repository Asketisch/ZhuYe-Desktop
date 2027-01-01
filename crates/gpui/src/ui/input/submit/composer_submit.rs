//! Composer 提交流程、草稿同步、附件暂存与工作区文件触发器辅助方法。

use std::path::PathBuf;

use gpui_kit::component::input::TextareaState;
use gpui_kit::{App, Context, Window};
use zhuye_desktop_host::services;
use zhuye_protocol::{SteeringPriorityMirror, UserInputItem};

use crate::app::HostRuntime;
use crate::os::dialogs::pick_files;
use crate::stores::AgentStoreHandle;
use crate::stores::queue::select_is_turn_running;
use crate::stores::types::ToastKind;
use crate::ui::input::composer::{ComposerView, SendMode, StagedAttachment};
use crate::ui::input::popovers::{BangRunEntry, launch_bang_shell};
use crate::ui::input::slash::{
    apply_plan_mode_selection, execute_slash_command, merge_leading_slash_mode,
};
use crate::ui::input::submit_plan::{
    SubmitInputs, SubmitIntent, end_cursor_position, is_workspace_in_worktree, plan_submit,
};
use crate::ui::primitives::tr;

impl ComposerView {
    /// 响应 `+` 菜单动作（文件/图片附件、`@`、`斜杠`、`计划`、`目标` 及起始提示词模板）。
    pub(crate) fn handle_plus_action(
        &mut self,
        act: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.plus_open = false;
        match act {
            "file" => self.open_file_dialog(false, cx),
            "image" => self.open_file_dialog(true, cx),
            "mention" => self.textarea.update(cx, |st, cx| {
                st.insert("@", window, cx);
                st.focus(window, cx);
            }),
            "slash" => self.textarea.update(cx, |st, cx| {
                st.insert("/", window, cx);
                st.focus(window, cx);
            }),
            "plan" => self.prepend_slash_mode("/plan ", window, cx),
            "goal" => self.prepend_slash_mode("/goal ", window, cx),
            "starter-explain" => {
                self.prefill(tr("home.starter.explain.prompt", cx), None, window, cx)
            }
            "starter-tests" => self.prefill(tr("home.starter.tests.prompt", cx), None, window, cx),
            "starter-review" => {
                self.prefill(tr("home.starter.review.prompt", cx), None, window, cx)
            }
            "starter-refactor" => {
                self.prefill(tr("home.starter.refactor.prompt", cx), None, window, cx)
            }
            _ => {}
        }
        cx.notify();
    }

    /// 预填输入正文并将光标定位到结尾（`+` 模板或 EditTurn 回填复用）。
    pub fn prefill(
        &mut self,
        text: String,
        rewind_turn_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_rewind_turn = rewind_turn_id;
        self.update_triggers(&text, cx);
        if self.edit_rewind_turn.is_none() {
            self.persist_draft(&text, cx);
        }
        self.textarea.update(cx, |st, cx| {
            set_textarea_value_at_end(st, text, window, cx);
        });
        cx.notify();
    }

    /// 将 `/plan ` 或 `/goal ` 前置到输入框最前面，并把光标放到末尾以便直接继续输入。
    pub(crate) fn prepend_slash_mode(
        &mut self,
        prefix: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cur = self.textarea.read(cx).value().to_string();
        let next = merge_leading_slash_mode(&cur, prefix);
        self.update_triggers(&next, cx);
        self.persist_draft(&next, cx);
        self.textarea.update(cx, |st, cx| {
            set_textarea_value_at_end(st, next, window, cx);
        });
        cx.notify();
    }

    pub(crate) fn load_workspace_files(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        if !host.agent.is_foreground_remote() && host.agent.active_workspace().is_none() {
            self.file_root.clear();
            self.file_entries.clear();
            return;
        }
        cx.spawn(async move |weak, cx| {
            let listing = host
                .spawn_agent(|agent| async move {
                    services::files::list_dir_async(&agent, None, Some(3))
                        .await
                        .ok()
                })
                .await
                .ok()
                .flatten();
            if let Some(l) = listing {
                let _ = weak.update(cx, |this, cx| {
                    this.file_root = l.root;
                    this.file_entries = l.entries;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(crate) fn update_triggers(&mut self, text: &str, cx: &mut Context<Self>) {
        let trimmed = text.trim_start();
        if trimmed.starts_with('/') && !trimmed.contains('\n') && !trimmed.contains(' ') {
            if self.slash_query.is_none() {
                self.pickers
                    .update(cx, |p, cx| p.refresh_plugin_commands(cx));
            }
            self.slash_query = Some(trimmed.trim_start_matches('/').to_string());
            self.slash_idx = 0;
        } else {
            self.slash_query = None;
        }
        if let Some(last_at) = text.rfind('@') {
            let tail = &text[last_at + 1..];
            if !tail.contains(char::is_whitespace) {
                if self.file_entries.is_empty() {
                    self.load_workspace_files(cx);
                }
                self.mention_query = Some(tail.to_string());
                return;
            }
        }
        self.mention_query = None;
    }

    pub(crate) fn stage_paths(
        &mut self,
        paths: Vec<PathBuf>,
        image_hint: bool,
        cx: &mut Context<Self>,
    ) {
        for path in paths {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file")
                .to_string();
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let is_img = image_hint
                || matches!(
                    ext.as_str(),
                    "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "ico"
                );
            if is_img
                && let Some(att) =
                    crate::ui::input::paste::stage_image_from_file(&path, &name, &ext)
            {
                self.attachments.push(att);
            } else {
                self.attachments.push(StagedAttachment::File {
                    name,
                    rel_or_abs: path.display().to_string(),
                });
            }
        }
        cx.notify();
    }

    pub(crate) fn open_file_dialog(&mut self, image_only: bool, cx: &mut Context<Self>) {
        self.plus_open = false;
        let prompt = if image_only {
            tr("composer.plus.attachImage", cx)
        } else {
            tr("composer.plus.attachFile", cx)
        };
        let task = pick_files(true, prompt, cx);
        cx.spawn(async move |weak, cx| {
            let picked = task.await;
            if !picked.is_empty() {
                let _ = weak.update(cx, |this, cx| {
                    this.stage_paths(picked, image_only, cx);
                });
            }
        })
        .detach();
    }

    /// 执行消息 / `!` 本地命令 / `/` 斜杠命令提交流程（委托 `plan_submit` 纯决策核心）。
    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let Some(store_h) = cx.try_global::<AgentStoreHandle>().cloned() else {
            return;
        };

        let raw_text = self.textarea.read(cx).value().to_string();
        let (has_loaded_session, worktree_intent, is_running, has_pending_plan) = {
            let st = store_h.0.read(cx).state();
            (
                st.loaded_session_id().is_some(),
                st.worktree_intent().cloned(),
                select_is_turn_running(st),
                st.pending_plan().is_some(),
            )
        };
        let current_ws = host
            .agent
            .active_workspace()
            .map(|p| p.display().to_string());
        let in_worktree =
            is_workspace_in_worktree(current_ws.as_deref(), &self.pickers.read(cx).worktrees);

        let intent = plan_submit(&SubmitInputs {
            raw_text: &raw_text,
            has_attachments: !self.attachments.is_empty(),
            worktree_creating: self.worktree_creating,
            has_worktree_intent: worktree_intent.is_some(),
            in_worktree,
            has_loaded_session,
            edit_rewind_turn: self.edit_rewind_turn.as_deref(),
            is_running,
            send_is_steer: self.send_mode == SendMode::Steer,
            has_pending_plan,
        });

        let submit_draft_key = self.current_draft_key(cx);
        match intent {
            SubmitIntent::Noop => {}
            SubmitIntent::BangShell { command } => {
                self.launch_bang_command(command, window, cx);
            }
            SubmitIntent::RejectWorktreeSlash => {
                let msg = tr("composer.worktree.slashUnsupported", cx);
                store_h.0.update(cx, |store, cx| {
                    store.push_toast(ToastKind::Error, msg, cx);
                });
            }
            SubmitIntent::RunLocalSlash { raw } => {
                self.clear_after_send_for(&submit_draft_key, window, cx);
                let _ = execute_slash_command(&raw, cx);
            }
            SubmitIntent::CreateWorktreeThenSubmit {
                trimmed_text,
                source_command,
                enter_plan_mode,
                goal_arg,
            } => {
                let items = collect_user_items(&self.attachments, &trimmed_text);
                self.submit_after_worktree(
                    trimmed_text,
                    items,
                    source_command,
                    enter_plan_mode,
                    goal_arg,
                    worktree_intent,
                    submit_draft_key,
                    host,
                    store_h,
                    window,
                    cx,
                );
            }
            SubmitIntent::RewindAndSubmit {
                rewind_id,
                was_running,
                trimmed_text,
                source_command,
                enter_plan_mode,
                goal_arg,
            } => {
                let items = self.prepare_direct_submit(&trimmed_text, enter_plan_mode, cx);
                self.edit_rewind_turn = None;
                let submit_ws =
                    crate::ui::workspace_tokens::submit_workspace_override_in(cx, &host.agent);
                self.clear_after_send_for(&submit_draft_key, window, cx);
                self.submit_edited_turn_after_rewind(
                    rewind_id,
                    was_running,
                    trimmed_text,
                    items,
                    submit_ws,
                    source_command,
                    enter_plan_mode,
                    goal_arg,
                    cx,
                );
            }
            SubmitIntent::Steer {
                trimmed_text,
                enter_plan_mode,
            } => {
                let items = self.prepare_direct_submit(&trimmed_text, enter_plan_mode, cx);
                let _ = crate::ui::harness::plan_dock::revise_pending_plan_if_any(cx);
                let restore_text = trimmed_text.clone();
                let composer = cx.entity().downgrade();
                self.clear_after_send_for(&submit_draft_key, window, cx);
                store_h.0.update(cx, |store, cx| {
                    store.steer_with_recovery(
                        items,
                        Some(SteeringPriorityMirror::Now),
                        host.agent.clone(),
                        Some(Box::new(move |store, err, cx| {
                            store.push_toast(
                                ToastKind::Error,
                                format!("注入消息失败: {err}"),
                                cx,
                            );
                            // 转向失败时把原文写回输入区，避免消息静默丢失。
                            let _ = composer.update(cx, |comp, cx| {
                                if comp.textarea.read(cx).value().trim().is_empty() {
                                    comp.pending_restore_draft = Some(restore_text.clone());
                                    cx.notify();
                                }
                            });
                        })),
                        cx,
                    );
                });
            }
            SubmitIntent::SubmitTask {
                trimmed_text,
                source_command,
                enter_plan_mode,
                goal_arg,
            } => {
                let items = self.prepare_direct_submit(&trimmed_text, enter_plan_mode, cx);
                let _ = crate::ui::harness::plan_dock::revise_pending_plan_if_any(cx);
                let submit_ws =
                    crate::ui::workspace_tokens::submit_workspace_override_in(cx, &host.agent);
                self.clear_after_send_for(&submit_draft_key, window, cx);
                store_h.0.update(cx, |store, cx| {
                    store.submit_configured(
                        trimmed_text,
                        items,
                        submit_ws,
                        source_command,
                        enter_plan_mode,
                        goal_arg,
                        host.agent.clone(),
                        cx,
                    );
                });
            }
        }
    }

    fn prepare_direct_submit(
        &mut self,
        trimmed_text: &str,
        enter_plan_mode: bool,
        cx: &mut App,
    ) -> Vec<UserInputItem> {
        if enter_plan_mode {
            apply_plan_mode_selection(cx, false);
        }
        let items = collect_user_items(&self.attachments, trimmed_text);
        self.attachments.clear();
        items
    }

    fn launch_bang_command(
        &mut self,
        command: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let run_id = format!("bang-{}", crate::stores::types::now_ms());
        self.bang_runs.push(BangRunEntry {
            id: run_id.clone(),
            command: command.clone(),
            output: String::new(),
            exit_code: None,
            running: true,
        });
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<BangRunEntry>();
        launch_bang_shell(
            command,
            run_id,
            std::sync::Arc::new(move |id, output, exit_code| {
                let _ = tx.unbounded_send(BangRunEntry {
                    id,
                    command: String::new(),
                    output,
                    exit_code,
                    running: exit_code.is_none(),
                });
            }),
            cx,
        );
        cx.spawn(async move |weak, cx| {
            use futures::StreamExt as _;
            while let Some(upd) = rx.next().await {
                let _ = weak.update(cx, |this, cx| {
                    this.apply_bang_update(upd);
                    cx.notify();
                });
            }
        })
        .detach();
        self.clear_after_send(window, cx);
    }

    pub(in crate::ui::input) fn apply_bang_update(&mut self, upd: BangRunEntry) {
        if let Some(slot) = self.bang_runs.iter_mut().find(|r| r.id == upd.id) {
            slot.output = upd.output;
            slot.exit_code = upd.exit_code;
            slot.running = upd.running;
        }
    }
}

fn collect_user_items(attachments: &[StagedAttachment], trimmed: &str) -> Vec<UserInputItem> {
    let mut items = Vec::new();
    for att in attachments {
        match att {
            StagedAttachment::File { rel_or_abs, .. } => items.push(UserInputItem::File {
                path: rel_or_abs.clone(),
                range: None,
            }),
            StagedAttachment::Image { bytes, mime, .. } => items.push(UserInputItem::Image {
                data: bytes.clone(),
                mime_type: mime.clone(),
            }),
        }
    }
    if !trimmed.is_empty() {
        items.push(UserInputItem::Text {
            text: trimmed.to_string(),
        });
    }
    items
}

/// 写入输入正文并把光标移动到文本结尾（`TextareaState::set_value` 会将多行选区重置为 `0..0`）。
pub(crate) fn set_textarea_value_at_end(
    st: &mut TextareaState,
    text: String,
    window: &mut Window,
    cx: &mut Context<TextareaState>,
) {
    let end = end_cursor_position(&text);
    st.set_value(text, window, cx);
    st.set_cursor_position(end, window, cx);
}

/// Composer 关注的精简状态切片（忽略流式正文 delta，仅关键字段变动才重绘输入卡）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::ui::input) struct ComposerStoreKey {
    pub(in crate::ui::input) session_id: Option<String>,
    pub(in crate::ui::input) is_running: bool,
    pub(in crate::ui::input) awaiting_continuation: bool,
    pub(in crate::ui::input) goal_active: bool,
    pub(in crate::ui::input) goal_status: Option<zhuye_protocol::GoalStatus>,
    pub(in crate::ui::input) recoverable_goal_key: Option<String>,
    pub(in crate::ui::input) has_auto_wake_bg: bool,
    pub(in crate::ui::input) blocking_takeover: bool,
    pub(in crate::ui::input) has_pending_plan: bool,
    pub(in crate::ui::input) permission_mode: String,
    pub(in crate::ui::input) model_id: Option<String>,
    pub(in crate::ui::input) worktree_intent: Option<crate::stores::types::WorktreeIntent>,
    pub(in crate::ui::input) queue_len: usize,
}

pub(in crate::ui::input) fn read_composer_store_key(
    store: &crate::stores::AgentStore,
) -> ComposerStoreKey {
    let st = store.state();
    ComposerStoreKey {
        session_id: st.loaded_session_id().map(str::to_owned),
        is_running: select_is_turn_running(st),
        awaiting_continuation: st.awaiting_continuation(),
        goal_active: st.goal_active(),
        goal_status: store.goal_snapshot().map(|s| s.status),
        recoverable_goal_key: crate::ui::conversation::chat_goal::goal_resume_card_key(
            st.recoverable_goal(),
        ),
        has_auto_wake_bg: crate::stores::queue::select_has_auto_wake_background_task(st),
        blocking_takeover: st.has_blocking_takeover(),
        has_pending_plan: st.pending_plan().is_some(),
        permission_mode: st.permission_mode().to_string(),
        model_id: st.session().map(|s| s.model.clone()),
        worktree_intent: st.worktree_intent().cloned(),
        queue_len: st.queued_messages().len(),
    }
}
