//! 跨会话全文搜索服务（覆盖活跃树与归档树 JSONL 的 user/assistant 文本）。

use std::path::Path;

use serde::Serialize;
use zhuye_protocol::{RolloutRecord, SessionInfo};
use zhuye_rollout::{index as rollout_index, reader as rollout_reader};

use super::list::archive_base;
use super::titles::message_text;
use crate::error::{HostError, HostResult};
use crate::session_replay::sessions_base;

/// 单个会话的搜索命中。
#[derive(Debug, Clone, Serialize)]
pub struct SessionSearchHit {
    pub session_id: String,
    pub title: Option<String>,
    pub snippet: String,
    pub started_at: String,
    pub message_count: usize,
    pub match_count: usize,
}

const SESSION_SEARCH_SCAN_CAP: usize = 120;
const SESSION_SNIPPET_CONTEXT: usize = 60;

/// 跨会话全文搜索（ASCII 折叠大小写不敏感子串匹配）。
pub async fn search_sessions(
    query: &str,
    limit: Option<usize>,
) -> HostResult<Vec<SessionSearchHit>> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return Ok(Vec::new());
    }
    let limit = limit.unwrap_or(20).max(1);

    let Some(base) = sessions_base() else {
        return Err(HostError {
            msg: "no home dir".into(),
        });
    };
    let mut candidates: Vec<SessionInfo> = Vec::new();
    if let Ok(mut infos) = rollout_index::list_sessions(&base) {
        candidates.append(&mut infos);
    }
    if let Some(archive) = archive_base()
        && let Ok(mut infos) = rollout_index::list_sessions(&archive)
    {
        candidates.append(&mut infos);
    }
    candidates.sort_by_key(|a| std::cmp::Reverse(a.started_at));
    candidates.truncate(SESSION_SEARCH_SCAN_CAP);

    let mut hits: Vec<SessionSearchHit> = Vec::new();
    for info in candidates {
        let Some(path) = rollout_index::find_session_path(&base, info.session_id).or_else(|| {
            archive_base().and_then(|a| rollout_index::find_session_path(&a, info.session_id))
        }) else {
            continue;
        };
        let records = match replay_path_quiet(&path).await {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!(
                    session_id = %info.session_id,
                    path = %path.display(),
                    err = %e,
                    "replay failed; skipping"
                );
                continue;
            }
        };
        let mut match_count = 0usize;
        let mut snippet: Option<String> = None;
        for record in &records {
            let RolloutRecord::Message { content, .. } = record else {
                continue;
            };
            let Some(text) = message_text(content) else {
                continue;
            };
            let haystack = text.to_ascii_lowercase();
            let mut from = 0usize;
            while let Some(pos) = haystack[from..].find(&needle) {
                match_count += 1;
                if snippet.is_none() {
                    snippet = Some(build_snippet(&text, from + pos, needle.len()));
                }
                from += pos + needle.len();
                if from >= haystack.len() {
                    break;
                }
            }
        }
        if match_count > 0 {
            hits.push(SessionSearchHit {
                session_id: info.session_id.to_string(),
                title: info.title.clone(),
                snippet: snippet.unwrap_or_default(),
                started_at: info.started_at.to_rfc3339(),
                message_count: info.message_count,
                match_count,
            });
            if hits.len() >= limit {
                break;
            }
        }
    }
    Ok(hits)
}

async fn replay_path_quiet(path: &Path) -> anyhow::Result<Vec<RolloutRecord>> {
    rollout_reader::replay_path(path)
        .await
        .map_err(anyhow::Error::from)
}

pub(super) fn build_snippet(text: &str, match_start: usize, match_len: usize) -> String {
    let start = text
        .char_indices()
        .map(|(i, _)| i)
        .rfind(|i| *i <= match_start && match_start - *i >= SESSION_SNIPPET_CONTEXT)
        .unwrap_or(0);
    let end = text
        .char_indices()
        .map(|(i, _)| i)
        .skip_while(|i| *i < match_start + match_len)
        .find(|i| *i - (match_start + match_len) >= SESSION_SNIPPET_CONTEXT)
        .unwrap_or(text.len());
    let raw = &text[start..end];
    let mut collapsed = String::with_capacity(raw.len());
    let mut prev_space = true;
    for ch in raw.chars() {
        if ch.is_whitespace() {
            if !prev_space {
                collapsed.push(' ');
                prev_space = true;
            }
        } else {
            collapsed.push(ch);
            prev_space = false;
        }
    }
    let mut out = String::from(if start > 0 { "…" } else { "" });
    out.push_str(collapsed.trim());
    if end < text.len() {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod search_tests {
    use super::{SESSION_SNIPPET_CONTEXT, build_snippet};
    use proptest::prelude::*;

    #[test]
    fn snippet_folds_whitespace_and_marks_ellipsis() {
        let text = format!("{}target{}", "a".repeat(80), "b".repeat(80));
        let snippet = build_snippet(&text, 80, 6);
        assert!(snippet.starts_with('…'));
        assert!(snippet.ends_with('…'));
        assert!(snippet.contains("target"));
        assert!(!snippet.contains('\n'));
    }

    #[test]
    fn snippet_at_start_has_no_leading_ellipsis() {
        let text = "target at the very beginning of a longer body";
        let snippet = build_snippet(text, 0, 6);
        assert!(!snippet.starts_with('…'));
        assert!(snippet.contains("target"));
    }

    #[test]
    fn snippet_window_respects_context_chars() {
        let text = "x".repeat(SESSION_SNIPPET_CONTEXT * 3);
        let snippet = build_snippet(&text, SESSION_SNIPPET_CONTEXT * 2, 1);
        assert!(snippet.chars().count() <= SESSION_SNIPPET_CONTEXT * 2 + 1 + 2);
    }

    #[test]
    fn ascii_case_folding_keeps_byte_offsets_aligned() {
        let text = "İânside TARGET tail";
        let snippet = build_snippet(text, text.find("TARGET").unwrap(), 6);
        assert!(snippet.contains("TARGET"));
        assert!(snippet.contains("İânside"));
    }

    proptest::proptest! {
        #[test]
        fn snippet_never_panics_on_valid_char_boundaries(
            text in any::<String>(),
            skip in 0usize..64,
        ) {
            let start = text
                .char_indices()
                .map(|(i, _)| i)
                .chain(std::iter::once(text.len()))
                .nth(skip.min(text.chars().count()))
                .unwrap_or(text.len());
            let snippet = build_snippet(&text, start, 0);
            prop_assert!(!snippet.contains("  "), "连续空格: {:?}", snippet);
            prop_assert!(
                !snippet.contains('\n') && !snippet.contains('\r'),
                "含换行: {:?}",
                snippet
            );
        }
    }
}
