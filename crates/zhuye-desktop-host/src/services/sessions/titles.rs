//! 会话标题三级精化（自定义名 > AI 标题 > 首条消息派生）与 AI 标题生成。

use std::collections::HashMap;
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
    if sessions.is_empty() {
        return;
    }
    let custom = custom_names(base);
    let ai = ai_titles(base);
    let derived = derived_titles(base);
    for s in sessions.iter_mut() {
        let id = s.session_id.to_string();
        if let Some(name) = custom.get(&id) {
            s.title = Some(strip_injection(name));
        } else if let Some(title) = ai.get(&id) {
            s.title = Some(strip_injection(title));
        } else if let Some(title) = derived.get(&id) {
            s.title = Some(strip_injection(title));
        }
    }
}

pub(super) fn strip_injection(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    let mut rest = title;
    const CLOSE: &str = "</system-reminder>";
    while let Some(start) = rest.find("<system-reminder>") {
        out.push_str(&rest[..start]);
        let after = &rest[start..];
        match after.find(CLOSE) {
            Some(end) => {
                rest = &after[end + CLOSE.len()..];
            }
            None => {
                rest = "";
            }
        }
    }
    out.push_str(rest);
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

fn derived_titles(base: &Path) -> HashMap<String, String> {
    let mut out = HashMap::new();
    walk_for_titles(base, &mut out);
    out
}

fn walk_for_titles(dir: &Path, out: &mut HashMap<String, String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            walk_for_titles(&path, out);
        } else if path.extension().and_then(|s| s.to_str()) == Some("jsonl")
            && let Some((session_id, title)) = first_user_message_title_file(&path)
        {
            out.entry(session_id).or_insert(title);
        }
    }
}

fn first_user_message_title_file(path: &Path) -> Option<(String, String)> {
    use std::io::BufRead;
    let file = std::fs::File::open(path).ok()?;
    let lines = std::io::BufReader::new(file).lines();
    let mut meta_id: Option<String> = None;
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
                let Some(text) = message_text(&content) else {
                    continue;
                };
                let Some(title) = derive_title(&text) else {
                    continue;
                };
                let session_id = meta_id.or_else(|| session_file_id(path))?;
                return Some((session_id, title));
            }
            _ => {}
        }
    }
    None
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
