//! Composer 提交流程、草稿同步、附件暂存与工作区文件触发器辅助方法。

use std::path::PathBuf;

use gpui_kit::component::input::{Position, TextareaState};
use gpui_kit::{App, Context, Window};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::agent::base64_encode;
use zhuye_protocol::{SteeringPriorityMirror, UserInputItem};

use crate::app::HostRuntime;
use crate::os::dialogs::pick_files;
use crate::stores::queue::select_is_turn_running;
use crate::stores::reducer::push_toast;
use crate::stores::types::ToastKind;
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::ui::input::composer::{ComposerView, SendMode, StagedAttachment};
use crate::ui::input::popovers::{BangRunEntry, launch_bang_shell};
use crate::ui::input::slash::{SlashOutcome, execute_slash_command, is_task_forwarding_slash};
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
        self.persist_draft(&text, cx);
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
        cx.spawn(async move |weak, cx| {
            let listing = host
                .tokio
                .spawn(async move { services::files::list_dir(&host.agent, None, Some(3)).ok() })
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

    pub(crate) fn persist_draft(&self, text: &str, cx: &App) {
        let key = cx
            .try_global::<AgentStoreHandle>()
            .and_then(|h| h.0.read(cx).state.loaded_session_id.clone())
            .unwrap_or_else(|| "__new__".to_string());
        if let Some(prefs) = cx.try_global::<PreferencesStore>() {
            prefs.write_draft(&key, text);
        }
    }

    pub(crate) fn sync_draft_on_session_change(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = cx
            .try_global::<AgentStoreHandle>()
            .and_then(|h| h.0.read(cx).state.loaded_session_id.clone())
            .unwrap_or_else(|| "__new__".to_string());
        if key == self.loaded_draft_key {
            return;
        }
        self.loaded_draft_key = key.clone();
        if let Some(prefs) = cx.try_global::<PreferencesStore>() {
            let saved = prefs.read_draft(&key);
            let current = self.textarea.read(cx).value().to_string();
            if current.is_empty() && !saved.is_empty() {
                self.textarea.update(cx, |st, cx| {
                    set_textarea_value_at_end(st, saved, window, cx)
                });
            }
        }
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
                    "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp"
                );
            if is_img && let Ok(bytes) = std::fs::read(&path) {
                let mime = match ext.as_str() {
                    "jpg" | "jpeg" => "image/jpeg",
                    "gif" => "image/gif",
                    "webp" => "image/webp",
                    _ => "image/png",
                };
                let data_url = format!("data:{mime};base64,{}", base64_encode(&bytes));
                self.attachments.push(StagedAttachment::Image {
                    name,
                    mime: mime.to_string(),
                    bytes,
                    data_url,
                });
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

    /// 执行消息 / `!` 本地命令 / `/` 斜杠命令提交流程（勾选 Worktree 时先建树切目录再启动任务）。
    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.worktree_creating {
            return;
        }
        let raw = self.textarea.read(cx).value().to_string();
        let mut trimmed = raw.trim().to_string();
        if trimmed.is_empty() && self.attachments.is_empty() {
            return;
        }

        if let Some(cmd) = trimmed
            .strip_prefix('!')
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let run_id = format!("bang-{}", crate::stores::types::now_ms());
            self.bang_runs.push(BangRunEntry {
                id: run_id.clone(),
                command: cmd.to_string(),
                output: String::new(),
                exit_code: None,
                running: true,
            });
            let sink = std::sync::Arc::clone(&self.bang_updates);
            let cmd_s = cmd.to_string();
            launch_bang_shell(
                cmd_s.clone(),
                run_id,
                std::sync::Arc::new(move |id, out, code| {
                    let mut guard = sink.lock();
                    guard.retain(|r| r.id != id);
                    guard.push(BangRunEntry {
                        id,
                        command: cmd_s.clone(),
                        output: out,
                        exit_code: code,
                        running: code.is_none(),
                    });
                }),
                cx,
            );
            self.clear_after_send(window, cx);
            return;
        }

        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let Some(store_h) = cx.try_global::<AgentStoreHandle>().cloned() else {
            return;
        };

        let (loaded_sid, worktree_intent) = {
            let st = &store_h.0.read(cx).state;
            (st.loaded_session_id.clone(), st.worktree_intent.clone())
        };
        let in_worktree = {
            let current_ws = host.agent.workspace().display().to_string();
            let st = self.pickers.read(cx);
            !current_ws.is_empty()
                && st.worktrees.iter().any(|w| {
                    w.isolated && w.path.trim_end_matches('/') == current_ws.trim_end_matches('/')
                })
        };
        let should_create_worktree =
            worktree_intent.is_some() && !in_worktree && loaded_sid.is_none();

        if should_create_worktree
            && trimmed.starts_with('/')
            && self.attachments.is_empty()
            && !is_task_forwarding_slash(&trimmed)
        {
            let msg = tr("composer.worktree.slashUnsupported", cx);
            store_h.0.update(cx, |store, cx| {
                push_toast(&mut store.state, ToastKind::Error, msg);
                cx.notify();
            });
            return;
        }

        let source_cmd = trimmed.starts_with('/').then(|| trimmed.clone());
        let mut plan_task = false;
        let mut start_goal = false;
        if trimmed.starts_with('/') && self.attachments.is_empty() {
            match execute_slash_command(&trimmed, cx) {
                SlashOutcome::Handled => {
                    self.clear_after_send(window, cx);
                    return;
                }
                SlashOutcome::PlanTask(task) => {
                    trimmed = task;
                    plan_task = true;
                }
                SlashOutcome::StartGoal(goal) => {
                    trimmed = goal;
                    start_goal = true;
                }
                SlashOutcome::ForwardToAgent => {}
            }
        }

        let items = collect_user_items(&self.attachments, &trimmed);
        let is_running = select_is_turn_running(&store_h.0.read(cx).state);

        if should_create_worktree {
            self.submit_after_worktree(
                trimmed,
                items,
                source_cmd,
                worktree_intent,
                host,
                store_h,
                cx,
            );
            return;
        }

        self.attachments.clear();

        if let Some(rewind_id) = self.edit_rewind_turn.take() {
            let agent = host.agent.clone();
            let rt = host.tokio.clone();
            store_h.0.update(cx, |store, cx| {
                store.submit_user_input(
                    trimmed.clone(),
                    items.clone(),
                    None,
                    source_cmd.clone(),
                    agent.clone(),
                    cx,
                );
            });
            cx.spawn(async move |_, _| {
                let _ = rt
                    .spawn(async move { services::agent::rewind(&agent, Some(rewind_id)).await })
                    .await;
            })
            .detach();
        } else {
            let revising_plan = crate::ui::harness::plan_dock::revise_pending_plan_if_any(cx);
            if is_running && (self.send_mode == SendMode::Steer || revising_plan) {
                store_h.0.update(cx, |store, _| {
                    store.steer(items, Some(SteeringPriorityMirror::Now), host.agent.clone());
                });
            } else {
                let goal_arg = start_goal.then(|| trimmed.clone());
                store_h.0.update(cx, |store, cx| {
                    store.submit_configured(
                        trimmed.clone(),
                        items,
                        None,
                        source_cmd,
                        plan_task,
                        goal_arg,
                        host.agent.clone(),
                        cx,
                    );
                });
            }
        }

        self.history.push(trimmed);
        self.clear_after_send(window, cx);
    }

    pub(crate) fn clear_after_send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.slash_query = None;
        self.mention_query = None;
        self.plus_open = false;
        self.textarea
            .update(cx, |st, cx| st.set_value("", window, cx));
        self.persist_draft("", cx);
        cx.notify();
    }

    pub(crate) fn pull_bang_updates(&mut self) {
        let mut updates = self.bang_updates.lock();
        if updates.is_empty() {
            return;
        }
        for upd in updates.drain(..) {
            if let Some(slot) = self.bang_runs.iter_mut().find(|r| r.id == upd.id) {
                slot.output = upd.output;
                slot.exit_code = upd.exit_code;
                slot.running = upd.running;
            }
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

/// 计算多行文本末尾对应的 LSP 零基坐标 `(line, utf16_col)`。
pub(crate) fn end_cursor_position(text: &str) -> Position {
    let mut line = 0u32;
    let mut last = text;
    for (idx, seg) in text.split('\n').enumerate() {
        line = idx as u32;
        last = seg;
    }
    let col = last
        .strip_suffix('\r')
        .unwrap_or(last)
        .encode_utf16()
        .count() as u32;
    Position::new(line, col)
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

/// 将 `/plan ` 或 `/goal ` 前置到当前输入最前面（保留已有正文，并替换已有的同类模式前缀）。
pub(crate) fn merge_leading_slash_mode(current: &str, prefix: &str) -> String {
    let mut rest = current.trim_start();
    for tag in ["/plan", "/goal"] {
        if let Some(after) = rest.strip_prefix(tag)
            && (after.is_empty() || after.chars().next().is_some_and(char::is_whitespace))
        {
            rest = after.trim_start();
            break;
        }
    }
    if rest.is_empty() {
        prefix.to_string()
    } else {
        format!("{prefix}{rest}")
    }
}
