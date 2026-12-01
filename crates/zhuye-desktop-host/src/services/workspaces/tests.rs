//! `services/workspaces` 单元测试 —— 历史持久化 / hidden 语义 / 变体匹配 / 占位清理。

use super::*;

fn entry(path: &str, last_used: u64) -> WorkspaceInfo {
    WorkspaceInfo {
        path: path.into(),
        label: path.rsplit('/').next().unwrap_or(path).into(),
        last_used,
        session_count: 0,
        hidden: false,
    }
}

#[test]
fn upsert_dedupes_refreshes_and_orders() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("workspaces.json");
    upsert_history(&file, entry("/tmp/a", 10), false).unwrap();
    upsert_history(&file, entry("/tmp/b", 20), false).unwrap();
    upsert_history(&file, entry("/tmp/a", 30), false).unwrap();

    let list = read_history(&file).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].path, "/tmp/a");
    assert_eq!(list[0].last_used, 30);
    assert_eq!(list[1].path, "/tmp/b");
}

#[test]
fn upsert_preserves_session_count_of_known_path() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("workspaces.json");
    upsert_history(&file, entry("/tmp/a", 10), false).unwrap();
    let mut list = read_history(&file).unwrap();
    list[0].session_count = 7;
    std::fs::write(&file, serde_json::to_string(&list).unwrap()).unwrap();

    upsert_history(&file, entry("/tmp/a", 20), false).unwrap();
    let list = read_history(&file).unwrap();
    assert_eq!(list[0].session_count, 7, "known path keeps its count");
}

#[test]
fn upsert_keeps_hidden_without_explicit_unhide() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("workspaces.json");
    upsert_history(&file, entry("/tmp/a", 10), false).unwrap();
    let mut list = read_history(&file).unwrap();
    list[0].hidden = true;
    std::fs::write(&file, serde_json::to_string(&list).unwrap()).unwrap();

    upsert_history(&file, entry("/tmp/a", 20), false).unwrap();
    assert!(
        read_history(&file).unwrap()[0].hidden,
        "incidental switch must not revive"
    );

    upsert_history(&file, entry("/tmp/a", 30), true).unwrap();
    assert!(
        !read_history(&file).unwrap()[0].hidden,
        "explicit unhide restores"
    );
}

#[test]
fn hide_workspace_variants_matches_canonical_equivalents() {
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let canonical = proj.canonicalize().unwrap();
    let variant = proj.join("..").join("proj");
    assert_ne!(
        canonical.display().to_string(),
        variant.display().to_string(),
        "前置：带 .. 分量的路径应与 canonical 形态不同"
    );

    let mut list = vec![entry(&canonical.display().to_string(), 10)];
    assert!(hide_workspace_variants(
        &mut list,
        &variant.display().to_string()
    ));
    assert!(list[0].hidden, "variant of same dir must be hidden");
}

#[test]
fn hide_workspace_variants_no_match_returns_false() {
    let mut list = vec![entry("/tmp/a", 10)];
    assert!(!hide_workspace_variants(&mut list, "/tmp/elsewhere"));
    assert!(!list[0].hidden);
}

#[test]
fn placeholder_workspace_paths_are_recognized() {
    for p in ["", ".", "/", "//", "/.", " . "] {
        assert!(
            is_placeholder_workspace_path(p),
            "{p:?} should be placeholder"
        );
    }
    assert!(!is_placeholder_workspace_path("/tmp/proj"));
    assert!(!is_placeholder_workspace_path("/tmp/proj/"));
}

#[test]
fn upsert_caps_history_length() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("workspaces.json");
    for i in 0..(WORKSPACE_HISTORY_CAP + 5) {
        upsert_history(&file, entry(&format!("/tmp/w{i}"), i as u64), false).unwrap();
    }
    assert_eq!(read_history(&file).unwrap().len(), WORKSPACE_HISTORY_CAP);
}

#[test]
fn corrupt_history_is_reported_and_not_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    assert!(
        read_history(&dir.path().join("none.json"))
            .unwrap()
            .is_empty()
    );
    let file = dir.path().join("workspaces.json");
    std::fs::write(&file, "not json").unwrap();
    assert!(read_history(&file).is_err());
    assert!(upsert_history(&file, entry("/tmp/a", 10), false).is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "not json");
}

#[cfg(unix)]
#[test]
fn history_update_preserves_symlink_and_respects_read_only_file() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("history.json");
    let link = dir.path().join("workspaces.json");
    std::fs::write(&target, "[]").unwrap();
    symlink(&target, &link).unwrap();
    upsert_history(&link, entry("/tmp/a", 10), false).unwrap();
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(read_history(&target).unwrap()[0].path, "/tmp/a");
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o444)).unwrap();
    assert!(upsert_history(&link, entry("/tmp/b", 20), false).is_err());
    assert_eq!(read_history(&target).unwrap().len(), 1);
}
