//! `services/sessions` 标题三级精化、种子抽取、注入块剥离与属性单测。

use std::path::{Path, PathBuf};

use proptest::prelude::*;
use tempfile::tempdir;
use zhuye_protocol::{MessageRole, RolloutRecord, SessionInfo, ThreadId, TurnId, derive_title};

use super::titles::{
    ai_titles, extract_title_seed, message_text, refine_session_titles,
    refine_session_titles_with_activity, session_file_id, strip_injection, truncate_seed,
};

fn write_file(dir: &Path, name: &str, body: &str) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, body).unwrap();
    path
}

fn meta_line(id: &ThreadId) -> String {
    format!(
        r#"{{"type":"session_meta","session_id":"{id}","model":"m","started_at":"2026-07-01T00:00:00Z"}}"#
    )
}

fn session_info(id: ThreadId, title: Option<String>) -> SessionInfo {
    SessionInfo {
        session_id: id,
        model: "m".into(),
        started_at: chrono::Utc::now(),
        message_count: 2,
        title,
        input_tokens: 0,
        output_tokens: 0,
        total_tokens: 0,
        cost_usd: None,
        parent_session_id: None,
        workspace: None,
    }
}

const BLOCK_ARRAY_USER_MSG: &str = r#"{"type":"message","turn_id":"aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee","role":"user","content":[{"text":"修复滚动条问题","type":"text"}]}"#;

proptest::proptest! {
    #[test]
    fn derived_title_is_bounded_and_single_line(text in any::<String>()) {
        if let Some(title) = derive_title(&text) {
            let n = title.chars().count();
            prop_assert!(
                n <= zhuye_protocol::recorder::TITLE_MAX_CHARS + 1,
                "超长: {} ({})",
                title,
                n
            );
            prop_assert!(
                !title.contains('\n') && !title.contains('\r'),
                "含换行: {:?}",
                title
            );
            let trimmed = title.trim();
            prop_assert!(trimmed == title, "首尾空白: {:?}", title);
            prop_assert!(!title.is_empty());
        }
        if text.trim().is_empty() {
            prop_assert!(derive_title(&text).is_none());
        }
    }
}

#[test]
fn refine_prefers_custom_over_ai_over_derived() {
    let dir = tempdir().unwrap();
    let base = dir.path();
    let id = ThreadId::new();

    std::fs::create_dir_all(base.join("_names")).unwrap();
    std::fs::write(base.join("_names").join(format!("{id}.name")), "手动名").unwrap();
    std::fs::create_dir_all(base.join("_titles")).unwrap();
    std::fs::write(base.join("_titles").join(format!("{id}.title")), "AI 标题").unwrap();
    let mut sessions = vec![session_info(id, None)];
    refine_session_titles(base, &mut sessions);
    assert_eq!(sessions[0].title.as_deref(), Some("手动名"));

    std::fs::remove_file(base.join("_names").join(format!("{id}.name"))).unwrap();
    let mut sessions = vec![session_info(id, None)];
    refine_session_titles(base, &mut sessions);
    assert_eq!(sessions[0].title.as_deref(), Some("AI 标题"));
}

#[test]
fn ai_titles_ignores_non_title_files_and_empty_entries() {
    let dir = tempdir().unwrap();
    let base = dir.path();
    std::fs::create_dir_all(base.join("_titles")).unwrap();
    std::fs::write(base.join("_titles").join("not-a-title"), "x").unwrap();
    let empty_id = ThreadId::new();
    std::fs::write(base.join("_titles").join(format!("{empty_id}.title")), "  ").unwrap();
    let ok_id = ThreadId::new();
    std::fs::write(
        base.join("_titles").join(format!("{ok_id}.title")),
        "标题\n",
    )
    .unwrap();
    let map = ai_titles(base);
    assert_eq!(map.len(), 1);
    assert_eq!(map[&ok_id.to_string()], "标题");
}

#[test]
fn extract_title_seed_takes_first_user_and_assistant() {
    let turn = TurnId::new();
    let records = vec![
        RolloutRecord::Message {
            turn_id: turn,
            role: MessageRole::User,
            content: serde_json::json!("第一问"),
        },
        RolloutRecord::Message {
            turn_id: turn,
            role: MessageRole::Assistant,
            content: serde_json::json!("第一答"),
        },
        RolloutRecord::Message {
            turn_id: turn,
            role: MessageRole::User,
            content: serde_json::json!("第二问"),
        },
    ];
    let (user, assistant) = extract_title_seed(&records);
    assert_eq!(user.as_deref(), Some("第一问"));
    assert_eq!(assistant.as_deref(), Some("第一答"));
}

#[test]
fn truncate_seed_caps_long_text() {
    let long = "字".repeat(3000);
    let cut = truncate_seed(&long, 2000);
    assert!(cut.chars().count() <= 2001);
    assert!(cut.ends_with('…'));
    assert_eq!(truncate_seed("短文本", 2000), "短文本");
}

#[test]
fn user_message_text_handles_string_and_block_array() {
    let string = serde_json::json!("直接文本");
    assert_eq!(message_text(&string).as_deref(), Some("直接文本"));

    let blocks = serde_json::json!([
        {"type": "text", "text": "修复"},
        {"type": "image", "data": "xx", "mime_type": "image/png"},
        {"type": "text", "text": "滚动条"}
    ]);
    assert_eq!(message_text(&blocks).as_deref(), Some("修复 滚动条"));

    let empty = serde_json::json!("   ");
    assert_eq!(message_text(&empty), None);
    let number = serde_json::json!(42);
    assert_eq!(message_text(&number), None);
}

#[test]
fn session_file_id_strips_rotation_suffix() {
    let active = PathBuf::from("/tmp/s/2026/07/01/abc-1.jsonl");
    assert_eq!(session_file_id(&active).as_deref(), Some("abc-1"));
    let rotated = PathBuf::from("/tmp/s/2026/07/01/abc-1.2.jsonl");
    assert_eq!(session_file_id(&rotated).as_deref(), Some("abc-1"));
}

#[test]
fn refine_prefers_custom_name_over_derived() {
    let dir = tempdir().unwrap();
    let base = dir.path();
    let day = base.join("2026").join("07").join("01");
    let id = ThreadId::new();
    write_file(
        &day,
        &format!("{id}.jsonl"),
        &format!("{}\n{BLOCK_ARRAY_USER_MSG}\n", meta_line(&id)),
    );
    std::fs::create_dir_all(base.join("_names")).unwrap();
    std::fs::write(base.join("_names").join(format!("{id}.name")), "我的会话").unwrap();

    let mut info = vec![session_info(
        id,
        Some("[{\"text\":\"修复滚动条问题\"}]".into()),
    )];
    refine_session_titles(base, &mut info);
    assert_eq!(info[0].title.as_deref(), Some("我的会话"));
}

#[test]
fn refine_derives_block_aware_title_when_no_custom_name() {
    let dir = tempdir().unwrap();
    let base = dir.path();
    let day = base.join("2026").join("07").join("01");
    let id = ThreadId::new();
    write_file(
        &day,
        &format!("{id}.jsonl"),
        &format!("{}\n{BLOCK_ARRAY_USER_MSG}\n", meta_line(&id)),
    );

    let mut info = vec![session_info(id, None)];
    refine_session_titles(base, &mut info);
    assert_eq!(info[0].title.as_deref(), Some("修复滚动条问题"));
}

#[test]
fn refine_derives_title_keyed_by_meta_id_when_filename_differs() {
    let dir = tempdir().unwrap();
    let base = dir.path();
    let day = base.join("2026").join("08").join("20");
    let id = ThreadId::new();
    write_file(
        &day,
        "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee.jsonl",
        &format!("{}\n{BLOCK_ARRAY_USER_MSG}\n", meta_line(&id)),
    );

    let mut info = vec![session_info(id, None)];
    refine_session_titles(base, &mut info);
    assert_eq!(info[0].title.as_deref(), Some("修复滚动条问题"));
}

#[test]
fn refine_keeps_title_for_session_without_user_message() {
    let dir = tempdir().unwrap();
    let base = dir.path();
    let day = base.join("2026").join("07").join("01");
    let id = ThreadId::new();
    write_file(&day, &format!("{id}.jsonl"), &meta_line(&id));

    let mut info = vec![session_info(id, Some("已有标题".into()))];
    refine_session_titles(base, &mut info);
    assert_eq!(info[0].title.as_deref(), Some("已有标题"));
}

#[test]
fn strip_injection_removes_system_reminder_blocks() {
    assert_eq!(
        strip_injection("echo hi <system-reminder> ## Project Instruction…"),
        "echo hi"
    );
    assert_eq!(
        strip_injection("<system-reminder>前置注入</system-reminder>真实问题"),
        "真实问题"
    );
    assert_eq!(strip_injection("问题 <system-reminder>未闭合"), "问题");
    assert_eq!(
        strip_injection("<system-reminder>x</system-reminder>"),
        "<system-reminder>x</system-reminder>"
    );
    assert_eq!(strip_injection("a  b\nc"), "a b c");
}

#[test]
fn refine_derives_assistant_or_compaction_fallback_and_prefers_user_fragment() {
    let dir = tempdir().unwrap();
    let base = dir.path();
    let day = base.join("2026").join("12").join("03");

    // 1) 仅含助手回复（含 thinking 块）
    let assist_id = ThreadId::new();
    let assist_line = r#"{"type":"message","turn_id":"aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee","role":"assistant","content":[{"type":"text","text":"<thinking>\n推理草稿\n</thinking>"},{"type":"text","text":"完成双语赞助页与榜单改造"}]}"#;
    write_file(
        &day,
        &format!("{assist_id}.jsonl"),
        &format!("{}\n{assist_line}\n", meta_line(&assist_id)),
    );

    // 2) 仅含压缩摘要
    let compact_id = ThreadId::new();
    let compact_line = r#"{"type":"compaction","turn_id":"bbbbbbbb-cccc-4ddd-8eee-ffffffffffff","strategy":"llm_summarize","removed_count":4,"summary":"旧会话摘要内容","before_tokens":100,"after_tokens":20}"#;
    write_file(
        &day,
        &format!("{compact_id}.jsonl"),
        &format!("{}\n{compact_line}\n", meta_line(&compact_id)),
    );

    // 3) 轮转分片：.1 仅助手回复，活跃分片含真实 user 问句，应优先保留 user 标题
    let rot_id = ThreadId::new();
    write_file(
        &day,
        &format!("{rot_id}.1.jsonl"),
        &format!("{}\n{assist_line}\n", meta_line(&rot_id)),
    );
    write_file(
        &day,
        &format!("{rot_id}.jsonl"),
        &format!("{}\n{BLOCK_ARRAY_USER_MSG}\n", meta_line(&rot_id)),
    );

    // 4) 空壳（无对话消息）：不纳入活跃 ID 集合
    let empty_id = ThreadId::new();
    write_file(&day, &format!("{empty_id}.jsonl"), &meta_line(&empty_id));

    let mut infos = vec![
        session_info(assist_id, None),
        session_info(compact_id, None),
        session_info(rot_id, None),
        session_info(empty_id, None),
    ];
    let active = refine_session_titles_with_activity(base, &mut infos);
    assert_eq!(infos[0].title.as_deref(), Some("完成双语赞助页与榜单改造"));
    assert_eq!(infos[1].title.as_deref(), Some("旧会话摘要内容"));
    assert_eq!(infos[2].title.as_deref(), Some("修复滚动条问题"));
    assert_eq!(infos[3].title, None);
    assert!(active.contains(&assist_id.to_string()));
    assert!(active.contains(&compact_id.to_string()));
    assert!(active.contains(&rot_id.to_string()));
    assert!(!active.contains(&empty_id.to_string()));
}
