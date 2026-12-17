//! `services/workspaces` 单元测试 —— 历史持久化 / hidden 语义 / 变体匹配 / 占位清理。

use super::*;

fn entry(path: &str, last_used: u64) -> WorkspaceInfo {
    WorkspaceInfo {
        path: path.into(),
        label: path.rsplit('/').next().unwrap_or(path).into(),
        last_used,
        session_count: 0,
        hidden: false,
        remote_host: None,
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

#[test]
fn register_imported_workspaces_adds_existing_and_unhides_variants_without_stealing_top() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("workspaces.json");
    let active_ws = dir.path().join("active-proj");
    let hidden_ws = dir.path().join("hidden-proj");
    let new_ws = dir.path().join("new-imported-proj");
    let missing_ws = dir.path().join("missing-on-disk");
    std::fs::create_dir_all(&active_ws).unwrap();
    std::fs::create_dir_all(&hidden_ws).unwrap();
    std::fs::create_dir_all(&new_ws).unwrap();

    upsert_history(
        &file,
        WorkspaceInfo {
            path: active_ws.display().to_string(),
            label: "active-proj".into(),
            last_used: 5_000,
            session_count: 2,
            hidden: false,
            remote_host: None,
        },
        false,
    )
    .unwrap();
    upsert_history(
        &file,
        WorkspaceInfo {
            path: hidden_ws.display().to_string(),
            label: "hidden-proj".into(),
            last_used: 1_000,
            session_count: 1,
            hidden: true,
            remote_host: None,
        },
        false,
    )
    .unwrap();

    let hidden_variant = hidden_ws.join("..").join("hidden-proj");
    let changed = register_imported_workspaces_in(
        &file,
        &[
            "".into(),
            ".".into(),
            "/".into(),
            hidden_variant.display().to_string(),
            new_ws.display().to_string(),
            missing_ws.display().to_string(),
        ],
    )
    .unwrap();
    assert_eq!(
        changed, 2,
        "应恢复 1 个隐藏工作区并新增 1 个真实存在的工作区"
    );

    let list = read_history(&file).unwrap();
    assert_eq!(
        list[0].path,
        active_ws.display().to_string(),
        "已有活跃工作区必须保留置顶顺位"
    );
    let restored = list
        .iter()
        .find(|w| w.path == hidden_ws.display().to_string())
        .expect("原隐藏工作区应保留并恢复可见");
    assert!(!restored.hidden);
    let added = list
        .iter()
        .find(|w| w.path == new_ws.display().to_string())
        .expect("新增真实目录应写入 workspaces.json");
    assert!(!added.hidden);
    assert!(
        list.iter()
            .all(|w| w.path != missing_ws.display().to_string()),
        "磁盘上不存在且历史里未出现过的路径不应写进可选工作区列表"
    );
}

#[tokio::test]
async fn set_remote_workspace_skips_local_check_and_unbind_preserves_target_ws() {
    let agent = crate::state::MinimalAgent::new_empty_isolated();
    crate::remote_ext::stage_dev_extension_for_test(&agent);
    let alias = format!(
        "ws-remote-unit-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    );
    crate::services::connect::save_remote_host(
        &agent,
        alias.clone(),
        "10.0.0.42".into(),
        Some(22),
        None,
    )
    .await
    .expect("save remote host");

    let missing_host = set_remote_workspace(
        &agent,
        "nonexistent-ssh-host".into(),
        "/home/spark-ai/Code".into(),
        Some(true),
    )
    .await
    .unwrap_err();
    assert!(missing_host.msg.contains("远程主机不存在"));

    set_remote_workspace(
        &agent,
        alias.clone(),
        "/home/spark-ai/Code/".into(),
        Some(true),
    )
    .await
    .expect("远程目录不应走本机 exists() 校验");

    assert!(agent.is_foreground_remote());
    assert!(agent.foreground_remote_session().is_none());
    assert_eq!(
        agent.foreground_remote_workspace(),
        Some((alias.clone(), "/home/spark-ai/Code".to_string()))
    );

    let list = list_workspaces(&agent).expect("list_workspaces");
    assert!(
        list.iter()
            .any(|w| w.remote_host.as_deref() == Some(alias.as_str())
                && w.path == "/home/spark-ai/Code"
                && !w.hidden)
    );

    // 切到本地目录后再切回，或触发 clear_workspace，必须清掉远程标记且不影响远程历史记录
    let local_dir = tempfile::tempdir().unwrap();
    set_workspace(
        &agent,
        local_dir.path().to_string_lossy().into_owned(),
        Some(true),
    )
    .await
    .expect("switch to local");
    assert!(!agent.is_foreground_remote());
    assert!(agent.foreground_remote_workspace().is_none());

    remove_workspace_entry(&agent, "/home/spark-ai/Code".into(), Some(alias.clone()))
        .expect("hide remote entry");
    let after = list_workspaces(&agent).expect("list after hide");
    assert!(
        after
            .iter()
            .find(|w| w.remote_host.as_deref() == Some(alias.as_str()))
            .is_some_and(|w| w.hidden)
    );
    let _ = crate::services::connect::remove_remote_host(&agent, &alias).await;
}
