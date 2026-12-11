//! 编辑器草稿与 Agent 代码修改逐块 Review 存储（对齐 `src/stores/editorStore.ts`）。

use std::collections::{BTreeMap, BTreeSet};

use gpui_kit::{Context, Global};
use zhuye_desktop_host::services::files as files_svc;
use zhuye_desktop_host::state::MinimalAgent;

use crate::stores::diff_hunks::{
    DiffHunk, apply_inverse_all, apply_inverse_hunk, parse_unified_diff,
};
use crate::stores::types::now_ms;

/// 单个文件的草稿缓冲。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDraft {
    pub text: String,
    pub base: String,
}

/// 单个文件待审查的 Agent 编辑变更集。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingFileEdit {
    pub hunks: Vec<DiffHunk>,
    pub updated_at: u64,
}

/// 独立于会话切换的代码编辑审查 store。
#[derive(Debug, Default)]
pub struct EditorStore {
    pub drafts: BTreeMap<String, FileDraft>,
    pub saving: BTreeSet<String>,
    pub pending: BTreeMap<String, PendingFileEdit>,
    pub last_edited_path: Option<String>,
    pub content_version: BTreeMap<String, u64>,
}

/// 挂载在 GPUI `App` 上的 [`EditorStore`] 实体句柄。
#[derive(Clone)]
pub struct EditorStoreHandle(pub gpui_kit::Entity<EditorStore>);

impl Global for EditorStoreHandle {}

impl EditorStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_draft(
        &mut self,
        path: &str,
        text: String,
        base: String,
        keep_clean: bool,
        cx: &mut Context<Self>,
    ) {
        let original = self.drafts.get(path).map_or(base, |prev| prev.base.clone());
        if text == original && !keep_clean {
            self.drafts.remove(path);
        } else {
            self.drafts.insert(
                path.to_string(),
                FileDraft {
                    text,
                    base: original,
                },
            );
        }
        cx.notify();
    }

    pub fn mark_saved(&mut self, path: &str, content: &str, cx: &mut Context<Self>) {
        let remove = self.drafts.get(path).is_some_and(|d| d.text == content);
        if remove {
            self.drafts.remove(path);
        } else if let Some(d) = self.drafts.get_mut(path) {
            d.base = content.to_string();
        }
        cx.notify();
    }

    /// 登记来自 `tool_call_end` 的文件 Unified Diff，供代码面板装饰与逐块回滚。
    pub fn record_edit(&mut self, path: &str, unified_diff: &str, cx: &mut Context<Self>) {
        let hunks = parse_unified_diff(unified_diff);
        if hunks.is_empty() {
            return;
        }
        let entry = self
            .pending
            .entry(path.to_string())
            .or_insert_with(|| PendingFileEdit {
                hunks: Vec::new(),
                updated_at: 0,
            });
        entry.hunks.extend(hunks);
        entry.updated_at = now_ms();
        self.last_edited_path = Some(path.to_string());
        cx.notify();
    }

    /// 接受单块改动（仅移除 pending 标记，保留磁盘现状）。
    pub fn accept_hunk(&mut self, path: &str, index: usize, cx: &mut Context<Self>) {
        let Some(entry) = self.pending.get_mut(path) else {
            return;
        };
        if index < entry.hunks.len() {
            entry.hunks.remove(index);
            entry.updated_at = now_ms();
        }
        if entry.hunks.is_empty() {
            self.pending.remove(path);
        }
        cx.notify();
    }

    /// 接受指定文件的全部待审查变更。
    pub fn accept_all(&mut self, path: &str, cx: &mut Context<Self>) {
        self.pending.remove(path);
        cx.notify();
    }

    /// 拒绝单块改动：在磁盘写回逆向内容后移除该 hunk，并自增 `content_version`。
    pub fn reject_hunk_sync(
        &mut self,
        agent: &MinimalAgent,
        path: &str,
        index: usize,
        current_content: &str,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let hunk = self.pending.get(path)?.hunks.get(index)?.clone();
        let restored = apply_inverse_hunk(current_content, &hunk)?;
        if files_svc::write_file(agent, path, &restored).is_err() {
            return None;
        }
        if let Some(entry) = self.pending.get_mut(path) {
            if index < entry.hunks.len() {
                entry.hunks.remove(index);
            }
            entry.updated_at = now_ms();
            if entry.hunks.is_empty() {
                self.pending.remove(path);
            }
        }
        *self.content_version.entry(path.to_string()).or_insert(0) += 1;
        cx.notify();
        Some(restored)
    }

    /// 拒绝全部变更（任一块无法唯一定位则整体不写盘）。
    pub fn reject_all_sync(
        &mut self,
        agent: &MinimalAgent,
        path: &str,
        current_content: &str,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let hunks = self.pending.get(path)?.hunks.clone();
        let restored = apply_inverse_all(current_content, &hunks)?;
        if files_svc::write_file(agent, path, &restored).is_err() {
            return None;
        }
        self.pending.remove(path);
        *self.content_version.entry(path.to_string()).or_insert(0) += 1;
        cx.notify();
        Some(restored)
    }
}
