//! 会话标题三级精化（自定义名 > AI 标题 > 首条消息派生）与 AI 标题生成。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::UNIX_EPOCH;

use zhuye_llm::{
    ChatEvent, ChatMessage, ChatRequest, ContentBlock, ModelRegistry, SystemBlock, SystemBlocks,
    UserContent,
};
use zhuye_protocol::{MessageRole, RolloutRecord, SessionInfo, ThreadId, derive_title};

use crate::domain::session_title::TitleScanState;
pub(super) use crate::domain::session_title::{
    extract_rollout_message_text as message_text, strip_injection,
};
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
        let _transition = agent.lock_session_transition().await;
        let gate = agent.sessions().gate_for(id);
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

    const TITLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);
    let mut stream = tokio::time::timeout(
        TITLE_TIMEOUT,
        client.stream(request, tokio_util::sync::CancellationToken::new()),
    )
    .await
    .map_err(|_| HostError {
        msg: "title generation request timed out".to_string(),
    })?
    .map_err(|e| HostError {
        msg: format!("title generation request failed: {e}"),
    })?;
    let mut raw = String::new();
    let mut thinking = String::new();
    use futures::StreamExt;
    tokio::time::timeout(TITLE_TIMEOUT, async {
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
        Ok::<(), HostError>(())
    })
    .await
    .map_err(|_| HostError {
        msg: "title generation stream timed out".to_string(),
    })??;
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
            s.title = Some(title.to_string());
        }
    }
    active_ids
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

#[derive(Clone)]
struct DerivedFileMeta {
    title: Option<String>,
    is_user_title: bool,
    has_conversation: bool,
}

type FileStamp = (u64, u32, u64);

#[derive(Clone)]
struct CachedScanEntry {
    stamp: FileStamp,
    meta: Option<(String, DerivedFileMeta)>,
}

static TITLE_SCAN_CACHE: LazyLock<Mutex<HashMap<PathBuf, CachedScanEntry>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(path).ok()?;
    let dur = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .unwrap_or_default();
    Some((dur.as_secs(), dur.subsec_nanos(), meta.len()))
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
    let mut items: Vec<(PathBuf, std::fs::FileType)> = Vec::new();
    for entry in entries.flatten() {
        // 修复原因/依据：使用 entry.file_type() 不跟随符号链接，避免 sessions/ 内存在软链环时栈溢出。
        if let Ok(ft) = entry.file_type() {
            items.push((entry.path(), ft));
        }
    }
    items.sort_by(|a, b| a.0.cmp(&b.0));
    for (path, ft) in items {
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            if matches!(
                path.file_name().and_then(|n| n.to_str()),
                Some("_titles" | "_names" | "_goals")
            ) {
                continue;
            }
            walk_for_titles(&path, out);
        } else if ft.is_file()
            && path.extension().and_then(|s| s.to_str()) == Some("jsonl")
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

fn scan_session_title_and_activity(path: &Path) -> Option<(String, DerivedFileMeta)> {
    use std::io::BufRead;
    let stamp = file_stamp(path)?;
    if let Ok(cache) = TITLE_SCAN_CACHE.lock()
        && let Some(cached) = cache.get(path)
        && cached.stamp == stamp
    {
        return cached.meta.clone();
    }

    let file = std::fs::File::open(path).ok()?;
    let mut reader = std::io::BufReader::new(file);
    let mut buf = Vec::new();
    let mut state = TitleScanState::new();
    loop {
        buf.clear();
        let Ok(n) = reader.read_until(b'\n', &mut buf) else {
            break;
        };
        if n == 0 {
            break;
        }
        // 使用 lossy 解码避免单行截断/非法 UTF-8 导致整个会话标题与活跃度丢失。
        let line = String::from_utf8_lossy(&buf);
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(record) = serde_json::from_str::<RolloutRecord>(trimmed) else {
            continue;
        };
        state.push(&record);
        if state.is_ready_to_stop() {
            break;
        }
    }
    let meta = state.finish();
    let parsed = if !meta.has_conversation && meta.title.is_none() {
        None
    } else {
        meta.session_id
            .or_else(|| session_file_id(path))
            .map(|session_id| {
                (
                    session_id,
                    DerivedFileMeta {
                        title: meta.title,
                        is_user_title: meta.is_user_title,
                        has_conversation: meta.has_conversation,
                    },
                )
            })
    };
    if let Ok(mut cache) = TITLE_SCAN_CACHE.lock() {
        if cache.len() >= 4096 {
            let drop_keys: Vec<PathBuf> = cache.keys().take(2048).cloned().collect();
            for k in drop_keys {
                cache.remove(&k);
            }
        }
        cache.insert(
            path.to_path_buf(),
            CachedScanEntry {
                stamp,
                meta: parsed.clone(),
            },
        );
    }
    parsed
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
