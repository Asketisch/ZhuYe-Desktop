//! 会话笔记只读查询服务（与 `zhuye_notes` 同源，UI 无关）。

use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zhuye_notes::NoteStore;
use zhuye_protocol::ThreadId;

use crate::error::HostResult;

/// 单条会话笔记条目。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionNoteInfo {
    pub text: String,
    pub created_at: String,
}

/// 含持久化笔记的会话汇总条目。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteSessionInfo {
    pub session_id: String,
    pub count: usize,
    pub updated_at: Option<String>,
}

fn notes_dir() -> Option<PathBuf> {
    zhuye_notes::resolve_notes_home().map(|h| h.join("session-notes"))
}

fn note_path(id: &ThreadId) -> Option<PathBuf> {
    Some(notes_dir()?.join(format!("{id}.jsonl")))
}

/// 列出指定会话的持久化笔记列表。
pub fn list_session_notes(id: &ThreadId) -> HostResult<Vec<SessionNoteInfo>> {
    let Some(path) = note_path(id) else {
        return Ok(Vec::new());
    };
    read_notes(&path)
}

/// 列出全部有笔记记录的会话（按最近更新时间降序）。
pub fn list_note_sessions() -> HostResult<Vec<NoteSessionInfo>> {
    let Some(dir) = notes_dir() else {
        return Ok(Vec::new());
    };
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut out: Vec<NoteSessionInfo> = Vec::new();
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("jsonl") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if ThreadId::parse_str(stem).is_err() {
            continue;
        }
        let notes = read_notes(&path)?;
        if notes.is_empty() {
            continue;
        }
        out.push(NoteSessionInfo {
            session_id: stem.to_string(),
            count: notes.len(),
            updated_at: notes.last().map(|note| note.created_at.clone()),
        });
    }
    out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(b.count.cmp(&a.count)));
    Ok(out)
}

fn read_notes(path: &Path) -> HostResult<Vec<SessionNoteInfo>> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let cap = zhuye_notes::SESSION_NOTE_CAP;
    let mut candidates = VecDeque::with_capacity(cap * 2);
    for line in BufReader::new(file).lines() {
        let line = match line {
            Ok(line) => line,
            Err(error) if error.kind() == std::io::ErrorKind::InvalidData => continue,
            Err(error) => return Err(error.into()),
        };
        let Ok(note) = serde_json::from_str::<zhuye_notes::SessionNote>(&line) else {
            continue;
        };
        if candidates.len() == cap * 2 {
            candidates.pop_front();
        }
        candidates.push_back(note);
    }
    let validator = zhuye_notes::InMemoryNoteStore::new();
    let mut notes = VecDeque::with_capacity(cap);
    for note in candidates {
        let Ok(validated) = validator.add(note.text) else {
            continue;
        };
        if notes.len() == cap {
            notes.pop_front();
        }
        notes.push_back(SessionNoteInfo {
            text: validated.text,
            created_at: note.created_at.to_rfc3339(),
        });
    }
    Ok(notes.into())
}
