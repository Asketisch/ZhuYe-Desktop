//! `remote_ext` 共享工作区隔离、会话归属校验、Worktree 边界与记录裁剪回归测试（S1/H2/H4/M4/M9）。

use std::collections::HashMap;

use zhuye_protocol::{RolloutRecord, ThreadId};

use super::hosted_pool::HostedSessionPool;
use super::hosted_pty::HostedPtyPool;
use super::local_http_git::resolve_allowed_worktree_base;
use super::local_http_rpc::{handle_local_http_rpc, require_workspace};
use super::workspace_scope::{
    cap_rollout_records_for_ipc, is_path_in_shared_roots, shared_workspace_roots,
    verify_session_workspace_access,
};
use crate::state::MinimalAgent;

#[tokio::test]
async fn unshared_paths_and_prefix_collisions_are_rejected_with_403() {
    let agent = MinimalAgent::new_empty_isolated();
    let tmp = tempfile::tempdir().unwrap();
    let shared_ws = tmp.path().join("app");
    let sibling_secret = tmp.path().join("app-secret");
    std::fs::create_dir_all(&shared_ws).unwrap();
    std::fs::create_dir_all(&sibling_secret).unwrap();
    std::fs::write(sibling_secret.join("key.txt"), "top-secret").unwrap();
    agent
        .inner
        .host_workspace
        .record_workspace_used(&shared_ws, true);

    // 1) 前缀碰撞路径（app-secret vs app）必须被组件边界拒绝。
    let roots = shared_workspace_roots(&agent);
    let canon_secret = std::fs::canonicalize(&sibling_secret).unwrap();
    assert!(!is_path_in_shared_roots(&canon_secret, &roots));
    let (st, _) = require_workspace(&agent, &sibling_secret.display().to_string(), false)
        .expect_err("prefix-colliding unshared path must be forbidden");
    assert_eq!(st, 403);

    // 2) /v1/fs/read、/v1/fs/browse、/v1/search、/v1/git/status 拒绝非共享目录。
    let read_body = serde_json::json!({
        "workspace": sibling_secret.display().to_string(),
        "path": "key.txt"
    })
    .to_string();
    let (st, _) = handle_local_http_rpc(
        &agent,
        "POST",
        "/v1/fs/read",
        &HashMap::new(),
        read_body.as_bytes(),
    )
    .await;
    assert_eq!(st, 403);

    let mut q = HashMap::new();
    q.insert("path".into(), sibling_secret.display().to_string());
    let (st, _) = handle_local_http_rpc(&agent, "GET", "/v1/fs/browse", &q, b"").await;
    assert_eq!(st, 403);

    // 3) 无 path 的 /v1/fs/browse 仅列共享根，不暴露 $HOME。
    let (st, body) =
        handle_local_http_rpc(&agent, "GET", "/v1/fs/browse", &HashMap::new(), b"").await;
    assert_eq!(st, 200);
    let val: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(val["currentDir"], "");
    assert!(val["parentDir"].is_null());
    let dirs = val["dirs"].as_array().unwrap();
    assert!(
        dirs.iter()
            .any(|d| d["path"].as_str() == Some(shared_ws.to_str().unwrap()))
    );
    assert!(
        !dirs
            .iter()
            .any(|d| d["path"].as_str() == Some(sibling_secret.to_str().unwrap()))
    );

    // 4) /v1/sessions?workspace=<unshared> 返回 403。
    let mut sq = HashMap::new();
    sq.insert("workspace".into(), sibling_secret.display().to_string());
    let (st, _) = handle_local_http_rpc(&agent, "GET", "/v1/sessions", &sq, b"").await;
    assert_eq!(st, 403);

    // 5) HostedPtyPool 与 HostedSessionPool 宿主侧均拒绝非共享 cwd。
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let pty_pool = HostedPtyPool::new();
    let pty_err = pty_pool
        .start(
            &agent,
            &tx,
            "pty-1".into(),
            &sibling_secret.display().to_string(),
            80,
            24,
        )
        .expect_err("PTY must reject unshared cwd");
    assert!(pty_err.contains("not in shared"));

    let sess_pool = HostedSessionPool::new();
    let open_err = sess_pool
        .open_stream(&agent, &tx, 99, &sibling_secret.display().to_string(), None)
        .await
        .expect_err("hosted session must reject unshared workspace");
    assert!(open_err.contains("not in shared"));

    // 6) 关闭 allow_remote_write 后宿主侧 PTY 拒绝启动。
    let mut ro = agent.remote_config();
    ro.allow_remote_write = false;
    let _ = agent.set_remote_config(ro);
    let ro_err = pty_pool
        .start(
            &agent,
            &tx,
            "pty-ro".into(),
            &shared_ws.display().to_string(),
            80,
            24,
        )
        .expect_err("PTY must reject when allow_remote_write=false");
    assert!(ro_err.contains("disabled"));
}

#[test]
fn session_workspace_verification_blocks_cross_workspace_and_unbound() {
    let tmp = tempfile::tempdir().unwrap();
    let ws_a = tmp.path().join("ws-a");
    let ws_b = tmp.path().join("ws-b");
    let ws_unshared = tmp.path().join("ws-unshared");
    for d in [&ws_a, &ws_b, &ws_unshared] {
        std::fs::create_dir_all(d).unwrap();
    }
    let roots = vec![
        std::fs::canonicalize(&ws_a).unwrap(),
        std::fs::canonicalize(&ws_b).unwrap(),
    ];

    assert_eq!(
        verify_session_workspace_access(&roots, Some(ws_a.to_str().unwrap()), Some(&ws_a)),
        Ok(())
    );
    assert_eq!(
        verify_session_workspace_access(&roots, Some(ws_a.to_str().unwrap()), Some(&ws_b))
            .unwrap_err()
            .0,
        403
    );
    assert_eq!(
        verify_session_workspace_access(&roots, Some(ws_unshared.to_str().unwrap()), None)
            .unwrap_err()
            .0,
        403
    );
    assert_eq!(
        verify_session_workspace_access(&roots, None, Some(&ws_a))
            .unwrap_err()
            .0,
        403
    );
}

#[test]
fn worktree_base_dir_allows_default_sibling_and_repo_but_rejects_escape() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    let outside = tmp.path().join("outside");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(&outside).unwrap();

    assert_eq!(resolve_allowed_worktree_base(&repo, None).unwrap(), None);
    let sibling = tmp.path().join("repo-worktrees").join("sub");
    assert!(resolve_allowed_worktree_base(&repo, Some(sibling.to_str().unwrap())).is_ok());
    assert!(resolve_allowed_worktree_base(&repo, Some("wt-local")).is_ok());
    assert_eq!(
        resolve_allowed_worktree_base(&repo, Some("../outside"))
            .unwrap_err()
            .0,
        403
    );
    assert_eq!(
        resolve_allowed_worktree_base(&repo, Some(outside.to_str().unwrap()))
            .unwrap_err()
            .0,
        403
    );
}

#[test]
fn cap_rollout_records_preserves_session_meta_and_truncates_by_count_and_bytes() {
    let sid = ThreadId::new();
    let mut records = vec![RolloutRecord::SessionMeta {
        parent_session_id: None,
        session_id: sid,
        model: "gpt-test".into(),
        started_at: chrono::Utc::now(),
        workspace: Some("/ws/demo".into()),
    }];
    for i in 0..10 {
        records.push(RolloutRecord::Message {
            turn_id: zhuye_protocol::TurnId::new(),
            role: zhuye_protocol::MessageRole::User,
            content: serde_json::json!([{
                "type": "text",
                "text": format!("msg-{i}-{}", "x".repeat(200)),
            }]),
        });
    }
    let (capped, truncated) = cap_rollout_records_for_ipc(records, 1200, 4);
    assert!(truncated);
    assert!(capped.len() <= 4);
    assert!(matches!(
        capped.first(),
        Some(RolloutRecord::SessionMeta { .. })
    ));
}

#[tokio::test]
async fn get_host_status_redacts_workspace_and_session_when_sharing_disabled() {
    let agent = MinimalAgent::new_empty_isolated();
    let tmp = tempfile::tempdir().unwrap();
    let ws = tmp.path().join("private-ws");
    std::fs::create_dir_all(&ws).unwrap();
    agent.set_workspace(ws.clone());
    let mut cfg = agent.remote_config();
    cfg.share_workspaces = false;
    let _ = agent.set_remote_config(cfg);

    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let resp = super::reverse_rpc::handle_reverse_request(
        &agent,
        &HostedSessionPool::new(),
        &HostedPtyPool::new(),
        &tx,
        zhuye_remote_ipc::HostReverseReq::GetHostStatus,
    )
    .await
    .expect("GetHostStatus should succeed");
    let zhuye_remote_ipc::HostReverseResp::Json(val) = resp else {
        panic!("expected Json response");
    };
    assert_eq!(val["workspace"], "");
    assert!(val["session_id"].is_null());
}

#[test]
fn list_sessions_matching_filters_shared_roots_and_paginates() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("sessions");
    let day = base.join("2026").join("12").join("24");
    let ws_a = tmp.path().join("ws-a");
    let ws_b = tmp.path().join("ws-b");
    let ws_c = tmp.path().join("ws-c");
    for d in [&day, &ws_a, &ws_b, &ws_c] {
        std::fs::create_dir_all(d).unwrap();
    }
    let write_sess = |ws: &std::path::Path, text: &str, secs_ago: i64| {
        let sid = ThreadId::new();
        let meta = RolloutRecord::SessionMeta {
            parent_session_id: None,
            session_id: sid,
            model: "gpt-test".into(),
            started_at: chrono::Utc::now() - chrono::Duration::seconds(secs_ago),
            workspace: Some(ws.display().to_string()),
        };
        let msg = RolloutRecord::Message {
            turn_id: zhuye_protocol::TurnId::new(),
            role: zhuye_protocol::MessageRole::User,
            content: serde_json::json!([{ "type": "text", "text": text }]),
        };
        std::fs::write(
            day.join(format!("{sid}.jsonl")),
            format!(
                "{}\n{}\n",
                serde_json::to_string(&meta).unwrap(),
                serde_json::to_string(&msg).unwrap()
            ),
        )
        .unwrap();
        sid
    };
    let sid_a = write_sess(&ws_a, "shared-a", 10);
    let _sid_c = write_sess(&ws_c, "secret-c", 5);
    let sid_b = write_sess(&ws_b, "shared-b", 20);
    let roots = vec![
        std::fs::canonicalize(&ws_a).unwrap(),
        std::fs::canonicalize(&ws_b).unwrap(),
    ];

    let page1 = crate::services::sessions::list_sessions_matching_in_base(
        &base,
        |s| super::workspace_scope::session_ws_in_shared_roots(s.workspace.as_deref(), &roots),
        Some(1),
        Some(0),
    )
    .unwrap();
    assert_eq!(page1.len(), 1);
    assert_eq!(page1[0].session_id, sid_a);

    let page2 = crate::services::sessions::list_sessions_matching_in_base(
        &base,
        |s| super::workspace_scope::session_ws_in_shared_roots(s.workspace.as_deref(), &roots),
        Some(5),
        Some(1),
    )
    .unwrap();
    assert_eq!(page2.len(), 1);
    assert_eq!(page2[0].session_id, sid_b);
}
