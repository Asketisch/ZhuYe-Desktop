//! 会话标题三级精化（自定义名 > AI 标题 > 首条消息派生）与 AI 标题生成。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use zhuye_llm::{
    ChatEvent, ChatMessage, ChatRequest, ContentBlock, ModelRegistry, SystemBlock, SystemBlocks,
    UserContent,
};
use zhuye_protocol::{MessageRole, RolloutRecord, SessionInfo, ThreadId, derive_title};

use crate::error::{HostError, HostResult};
use crate::session_replay::{replay_session, sessions_base};
use crate::state::MinimalAgent;

/// AI 生成会话标题并落盘 `_titles/<id>.title`（若有手动命名则直接返回手动名）。
pub async fn generate_session_title(
    agent: &MinimalAgent,
    id: ThreadId,
    force: Option<bool>,
) -> HostResult<String> {
    let base = sessions_base().ok_or_else(|| HostError {
        msg: "no home dir".into(),
    })?;
    let id_str = id.to_string();

    if let Some(name) = custom_names(&base).get(&id_str) {
        return Ok(name.clone());
    }
    let titles_dir = base.join("_titles");
    let title_path = titles_dir.join(format!("{id_str}.title"));
    if force != Some(true)
        && let Ok(existing) = std::fs::read_to_string(&title_path)
    {
        let trimmed = existing.trim().to_string();
        if !trimmed.is_empty() {
            return Ok(trimmed);
        }
    }

    let (gate, records) = {
        let _transition = agent.inner.session_transition_lock.lock().await;
        let gate = crate::state::recorder_guard::gate_for(agent, id);
        let records = replay_session(&base, &id).await.map_err(|e| HostError {
            msg: format!("replay_session({id}) failed: {e:#}"),
        })?;
        (gate, records)
    };
    let (user_text, assistant_text) = extract_title_seed(&records);
    let Some(user_text) = user_text else {
        return Err(HostError {
            msg: "session has no user message to summarize".into(),
        });
    };

    let registry = agent
        .inner
        .model_registry
        .lock()
        .clone()
        .ok_or_else(|| HostError {
            msg: "agent not installed yet".into(),
        })?;
    let spec = agent.model_spec();
    let client = registry.resolve(&spec).ok_or_else(|| HostError {
        msg: format!("no available client for model spec '{spec}'"),
    })?;
    let request = ChatRequest {
        model: ModelRegistry::model_name(&spec).to_string(),
        messages: vec![ChatMessage::User(UserContent {
            blocks: vec![ContentBlock::text(format!(
                "用户:{}\n助手:{}",
                truncate_seed(&user_text, 2000),
                truncate_seed(assistant_text.as_deref().unwrap_or("(无回复)"), 1000),
            ))],
        })],
        system: SystemBlocks(vec![SystemBlock {
            text: "根据对话开头为这个会话生成一个简短标题(不超过 20 个汉字或 8 个单词)。\
                   只输出标题本身:不要引号、句号、前缀或任何解释;使用用户消息的语言。"
                .to_string(),
            cache_control: None,
            ephemeral: false,
        }]),
        max_tokens: Some(2048),
        temperature: Some(0.3),
        ..ChatRequest::default()
    };

    let mut stream = client
        .stream(request, tokio_util::sync::CancellationToken::new())
        .await
        .map_err(|e| HostError {
            msg: format!("title generation request failed: {e}"),
        })?;
    let mut raw = String::new();
    let mut thinking = String::new();
    use futures::StreamExt;
    while let Some(event) = stream.next().await {
        match event {
            Ok(ChatEvent::ContentDelta(delta)) => raw.push_str(&delta),
            Ok(ChatEvent::ThinkingDelta(delta)) => thinking.push_str(&delta),
            Ok(ChatEvent::MessageStop | ChatEvent::MessageStopTruncated { .. }) => break,
            Ok(_) => {}
            Err(e) => {
                return Err(HostError {
                    msg: format!("title generation stream failed: {e}"),
                });
            }
        }
    }
    if raw.trim().is_empty() {
        raw = thinking;
    }
    let Some(title) = derive_title(&raw) else {
        return Err(HostError {
            msg: "model returned an empty title".into(),
        });
    };

    super::title_commit::commit(
        agent,
        &base,
        id,
        &user_text,
        force == Some(true),
        &title,
        &gate,
    )
    .await
}

pub(super) fn truncate_seed(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let head: String = text.chars().take(max_chars).collect();
    format!("{head}…")
}

pub(super) fn extract_title_seed(records: &[RolloutRecord]) -> (Option<String>, Option<String>) {
    let mut user: Option<String> = None;
    let mut assistant: Option<String> = None;
    for record in records {
        if let RolloutRecord::Message { role, content, .. } = record {
            match role {
                MessageRole::User if user.is_none() => user = message_text(content),
                MessageRole::Assistant if assistant.is_none() => assistant = message_text(content),
                _ => {}
            }
            if user.is_some() && assistant.is_some() {
                break;
            }
        }
    }
    (user, assistant)
}

pub(super) fn message_text(content: &serde_json::Value) -> Option<String> {
    match content {
        serde_json::Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
        serde_json::Value::Array(blocks) => {
            let texts: Vec<&str> = blocks
                .iter()
                .filter(|b| b.get("type").and_then(|t| t.as_str()) == Some("text"))
                .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
                .collect();
            let joined = texts.join(" ");
            if joined.trim().is_empty() {
                None
            } else {
                Some(joined)
            }
        }
        _ => None,
    }
}

pub(super) fn refine_session_titles(base: &Path, sessions: &mut [SessionInfo]) {
    let _ = refine_session_titles_with_activity(base, sessions);
}

/// 精化会话标题并返回确实包含对话记录（消息或压缩摘要）的会话 ID 集合，用于过滤空壳文件。
pub(super) fn refine_session_titles_with_activity(
    base: &Path,
    sessions: &mut [SessionInfo],
) -> HashSet<String> {
    if sessions.is_empty() {
        return HashSet::new();
    }
    let custom = custom_names(base);
    let ai = ai_titles(base);
    let derived = derived_titles(base);
    let active_ids = derived
        .iter()
        .filter(|(_, meta)| meta.has_conversation)
        .map(|(id, _)| id.clone())
        .collect();
    for s in sessions.iter_mut() {
        let id = s.session_id.to_string();
        if let Some(name) = custom.get(&id) {
            s.title = Some(strip_injection(name));
        } else if let Some(title) = ai.get(&id) {
            s.title = Some(strip_injection(title));
        } else if let Some(title) = derived.get(&id).and_then(|m| m.title.as_deref()) {
            s.title = Some(strip_injection(title));
        }
    }
    active_ids
}

fn strip_tagged_segment(text: &str, open: &str, close: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(open) {
        out.push_str(&rest[..start]);
        let after = &rest[start..];
        match after.find(close) {
            Some(end) => {
                rest = &after[end + close.len()..];
            }
            None => {
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

pub(super) fn strip_injection(title: &str) -> String {
    let out = strip_tagged_segment(title, "<system-reminder>", "</system-reminder>");
    let cleaned = out.trim();
    if cleaned.is_empty() {
        return title.trim().to_string();
    }
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) fn ai_titles(base: &Path) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Ok(entries) = std::fs::read_dir(base.join("_titles")) else {
        return out;
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name().to_string_lossy().to_string();
        let Some(id) = file_name.strip_suffix(".title") else {
            continue;
        };
        match std::fs::read_to_string(entry.path()) {
            Ok(text) if !text.trim().is_empty() => {
                out.insert(id.to_string(), text.trim().to_string());
            }
            _ => {}
        }
    }
    out
}

pub(super) fn custom_names(base: &Path) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Ok(entries) = std::fs::read_dir(base.join("_names")) else {
        return out;
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name().to_string_lossy().to_string();
        let Some(id) = file_name.strip_suffix(".name") else {
            continue;
        };
        match std::fs::read_to_string(entry.path()) {
            Ok(text) if !text.trim().is_empty() => {
                out.insert(id.to_string(), text.trim().to_string());
            }
            _ => {}
        }
    }
    out
}

struct DerivedFileMeta {
    title: Option<String>,
    is_user_title: bool,
    has_conversation: bool,
}

fn derived_titles(base: &Path) -> HashMap<String, DerivedFileMeta> {
    let mut out = HashMap::new();
    walk_for_titles(base, &mut out);
    out
}

fn walk_for_titles(dir: &Path, out: &mut HashMap<String, DerivedFileMeta>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            walk_for_titles(&path, out);
        } else if path.extension().and_then(|s| s.to_str()) == Some("jsonl")
            && let Some((session_id, meta)) = scan_session_title_and_activity(&path)
        {
            out.entry(session_id)
                .and_modify(|existing| {
                    existing.has_conversation |= meta.has_conversation;
                    if (meta.is_user_title && !existing.is_user_title && meta.title.is_some())
                        || (existing.title.is_none() && meta.title.is_some())
                    {
                        existing.title = meta.title.clone();
                        existing.is_user_title = meta.is_user_title;
                    }
                })
                .or_insert(meta);
        }
    }
}

fn assistant_fallback_title(content: &serde_json::Value) -> Option<String> {
    let raw = message_text(content)?;
    let no_thinking = strip_tagged_segment(&raw, "<thinking>", "</thinking>");
    let cleaned = strip_tagged_segment(&no_thinking, "<system-reminder>", "</system-reminder>");
    if cleaned.trim().is_empty() {
        return None;
    }
    derive_title(&cleaned)
}

fn scan_session_title_and_activity(path: &Path) -> Option<(String, DerivedFileMeta)> {
    use std::io::BufRead;
    let file = std::fs::File::open(path).ok()?;
    let lines = std::io::BufReader::new(file).lines();
    let mut meta_id: Option<String> = None;
    let mut has_conversation = false;
    let mut fallback_title: Option<String> = None;
    for line in lines {
        let line = line.ok()?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(record) = serde_json::from_str::<RolloutRecord>(trimmed) else {
            continue;
        };
        match record {
            RolloutRecord::SessionMeta { session_id, .. } => {
                meta_id = Some(session_id.to_string());
            }
            RolloutRecord::Message {
                role: MessageRole::User,
                content,
                ..
            } => {
                has_conversation = true;
                let Some(text) = message_text(&content) else {
                    continue;
                };
                let Some(title) = derive_title(&text) else {
                    continue;
                };
                let session_id = meta_id.or_else(|| session_file_id(path))?;
                return Some((
                    session_id,
                    DerivedFileMeta {
                        title: Some(title),
                        is_user_title: true,
                        has_conversation: true,
                    },
                ));
            }
            RolloutRecord::Message {
                role: MessageRole::Assistant,
                content,
                ..
            } => {
                has_conversation = true;
                if fallback_title.is_none() {
                    fallback_title = assistant_fallback_title(&content);
                }
            }
            RolloutRecord::Compaction { summary, .. } => {
                has_conversation = true;
                if fallback_title.is_none() {
                    fallback_title = derive_title(&strip_injection(&summary));
                }
            }
            _ => {}
        }
    }
    if !has_conversation && fallback_title.is_none() {
        return None;
    }
    let session_id = meta_id.or_else(|| session_file_id(path))?;
    Some((
        session_id,
        DerivedFileMeta {
            title: fallback_title,
            is_user_title: false,
            has_conversation,
        },
    ))
}

pub(super) fn session_file_id(path: &Path) -> Option<String> {
    let stem = path.file_name()?.to_str()?.strip_suffix(".jsonl")?;
    if let Some((head, n)) = stem.rsplit_once('.')
        && n.parse::<usize>().is_ok()
    {
        return Some(head.to_string());
    }
    Some(stem.to_string())
}
