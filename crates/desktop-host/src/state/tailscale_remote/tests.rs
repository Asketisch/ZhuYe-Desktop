//! 双 `MinimalAgent` 回环 P2P 端到端集成测试：验证目录加载、文件读写、搜索、Git 与 WS 会话完整闭环。

use zhuye_protocol::{Op, Submission};

use crate::services::{connect, files, git, search, sessions, workspaces};
use crate::state::remote_target::TailscalePeerEndpoint;
use crate::state::{MinimalAgent, RemoteConfig};

#[tokio::test]
async fn dual_minimal_agent_p2p_roundtrip_over_loopback() {
    let fg_b = tempfile::tempdir().expect("host fg workspace");
    let shared_b = tempfile::tempdir().expect("host shared workspace");
    std::fs::create_dir_all(shared_b.path().join("src")).unwrap();
    std::fs::write(
        shared_b.path().join("src/main.rs"),
        "fn main() { println!(\"TAILSCALE_P2P_HELLO\"); }\n",
    )
    .unwrap();
    // 初始化 git 仓库以便验证远端 Git 状态同步
    let _ = std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(shared_b.path())
        .status();

    // 对端宿主机 B：启用工作区共享与远端写入
    let agent_b = MinimalAgent::new_empty_isolated();
    agent_b.set_workspace(fg_b.path().to_path_buf());
    agent_b.set_remote_config(RemoteConfig {
        auth_token: Some("mesh-secret".into()),
        share_workspaces: true,
        allow_remote_write: true,
        ..RemoteConfig::default()
    });
    let (port, stop_tx) = crate::tailscale_server::start_with_options(
        agent_b.clone(),
        0,
        Some("mesh-secret".into()),
        false,
    )
    .await
    .expect("start host server");

    // 本地客户端桌面端 A：注册对端 B 为 Tailscale 节点并挂载 shared_b 工作区
    let fg_a = tempfile::tempdir().expect("client fg workspace");
    let agent_a = MinimalAgent::new_empty_isolated();
    agent_a.set_workspace(fg_a.path().to_path_buf());

    let endpoint = TailscalePeerEndpoint {
        node_id: "node-mac-mini".to_string(),
        display_name: "mac-mini.tailnet.ts.net".to_string(),
        base_url: format!("http://127.0.0.1:{port}"),
        dns_name: "mac-mini.tailnet.ts.net".to_string(),
        owner_login: "alice@github".to_string(),
        auth_token: Some("mesh-secret".to_string()),
    };
    let shared_path = shared_b.path().display().to_string();

    // 1. 浏览对端目录树与验证身份端点
    let browse = connect::browse_tailscale_peer_dirs(&agent_a, &endpoint, Some(&shared_path))
        .await
        .expect("browse peer dirs");
    assert!(browse.dirs.iter().any(|d| d.name == "src"));

    // 2. 在桌面端 A 打开对端 B 的目录作为 Tailscale 远程工作区
    workspaces::set_tailscale_workspace(
        &agent_a,
        endpoint.clone(),
        shared_path.clone(),
        Some(true),
    )
    .await
    .expect("set_tailscale_workspace");
    assert!(agent_a.is_foreground_remote());
    assert_eq!(
        agent_a.foreground_remote_workspace(),
        Some(("ts:node-mac-mini".to_string(), shared_path.clone()))
    );

    // 3. 文件列出 / 读取 / 写入 / 搜索 / Git status 全部透明代理到对端 B
    let listing = files::list_dir_async(&agent_a, None, Some(2))
        .await
        .expect("remote list dir");
    assert!(listing.entries.iter().any(|e| e.name == "main.rs"));

    let read_res = files::read_file_async(&agent_a, "src/main.rs")
        .await
        .expect("remote read file");
    assert!(read_res.content.contains("TAILSCALE_P2P_HELLO"));

    files::write_file_async(
        &agent_a,
        "src/main.rs",
        "fn main() { println!(\"UPDATED_BY_PEER\"); }\n",
    )
    .await
    .expect("remote write file");
    assert!(
        std::fs::read_to_string(shared_b.path().join("src/main.rs"))
            .unwrap()
            .contains("UPDATED_BY_PEER")
    );

    let search_res = search::search_files_async(&agent_a, "UPDATED_BY_PEER", None, None, None)
        .await
        .expect("remote search files");
    assert!(!search_res.hits.is_empty());

    let git_st = git::git_status_async(&agent_a)
        .await
        .expect("remote git status");
    assert!(git_st.is_repo);

    // 4. 建立 WebSocket 会话并绑定前台，期间宿主机 B 前台工作区不受影响
    let sid = connect::remote_connect(&agent_a, "ts:node-mac-mini", &shared_path)
        .await
        .expect("tailscale remote_connect");
    connect::remote_bind(&agent_a, &sid)
        .await
        .expect("tailscale remote_bind");
    assert_eq!(agent_b.workspace(), fg_b.path());
    assert!(
        connect::list_remote_sessions(&agent_a)
            .await
            .iter()
            .any(|s| s.sid == sid && s.connected)
    );

    // 5. 发送 Shutdown 并清理
    crate::state::remote::submit_to_session(
        &agent_a,
        &sid,
        Submission::with_id("s-1", Op::Shutdown),
    )
    .await
    .expect("submit Shutdown over WS");
    let _ = sessions::unbind_foreground(&agent_a).await;
    connect::remote_disconnect(&agent_a, &sid)
        .await
        .expect("disconnect");

    let _ = stop_tx.send(true);
}
