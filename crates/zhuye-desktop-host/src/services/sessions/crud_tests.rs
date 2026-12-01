//! `services/sessions` 分页、文件扫描、回放排序、删除与归档回滚单测。

use std::path::{Path, PathBuf};

use tempfile::tempdir;
use zhuye_protocol::{RolloutRecord, SessionInfo, ThreadId, TurnId};
use zhuye_rollout::index as rollout_index;

use super::crud::{delete_session_paths, move_file, move_session_files, move_session_tree};
use super::titles::refine_session_titles;
use crate::error::HostError;
use crate::session_replay::{replay_session, session_files};

fn paginate<T: Clone>(mut all: Vec<T>, limit: Option<usize>, offset: Option<usize>) -> Vec<T> {
    let off = offset.unwrap_or(0);
    if off >= all.len() {
        return Vec::new();
    }
    let mut rest = if off > 0 { all.split_off(off) } else { all };
    if let Some(n) = limit
        && n < rest.len()
    {
        rest.truncate(n);
    }
    rest
}

#[test]
fn pagination_no_limit_returns_all() {
    let v: Vec<String> = (0..5).map(|i| format!("t-{i}")).collect();
    assert_eq!(paginate(v, None, None).len(), 5);
}

#[test]
fn pagination_limit_truncates() {
    let v: Vec<String> = (0..5).map(|i| format!("t-{i}")).collect();
    assert_eq!(paginate(v, Some(2), None).len(), 2);
}

#[test]
fn pagination_offset_skips() {
    let v: Vec<String> = (0..5).map(|i| format!("t-{i}")).collect();
    let out = paginate(v, None, Some(2));
    assert_eq!(out.len(), 3);
    assert_eq!(out[0], "t-2");
}

#[test]
fn pagination_offset_and_limit() {
    let v: Vec<String> = (0..10).map(|i| format!("t-{i}")).collect();
    let out = paginate(v, Some(3), Some(2));
    assert_eq!(out, vec!["t-2", "t-3", "t-4"]);
}

#[test]
fn pagination_offset_beyond_end_returns_empty() {
    let v: Vec<String> = (0..3).map(|i| format!("t-{i}")).collect();
    assert_eq!(paginate(v, None, Some(10)).len(), 0);
}

fn write_file(dir: &Path, name: &str, body: &str) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, body).unwrap();
    path
}

const SESSION_META_LINE: &str = r#"{"type":"session_meta","session_id":"11111111-2222-3333-4444-555555555555","model":"m","started_at":"2026-07-01T00:00:00Z"}"#;
const OTHER_SESSION_META_LINE: &str = r#"{"type":"session_meta","session_id":"99999999-9999-9999-9999-999999999999","model":"m","started_at":"2026-07-01T00:00:00Z"}"#;

#[test]
fn session_files_orders_rotated_copies_chronologically() {
    let dir = tempdir().unwrap();
    let base = dir.path();
    let day = base.join("2026").join("07").join("01");
    write_file(
        &day,
        "11111111-2222-3333-4444-555555555555.jsonl",
        SESSION_META_LINE,
    );
    write_file(
        &day,
        "11111111-2222-3333-4444-555555555555.1.jsonl",
        SESSION_META_LINE,
    );
    write_file(
        &day,
        "11111111-2222-3333-4444-555555555555.3.jsonl",
        SESSION_META_LINE,
    );
    let older = base.join("2026").join("06").join("30");
    write_file(
        &older,
        "11111111-2222-3333-4444-555555555555.jsonl",
        SESSION_META_LINE,
    );
    write_file(
        &day,
        "99999999-9999-9999-9999-999999999999.jsonl",
        OTHER_SESSION_META_LINE,
    );
    write_file(&day, "11111111-2222-3333-4444-555555555555.json", "x");

    let id = ThreadId::parse_str("11111111-2222-3333-4444-555555555555").unwrap();
    let files = session_files(base, &id).unwrap();
    let names: Vec<String> = files
        .iter()
        .map(|p| {
            format!(
                "{}/{}",
                p.parent().unwrap().file_name().unwrap().to_str().unwrap(),
                p.file_name().unwrap().to_str().unwrap()
            )
        })
        .collect();
    assert_eq!(names.len(), 4);
    assert!(names[0].starts_with("30/"));
    assert!(names[1].ends_with(".3.jsonl"));
    assert!(names[2].ends_with(".1.jsonl"));
    assert!(names[3].ends_with("11111111-2222-3333-4444-555555555555.jsonl"));
}

#[tokio::test]
async fn replay_orders_rotated_records_from_oldest_to_newest() {
    let dir = tempdir().unwrap();
    let sid = ThreadId::new();
    let tid = TurnId::new();
    for (suffix, text) in [(".3", "old"), (".1", "middle"), ("", "new")] {
        let record = RolloutRecord::message(
            tid,
            zhuye_protocol::MessageRole::User,
            serde_json::json!(text),
        );
        let body = format!("{}\n", serde_json::to_string(&record).unwrap());
        std::fs::write(dir.path().join(format!("{sid}{suffix}.jsonl")), body).unwrap();
    }
    let records = replay_session(dir.path(), &sid).await.unwrap();
    let messages: Vec<_> = records
        .iter()
        .filter_map(|record| match record {
            RolloutRecord::Message { content, .. } => content.as_str(),
            _ => None,
        })
        .collect();
    assert_eq!(messages, ["old", "middle", "new"]);
}

#[test]
fn session_scan_reports_invalid_root_instead_of_empty_history() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("not-a-directory");
    std::fs::write(&file, "x").unwrap();
    assert!(session_files(&file, &ThreadId::new()).is_err());
    assert!(
        session_files(&dir.path().join("missing"), &ThreadId::new())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn session_files_matches_by_embedded_meta_id_when_filename_differs() {
    let dir = tempdir().unwrap();
    let base = dir.path();
    let day = base.join("2026").join("08").join("20");
    write_file(
        &day,
        "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee.jsonl",
        SESSION_META_LINE,
    );

    let id = ThreadId::parse_str("11111111-2222-3333-4444-555555555555").unwrap();
    let files = session_files(base, &id).unwrap();
    assert_eq!(files.len(), 1);
    assert!(
        files[0]
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("aaaaaaaa")
    );

    let other = ThreadId::parse_str("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee").unwrap();
    assert!(session_files(base, &other).unwrap().is_empty());
}

#[test]
fn session_files_falls_back_to_filename_without_meta() {
    let dir = tempdir().unwrap();
    let base = dir.path();
    let day = base.join("2026").join("07").join("01");
    write_file(
        &day,
        "11111111-2222-3333-4444-555555555555.jsonl",
        "garbage\n",
    );
    write_file(
        &day,
        "11111111-2222-3333-4444-555555555555.1.jsonl",
        "garbage\n",
    );
    write_file(
        &day,
        "11111111-2222-3333-4444-555555555555.9.jsonl",
        "garbage\n",
    );

    let id = ThreadId::parse_str("11111111-2222-3333-4444-555555555555").unwrap();
    let files = session_files(base, &id).unwrap();
    assert_eq!(files.len(), 2);
}

#[test]
fn delete_session_removes_files_custom_name_and_legacy_dir() {
    let dir = tempdir().unwrap();
    let base = dir.path();
    let id = ThreadId::new();
    let day = base.join("2026").join("08").join("20");
    write_file(
        &day,
        "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee.jsonl",
        &format!(
            r#"{{"type":"session_meta","session_id":"{id}","model":"m","started_at":"2026-08-20T00:00:00Z"}}"#
        ),
    );
    write_file(
        &day,
        &format!("{id}.jsonl"),
        &format!(
            r#"{{"type":"session_meta","session_id":"{id}","model":"m","started_at":"2026-08-20T00:00:00Z"}}"#
        ),
    );
    std::fs::create_dir_all(base.join("_names")).unwrap();
    std::fs::write(base.join("_names").join(format!("{id}.name")), "n").unwrap();
    std::fs::create_dir_all(base.join(id.to_string())).unwrap();
    write_file(
        &day,
        "99999999-9999-9999-9999-999999999999.jsonl",
        OTHER_SESSION_META_LINE,
    );

    let removed = delete_session_paths(base, &id).unwrap();
    assert_eq!(removed, 4);
    assert!(
        !day.join("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee.jsonl")
            .exists()
    );
    assert!(!day.join(format!("{id}.jsonl")).exists());
    assert!(!base.join("_names").join(format!("{id}.name")).exists());
    assert!(!base.join(id.to_string()).exists());
    assert!(
        day.join("99999999-9999-9999-9999-999999999999.jsonl")
            .exists()
    );
}

#[test]
fn archive_collision_preserves_all_source_and_destination_files() {
    let dir = tempdir().unwrap();
    let source = dir.path().join("sessions");
    let archive = dir.path().join("archive");
    let id = ThreadId::new();
    let relative = PathBuf::from("2026/01/01").join(format!("{id}.jsonl"));
    write_file(
        relative.parent().map(|p| source.join(p)).unwrap().as_path(),
        &format!("{id}.jsonl"),
        "source",
    );
    write_file(
        relative
            .parent()
            .map(|p| archive.join(p))
            .unwrap()
            .as_path(),
        &format!("{id}.jsonl"),
        "destination",
    );
    let title = source.join("_names").join(format!("{id}.name"));
    write_file(
        title.parent().unwrap(),
        title.file_name().unwrap().to_str().unwrap(),
        "name",
    );
    assert!(move_session_tree(&source, &archive, &id).is_err());
    assert_eq!(
        std::fs::read_to_string(source.join(&relative)).unwrap(),
        "source"
    );
    assert_eq!(
        std::fs::read_to_string(archive.join(&relative)).unwrap(),
        "destination"
    );
    assert_eq!(std::fs::read_to_string(title).unwrap(), "name");
}

#[test]
fn move_file_never_overwrites_existing_destination() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("src");
    let dest = dir.path().join("dest");
    std::fs::write(&src, "source").unwrap();
    std::fs::write(&dest, "destination").unwrap();
    assert!(move_file(&src, &dest).is_err());
    assert_eq!(std::fs::read_to_string(src).unwrap(), "source");
    assert_eq!(std::fs::read_to_string(dest).unwrap(), "destination");
}

#[test]
fn failed_archive_move_restores_previously_moved_files() {
    let dir = tempdir().unwrap();
    let source = dir.path().join("source");
    let target = dir.path().join("target");
    std::fs::create_dir_all(&source).unwrap();
    let moves = [("first", "one"), ("second", "two")]
        .into_iter()
        .map(|(from, to)| {
            let original = source.join(from);
            std::fs::write(&original, from).unwrap();
            (original, target.join(to))
        })
        .collect::<Vec<_>>();
    let mut count = 0;
    let result = move_session_files(&moves, |from, to| {
        count += 1;
        if count == 2 {
            return Err(HostError {
                msg: "simulated failure".into(),
            });
        }
        move_file(from, to)
    });
    assert!(result.is_err());
    assert_eq!(std::fs::read_to_string(&moves[0].0).unwrap(), "first");
    assert_eq!(std::fs::read_to_string(&moves[1].0).unwrap(), "second");
    assert!(!moves[0].1.exists());
    assert!(!moves[1].1.exists());
}

#[test]
fn failed_archive_rollback_preserves_both_existing_and_moved_files() {
    let dir = tempdir().unwrap();
    let first = dir.path().join("first");
    let second = dir.path().join("second");
    let moved = dir.path().join("archive/first");
    std::fs::write(&first, "original").unwrap();
    std::fs::write(&second, "second").unwrap();
    let moves = vec![
        (first.clone(), moved.clone()),
        (second, dir.path().join("archive/second")),
    ];
    let mut count = 0;
    let error = move_session_files(&moves, |from, to| {
        count += 1;
        if count == 2 {
            std::fs::write(&first, "new file").unwrap();
            return Err(HostError {
                msg: "simulated failure".into(),
            });
        }
        move_file(from, to)
    })
    .unwrap_err();
    assert!(error.msg.contains("rollback failed"));
    assert_eq!(std::fs::read_to_string(first).unwrap(), "new file");
    assert_eq!(std::fs::read_to_string(moved).unwrap(), "original");
}

#[test]
fn archive_moves_files_and_custom_name_to_archive_tree() {
    let dir = tempdir().unwrap();
    let base = dir.path().join("sessions");
    let archive = dir.path().join("sessions-archive");
    let id = ThreadId::new();
    let day = base.join("2026").join("08").join("20");
    write_file(
        &day,
        &format!("{id}.jsonl"),
        &format!(
            r#"{{"type":"session_meta","session_id":"{id}","model":"m","started_at":"2026-08-20T00:00:00Z"}}"#
        ),
    );
    write_file(
        &day,
        &format!("{id}.1.jsonl"),
        &format!(
            r#"{{"type":"session_meta","session_id":"{id}","model":"m","started_at":"2026-08-20T00:00:00Z"}}"#
        ),
    );
    write_file(
        &day,
        "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee.jsonl",
        &format!(
            r#"{{"type":"session_meta","session_id":"{id}","model":"m","started_at":"2026-08-20T00:00:00Z"}}"#
        ),
    );
    std::fs::create_dir_all(base.join("_names")).unwrap();
    std::fs::write(base.join("_names").join(format!("{id}.name")), "归档名").unwrap();
    write_file(
        &day,
        "99999999-9999-9999-9999-999999999999.jsonl",
        OTHER_SESSION_META_LINE,
    );

    let moved = move_session_tree(&base, &archive, &id).unwrap();
    assert_eq!(moved, 4);
    assert!(!day.join(format!("{id}.jsonl")).exists());
    assert!(!base.join("_names").join(format!("{id}.name")).exists());
    assert!(
        archive
            .join("2026/08/20")
            .join(format!("{id}.jsonl"))
            .exists()
    );
    assert!(
        archive
            .join("2026/08/20")
            .join(format!("{id}.1.jsonl"))
            .exists()
    );
    assert!(
        archive
            .join("2026/08/20")
            .join("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee.jsonl")
            .exists()
    );
    assert_eq!(
        std::fs::read_to_string(archive.join("_names").join(format!("{id}.name"))).unwrap(),
        "归档名"
    );
    assert!(
        day.join("99999999-9999-9999-9999-999999999999.jsonl")
            .exists()
    );

    let mut listed = rollout_index::list_sessions(&archive).unwrap();
    assert_eq!(listed.len(), 1);
    refine_session_titles(&archive, &mut listed);
    assert_eq!(listed[0].title.as_deref(), Some("归档名"));
}

#[test]
fn archive_then_unarchive_round_trips_to_original_relative_paths() {
    let dir = tempdir().unwrap();
    let base = dir.path().join("sessions");
    let archive = dir.path().join("sessions-archive");
    let id = ThreadId::new();
    let day = base.join("2026").join("07").join("01");
    write_file(
        &day,
        &format!("{id}.jsonl"),
        &format!(
            r#"{{"type":"session_meta","session_id":"{id}","model":"m","started_at":"2026-07-01T00:00:00Z"}}"#
        ),
    );

    assert_eq!(move_session_tree(&base, &archive, &id).unwrap(), 1);
    assert_eq!(move_session_tree(&archive, &base, &id).unwrap(), 1);
    assert!(base.join("2026/07/01").join(format!("{id}.jsonl")).exists());
    assert!(
        !archive
            .join("2026/07/01")
            .join(format!("{id}.jsonl"))
            .exists()
    );
    assert_eq!(rollout_index::list_sessions(&archive).unwrap().len(), 0);
}

#[test]
fn archive_missing_session_is_noop() {
    let dir = tempdir().unwrap();
    let moved = move_session_tree(
        &dir.path().join("sessions"),
        &dir.path().join("sessions-archive"),
        &ThreadId::new(),
    )
    .unwrap();
    assert_eq!(moved, 0);
}

fn _unused_session_info_smoke() -> SessionInfo {
    SessionInfo {
        session_id: ThreadId::new(),
        model: "m".into(),
        started_at: chrono::Utc::now(),
        message_count: 0,
        title: None,
        input_tokens: 0,
        output_tokens: 0,
        total_tokens: 0,
        cost_usd: None,
        parent_session_id: None,
        workspace: None,
    }
}
