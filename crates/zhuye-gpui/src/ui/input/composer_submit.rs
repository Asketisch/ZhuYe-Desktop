//! Composer 提交流程、草稿同步、附件暂存与工作区文件触发器辅助方法。

use std::path::PathBuf;

use gpui_kit::{App, Context, Window};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::agent::base64_encode;
use zhuye_protocol::{SteeringPriorityMirror, UserInputItem};

use crate::app::HostRuntime;
use crate::os::dialogs::pick_files;
use crate::stores::queue::select_is_turn_running;
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::ui::input::composer::{ComposerView, SendMode, StagedAttachment};
use crate::ui::input::popovers::{BangRunEntry, launch_bang_shell};
use crate::ui::input::slash::{SlashOutcome, execute_slash_command};
use crate::ui::primitives::tr;

impl ComposerView {
    /// 预填输入正文（Hero 模板或 EditTurn 回填复用）。
    pub fn prefill(
        &mut self,
        text: String,
        rewind_turn_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_rewind_turn = rewind_turn_id;
        self.textarea.update(cx, |st, cx| {
            st.set_value(text, window, cx);
            st.focus(window, cx);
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
                self.textarea
                    .update(cx, |st, cx| st.set_value(saved, window, cx));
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

    /// 执行消息 / `!` 本地命令 / `/` 斜杠命令提交流程。
    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.textarea.read(cx).value().to_string();
        let trimmed = raw.trim().to_string();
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

        if trimmed.starts_with('/')
            && self.attachments.is_empty()
            && execute_slash_command(&trimmed, cx) == SlashOutcome::Handled
        {
            self.clear_after_send(window, cx);
            return;
        }

        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let Some(store_h) = cx.try_global::<AgentStoreHandle>().cloned() else {
            return;
        };

        let mut items = Vec::new();
        for att in self.attachments.drain(..) {
            match att {
                StagedAttachment::File { rel_or_abs, .. } => items.push(UserInputItem::File {
                    path: rel_or_abs,
                    range: None,
                }),
                StagedAttachment::Image { bytes, mime, .. } => items.push(UserInputItem::Image {
                    data: bytes,
                    mime_type: mime,
                }),
            }
        }
        if !trimmed.is_empty() {
            items.push(UserInputItem::Text {
                text: trimmed.clone(),
            });
        }
        let source_cmd = trimmed.starts_with('/').then(|| trimmed.clone());
        let is_running = select_is_turn_running(&store_h.0.read(cx).state);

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
        } else if is_running && self.send_mode == SendMode::Steer {
            store_h.0.update(cx, |store, _| {
                store.steer(items, Some(SteeringPriorityMirror::Now), host.agent.clone());
            });
        } else {
            store_h.0.update(cx, |store, cx| {
                store.submit_user_input(
                    trimmed.clone(),
                    items,
                    None,
                    source_cmd,
                    host.agent.clone(),
                    cx,
                );
            });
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
