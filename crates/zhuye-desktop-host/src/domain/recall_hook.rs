//! 跨会话笔记召回 Hook：每轮按当前提示词 BM25 召回其他会话笔记。
//!
//! 消费上游 [`zhuye_notes::recall_cross_session_scoped`] 与 [`zhuye_memory::backend_from_env`]，
//! 与 CLI 无头端保持同一召回口径：sqlite 记忆后端时按工作区过滤，零相关时不注入。

use std::path::PathBuf;

use async_trait::async_trait;
use zhuye_hooks::decision::{HookDecision, SystemMessage};
use zhuye_hooks::event::{HookEvent, HookEventKind};
use zhuye_hooks::hook::{Hook, HookError};

/// 跨会话笔记召回 Hook，在每轮 `UserPromptSubmit` 时按相关性注入历史笔记。
pub struct CrossSessionRecallHook {
    /// 需要排除的当前会话 ID（避免召回本会话自己的笔记）。
    current_thread: String,
    /// 测试或显式覆盖使用的笔记根目录；为 `None` 时走 `zhuye_notes::resolve_notes_home`。
    notes_home: Option<PathBuf>,
    /// 工作区过滤路径（仅当记忆后端为 sqlite 时注入）。
    workspace_filter: Option<String>,
}

impl CrossSessionRecallHook {
    /// 创建一个绑定当前会话 ID 的跨会话笔记召回 Hook。
    pub fn new(current_thread: impl Into<String>) -> Self {
        Self {
            current_thread: current_thread.into(),
            notes_home: None,
            workspace_filter: None,
        }
    }

    /// 覆盖笔记根目录（仅测试或特定宿主隔离路径使用）。
    pub fn with_notes_home(mut self, home: impl Into<PathBuf>) -> Self {
        self.notes_home = Some(home.into());
        self
    }

    /// 限定按工作区归属过滤召回的笔记。
    pub fn with_workspace_filter(mut self, workspace: impl Into<String>) -> Self {
        self.workspace_filter = Some(workspace.into());
        self
    }
}

#[async_trait]
impl Hook for CrossSessionRecallHook {
    fn name(&self) -> &str {
        "cross-session-recall"
    }

    fn description(&self) -> &str {
        "按查询相关度召回其他会话的笔记(BM25 top-k,零相关不注入)"
    }

    fn events(&self) -> &[HookEventKind] {
        &[HookEventKind::UserPromptSubmit]
    }

    async fn handle(&self, event: &HookEvent) -> Result<HookDecision, HookError> {
        let HookEvent::UserPromptSubmit { text, .. } = event else {
            return Ok(HookDecision::Allow);
        };
        let query = text.trim();
        if query.is_empty() {
            return Ok(HookDecision::Allow);
        }
        let Some(home) = self
            .notes_home
            .clone()
            .or_else(zhuye_notes::resolve_notes_home)
        else {
            return Ok(HookDecision::Allow);
        };
        let hits = zhuye_notes::recall_cross_session_scoped(
            &home,
            &self.current_thread,
            query,
            zhuye_notes::RECALL_LIMIT,
            self.workspace_filter.as_deref(),
        );
        if hits.is_empty() {
            return Ok(HookDecision::Allow);
        }
        let mut body = String::from("来自其他会话的相关笔记(BM25 召回,供参考;不保证仍有效):\n");
        for (idx, note) in hits.iter().enumerate() {
            let at = note
                .created_at
                .map_or_else(|| "未知时间".to_string(), |t| t.to_rfc3339());
            body.push_str(&format!(
                "{}. [{at} 会话 {}] {}\n",
                idx + 1,
                note.thread_id,
                note.text
            ));
        }
        Ok(HookDecision::InjectMessage(SystemMessage::new(body)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zhuye_hooks::event::HookContext;
    use zhuye_protocol::{PermissionMode, ThreadId, TurnId};

    fn prompt_event(text: &str) -> HookEvent {
        HookEvent::UserPromptSubmit {
            text: text.to_string(),
            ctx: HookContext {
                session_id: ThreadId::new(),
                turn_id: TurnId::new(),
                workspace: PathBuf::from("/tmp"),
                permission_mode: PermissionMode::Auto,
                approval_policy: None,
            },
        }
    }

    #[tokio::test]
    async fn empty_prompt_allows_without_injection() {
        let dir = tempfile::tempdir().expect("tempdir");
        let hook = CrossSessionRecallHook::new("current").with_notes_home(dir.path());
        let decision = hook.handle(&prompt_event("   ")).await.expect("handle");
        assert!(matches!(decision, HookDecision::Allow));
    }

    #[tokio::test]
    async fn recalls_other_session_note_and_excludes_self() {
        let dir = tempfile::tempdir().expect("tempdir");
        let notes_dir = dir.path().join("session-notes");
        std::fs::create_dir_all(&notes_dir).expect("mkdir");
        std::fs::write(
            notes_dir.join("other.jsonl"),
            "{\"thread_id\":\"other\",\"workspace\":\"/ws-a\",\"text\":\"postgres vacuum tuning guide\"}\n",
        )
        .expect("write other");
        std::fs::write(
            notes_dir.join("current.jsonl"),
            "{\"thread_id\":\"current\",\"workspace\":\"/ws-a\",\"text\":\"postgres current thread\"}\n",
        )
        .expect("write self");

        let hook = CrossSessionRecallHook::new("current")
            .with_notes_home(dir.path())
            .with_workspace_filter("/ws-a");
        let decision = hook
            .handle(&prompt_event("postgres vacuum"))
            .await
            .expect("handle");
        match decision {
            HookDecision::InjectMessage(msg) => {
                assert!(msg.content.contains("other"));
                assert!(!msg.content.contains("current thread"));
            }
            other => panic!("expected InjectMessage, got {other:?}"),
        }
    }
}
