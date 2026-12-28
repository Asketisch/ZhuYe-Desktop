//! 编辑器草稿与 Agent 代码修改逐块 Review 存储（对齐 `src/stores/editorStore.ts`）。

use std::collections::{BTreeMap, BTreeSet};

use gpui_kit::{Context, Global};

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

/// 待审查变更文件数量上限，防止长会话无界占用内存。
const MAX_PENDING_FILES: usize = 128;

/// 独立于会话切换的代码编辑审查 store。
#[derive(Debug, Default)]
pub struct EditorStore {
    pub drafts: BTreeMap<String, FileDraft>,
    pub saving: BTreeSet<String>,
    pub pending: BTreeMap<String, PendingFileEdit>,
    pub last_edited_path: Option<String>,
    pub content_version: BTreeMap<String, u64>,
    pending_gen: BTreeMap<String, u64>,
}

/// 挂载在 GPUI `App` 上的 [`EditorStore`] 实体句柄。
#[derive(Clone)]
pub struct EditorStoreHandle(pub gpui_kit::Entity<EditorStore>);

impl Global for EditorStoreHandle {}

impl EditorStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// 读取指定文件待审查队列的代数（用于异步写回防竞态校验）。
    pub fn pending_gen(&self, path: &str) -> u64 {
        self.pending_gen.get(path).copied().unwrap_or(0)
    }

    fn bump_pending_gen(&mut self, path: &str) {
        *self.pending_gen.entry(path.to_string()).or_insert(0) += 1;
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
        // 修复原因/依据：限制 pending 文件条目上限，超出时淘汰最久未更新的条目防止内存无界增长。
        if !self.pending.contains_key(path)
            && self.pending.len() >= MAX_PENDING_FILES
            && let Some(oldest_key) = self
                .pending
                .iter()
                .min_by_key(|(_, v)| v.updated_at)
                .map(|(k, _)| k.clone())
        {
            self.pending.remove(&oldest_key);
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
        self.bump_pending_gen(path);
        self.last_edited_path = Some(path.to_string());
        cx.notify();
    }

    /// 接受单块改动（仅移除 pending 标记，保留磁盘现状）。
    pub fn accept_hunk(&mut self, path: &str, index: usize, cx: &mut Context<Self>) {
        let Some(entry) = self.pending.get_mut(path) else {
            return;
        };
        let removed = if index < entry.hunks.len() {
            entry.hunks.remove(index);
            entry.updated_at = now_ms();
            true
        } else {
            false
        };
        if entry.hunks.is_empty() {
            self.pending.remove(path);
        }
        if removed {
            self.bump_pending_gen(path);
        }
        cx.notify();
    }

    /// 接受指定文件的全部待审查变更。
    pub fn accept_all(&mut self, path: &str, cx: &mut Context<Self>) {
        if self.pending.remove(path).is_some() {
            self.bump_pending_gen(path);
        }
        cx.notify();
    }

    /// 计算单个或全部 Hunk 逆向撤销后的期望文本（纯内存，不触碰阻塞磁盘/SSH IO）。
    pub fn compute_reject_text(
        &self,
        path: &str,
        all: bool,
        current_content: &str,
    ) -> Option<String> {
        let hunks = &self.pending.get(path)?.hunks;
        if all {
            apply_inverse_all(current_content, hunks)
        } else {
            // 修复原因/依据：必须与 apply_inverse_all 一致按逆序（最新 hunk 优先）撤销，避免重叠编辑锚定失败。
            let last = hunks.last()?;
            apply_inverse_hunk(current_content, last)
        }
    }

    /// 异步写回成功后再从待决列表清除单块或全部 hunk，并推进版本号。
    pub fn finish_reject(&mut self, path: &str, all: bool, cx: &mut Context<Self>) {
        let current_gen = self.pending_gen(path);
        let _ = self.finish_reject_if_gen(path, all, current_gen, cx);
    }

    /// 仅当待审查代数未变化时清除单块或全部 hunk，避免异步写回期间新到的 `record_edit` 被误清。
    pub fn finish_reject_if_gen(
        &mut self,
        path: &str,
        all: bool,
        expected_gen: u64,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.pending_gen(path) != expected_gen {
            tracing::warn!(
                path,
                expected_gen,
                actual_gen = self.pending_gen(path),
                "异步回滚完成期间待审查变更已更新，保留新变更不误清"
            );
            return false;
        }
        if let Some(entry) = self.pending.get_mut(path) {
            if all {
                entry.hunks.clear();
            } else {
                entry.hunks.pop();
            }
            entry.updated_at = now_ms();
            if entry.hunks.is_empty() {
                self.pending.remove(path);
            }
        }
        self.bump_pending_gen(path);
        *self.content_version.entry(path.to_string()).or_insert(0) += 1;
        cx.notify();
        true
    }
}
