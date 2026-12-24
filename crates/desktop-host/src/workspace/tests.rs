//! `workspace` 实例级工作区与桌面偏好模块单元测试（无进程级锁，完全并行安全）。

use super::*;

#[test]
fn set_and_get_share_the_same_instance_workspace() {
    let agent = MinimalAgent::new_empty_isolated();
    let path = PathBuf::from("/tmp/zhuye-workspace-state-test");
    agent.set_workspace(path.clone());
    assert!(!agent.is_unassigned_workspace());
    assert_eq!(agent.workspace(), path);
}

#[test]
fn set_unassigned_clears_additional_dirs_and_marks_unassigned() {
    let agent = MinimalAgent::new_empty_isolated();
    agent.set_workspace(PathBuf::from("/tmp/zhuye-workspace-assigned-before-clear"));
    agent.set_additional_dirs(vec![PathBuf::from("/tmp/extra-dir")]);
    agent.set_unassigned_workspace();
    assert!(agent.is_unassigned_workspace());
    assert!(agent.additional_dirs().is_empty());
    let dir = agent.workspace();
    assert!(dir.is_dir());
    assert_eq!(
        dir.file_name().and_then(|n| n.to_str()),
        Some("scratch"),
        "无工作区运行目录应位于独立 scratch 子目录: {}",
        dir.display()
    );
}

#[test]
fn additional_dirs_roundtrip_and_reset_on_instance() {
    let agent = MinimalAgent::new_empty_isolated();
    agent.set_additional_dirs(vec![
        PathBuf::from("/tmp/extra-a"),
        PathBuf::from("/tmp/extra-b"),
    ]);
    assert_eq!(
        agent.additional_dirs(),
        vec![PathBuf::from("/tmp/extra-a"), PathBuf::from("/tmp/extra-b")]
    );
    agent.set_additional_dirs(vec![PathBuf::from("/tmp/extra-c")]);
    assert_eq!(agent.additional_dirs(), vec![PathBuf::from("/tmp/extra-c")]);
    agent.set_additional_dirs(Vec::new());
    assert!(agent.additional_dirs().is_empty());
}

#[test]
fn two_isolated_agents_do_not_clobber_workspace_or_active_agent() {
    let agent_a = MinimalAgent::new_empty_isolated();
    let agent_b = MinimalAgent::new_empty_isolated();
    let dir_a = tempfile::tempdir().unwrap();
    let dir_b = tempfile::tempdir().unwrap();

    agent_a.set_workspace(dir_a.path().to_path_buf());
    agent_a.set_additional_dirs(vec![PathBuf::from("/tmp/only-a")]);
    agent_a.set_active_agent("architect").unwrap();
    agent_a
        .inner
        .host_workspace
        .record_workspace_used(dir_a.path(), true);

    agent_b.set_workspace(dir_b.path().to_path_buf());
    agent_b.set_unassigned_workspace();
    agent_b.set_active_agent("reviewer").unwrap();

    assert_eq!(agent_a.workspace(), dir_a.path());
    assert!(!agent_a.is_unassigned_workspace());
    assert_eq!(
        agent_a.additional_dirs(),
        vec![PathBuf::from("/tmp/only-a")]
    );
    assert_eq!(agent_a.active_agent(), "architect");
    assert_eq!(
        agent_a.inner.host_workspace.list_history().unwrap()[0].path,
        dir_a.path().display().to_string()
    );

    assert!(agent_b.is_unassigned_workspace());
    assert!(agent_b.additional_dirs().is_empty());
    assert_eq!(agent_b.active_agent(), "reviewer");
}

#[test]
fn pick_last_used_prefers_recent_non_hidden_existing() {
    let dir = tempfile::tempdir().unwrap();
    let existing = dir.path().join("existing");
    std::fs::create_dir_all(&existing).unwrap();
    let missing = dir.path().join("zhuye-restore-missing-dir");
    let raw = serde_json::json!([
        { "path": existing, "label": "tmp", "last_used": 10, "session_count": 0, "hidden": false },
        { "path": existing, "label": "tmp-old", "last_used": 99, "session_count": 0, "hidden": true },
        { "path": missing, "label": "ghost", "last_used": 50, "session_count": 0, "hidden": false }
    ])
    .to_string();
    assert_eq!(history::pick_last_used(&raw), Some(existing));
}

#[test]
fn pick_last_used_all_hidden_or_broken_yields_none() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(history::pick_last_used("[]"), None);
    assert_eq!(history::pick_last_used("not json"), None);
    let raw = serde_json::json!([
        { "path": dir.path(), "label": "h", "last_used": 1, "session_count": 0, "hidden": true }
    ])
    .to_string();
    assert_eq!(history::pick_last_used(&raw), None);
}

#[test]
fn pick_last_used_missing_fields_default_to_zero_visible() {
    let dir = tempfile::tempdir().unwrap();
    let raw = serde_json::json!([
        { "path": dir.path(), "label": "bare" }
    ])
    .to_string();
    assert_eq!(
        history::pick_last_used(&raw),
        Some(dir.path().to_path_buf())
    );
}

#[test]
fn default_active_agent_matches_cli() {
    assert_eq!(desktop_prefs::DEFAULT_ACTIVE_AGENT, "default");
}

#[test]
fn write_failure_does_not_change_active_name() {
    let dir = tempfile::tempdir().unwrap();
    let mut active = "previous".to_string();
    assert!(desktop_prefs::persist_active_agent(dir.path(), "next", &mut active).is_err());
    assert_eq!(active, "previous");
}

#[test]
fn invalid_preferences_are_preserved_and_unknown_fields_survive_updates() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("desktop.json");
    let mut active = "previous".to_string();
    std::fs::write(&path, "broken").unwrap();
    assert!(desktop_prefs::persist_active_agent(&path, "next", &mut active).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "broken");
    assert_eq!(active, "previous");

    std::fs::write(
        &path,
        r#"{"active_agent":"previous","other_setting":{"enabled":true}}"#,
    )
    .unwrap();
    desktop_prefs::persist_active_agent(&path, "next", &mut active).unwrap();
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved["active_agent"], "next");
    assert_eq!(saved["other_setting"]["enabled"], true);
    assert_eq!(active, "next");
}

#[test]
fn set_active_agent_rejects_path_traversal() {
    let agent = MinimalAgent::new_empty_isolated();
    assert!(agent.set_active_agent("../etc").is_err());
    assert!(agent.set_active_agent("a/b").is_err());
    assert!(agent.set_active_agent("a\\b").is_err());
    assert!(agent.set_active_agent("").is_err());
}

#[test]
fn remote_workspace_history_persists_separately_and_never_auto_picks_on_local_boot() {
    let agent = MinimalAgent::new_empty_isolated();
    let local_dir = tempfile::tempdir().unwrap();
    let local_path = local_dir.path().join("Code");
    std::fs::create_dir_all(&local_path).unwrap();
    agent
        .inner
        .host_workspace
        .record_workspace_used(&local_path, true);

    agent
        .inner
        .host_workspace
        .record_remote_workspace_used("spark", "/home/spark-ai/Code/", true);
    agent
        .inner
        .host_workspace
        .record_remote_workspace_used("prod", "/home/spark-ai/Code", true);

    let list = agent.inner.host_workspace.list_history().unwrap();
    let remote_entries: Vec<_> = list.iter().filter(|w| w.remote_host.is_some()).collect();
    assert_eq!(remote_entries.len(), 2);
    assert!(
        remote_entries
            .iter()
            .any(|w| w.remote_host.as_deref() == Some("spark") && w.path == "/home/spark-ai/Code")
    );
    assert!(
        remote_entries
            .iter()
            .any(|w| w.remote_host.as_deref() == Some("prod") && w.path == "/home/spark-ai/Code")
    );
    assert!(
        history::pick_last_used(&serde_json::to_string(&list).unwrap())
            .is_some_and(|p| p == local_path),
        "pick_last_used 必须忽略远程历史记录"
    );

    agent
        .inner
        .host_workspace
        .hide_workspace_entry("/home/spark-ai/Code".into(), Some("spark".into()))
        .unwrap();
    let after_hide = agent.inner.host_workspace.list_history().unwrap();
    assert!(
        after_hide
            .iter()
            .find(|w| w.remote_host.as_deref() == Some("spark"))
            .is_some_and(|w| w.hidden)
    );
    assert!(
        after_hide
            .iter()
            .find(|w| w.remote_host.as_deref() == Some("prod"))
            .is_some_and(|w| !w.hidden)
    );
}

#[test]
fn empty_history_returns_empty_vec() {
    let agent = MinimalAgent::new_empty_isolated();
    let list = agent.inner.host_workspace.list_history().unwrap();
    assert!(
        list.is_empty(),
        "空工作区历史不得回落 $HOME/. 占位条目: {list:?}"
    );
}
