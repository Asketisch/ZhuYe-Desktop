//! `remote_ext` 集成单元与门禁测试：验证默认未启用零端口、启用后 P2P/SSH 反向代理与空格路径保留。

use super::*;
use crate::state::MinimalAgent;

#[tokio::test]
async fn disabled_extension_stays_zero_port_and_refuses_sidecar_calls() {
    let agent = MinimalAgent::new_empty_isolated();
    assert!(!is_remote_extension_enabled(&agent));
    assert!(!is_remote_extension_ready(&agent));
    assert_eq!(status_server_port(&agent), None);

    let err = call_sidecar(&agent, SidecarRequest::TailscaleDetect)
        .await
        .expect_err("uninstalled/disabled extension must refuse sidecar calls");
    assert!(err.msg.contains("Remote Connect"));
}

#[tokio::test]
async fn shared_local_workspaces_filters_missing_dirs_and_preserves_spaced_paths() {
    let agent = MinimalAgent::new_empty_isolated();
    let root = tempfile::tempdir().unwrap();
    let spaced_dir = root.path().join("project with trailing ");
    std::fs::create_dir_all(&spaced_dir).unwrap();
    let deleted_dir = root.path().join("ghost-deleted-dir");

    agent
        .inner
        .host_workspace
        .record_workspace_used(&spaced_dir, true);
    agent
        .inner
        .host_workspace
        .record_workspace_used(&deleted_dir, true);

    let shared = local_http_rpc::collect_shared_local_workspaces(&agent);
    assert!(
        shared
            .iter()
            .any(|e| std::path::Path::new(&e.path) == spaced_dir.as_path()),
        "真实存在的含空格路径目录应暴露给同账户对端"
    );
    assert!(
        !shared
            .iter()
            .any(|e| std::path::Path::new(&e.path) == deleted_dir.as_path()),
        "已删除或不存在的目录禁止广告给对端"
    );

    let resolved = local_http_rpc::resolve_exact_existing_dir(&spaced_dir.display().to_string())
        .expect("应原样解析含合法尾空格的真实目录");
    assert_eq!(std::fs::canonicalize(&spaced_dir).unwrap(), resolved);
}
