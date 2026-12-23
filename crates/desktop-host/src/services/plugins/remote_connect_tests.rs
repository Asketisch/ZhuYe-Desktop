//! `remote-connect` 可选扩展下载校验、本地安装包构建、配置双向同步与 Sidecar 门控单测。

use std::fs;
use std::path::Path;

use sha2::{Digest, Sha256};
use tempfile::TempDir;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};
use zhuye_plugin::PluginScope;
use zhuye_remote_ipc::TailscaleTrustMode;

use super::remote_connect::{
    download_and_install_remote_connect, install_remote_connect_local, remote_connect_status,
    validate_remote_connect_user_config,
};
use super::{save_plugin_config, toggle_plugin, uninstall_plugin};
use crate::domain::download_mirrors::{
    DownloadAccelerationOptions, MirrorMode, current_plugin_target_triple,
};
use crate::state::MinimalAgent;

fn bin_name(base: &str) -> String {
    if cfg!(windows) {
        format!("{base}.exe")
    } else {
        base.to_string()
    }
}

fn write_fake_sidecar(path: &Path) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, b"#!/bin/sh\nexit 0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

fn make_remote_connect_archive(dir: &Path, triple: &str) -> (String, Vec<u8>, String) {
    let stage = dir.join("remote-connect");
    fs::create_dir_all(stage.join("bin").join(triple)).unwrap();
    fs::create_dir_all(stage.join("commands")).unwrap();
    fs::create_dir_all(stage.join("skills/remote-connect")).unwrap();
    fs::write(
        stage.join("plugin.toml"),
        include_str!("../../../../../plugins/remote-connect/plugin.toml"),
    )
    .unwrap();
    fs::write(
        stage.join(".mcp.json"),
        include_str!("../../../../../plugins/remote-connect/.mcp.json"),
    )
    .unwrap();
    fs::write(
        stage.join("commands/tailscale.md"),
        include_str!("../../../../../plugins/remote-connect/commands/tailscale.md"),
    )
    .unwrap();
    fs::write(
        stage.join("commands/remote.md"),
        include_str!("../../../../../plugins/remote-connect/commands/remote.md"),
    )
    .unwrap();
    fs::write(
        stage.join("skills/remote-connect/SKILL.md"),
        include_str!("../../../../../plugins/remote-connect/skills/remote-connect/SKILL.md"),
    )
    .unwrap();
    write_fake_sidecar(
        &stage
            .join("bin")
            .join(triple)
            .join(bin_name("zhuye-remote-host")),
    );

    let asset = format!("zhuye-plugin-remote-connect-0.1.2-{triple}.tar.gz");
    let archive = dir.join(&asset);
    let status = std::process::Command::new("tar")
        .arg("-czf")
        .arg(&archive)
        .arg("-C")
        .arg(dir)
        .arg("remote-connect")
        .status()
        .unwrap();
    assert!(status.success());
    let bytes = fs::read(&archive).unwrap();
    let sha: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    (asset, bytes, sha)
}

#[test]
fn validate_remote_connect_user_config_checks_port_and_trust_mode() {
    assert!(
        validate_remote_connect_user_config(&serde_json::json!({ "listen_port": 80 })).is_err()
    );
    assert!(
        validate_remote_connect_user_config(&serde_json::json!({ "trust_mode": "invalid" }))
            .is_err()
    );
    let ok = validate_remote_connect_user_config(&serde_json::json!({
        "listen_port": 4732,
        "trust_mode": "token_only",
        "manual_peers": " 100.107.6.115:4732 "
    }))
    .unwrap();
    assert_eq!(ok["trust_mode"], "token-only");
    assert_eq!(ok["manual_peers"], "100.107.6.115:4732");
}

static REMOTE_PLUGIN_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[tokio::test]
async fn release_download_and_config_sync_roundtrip() {
    let _serial = REMOTE_PLUGIN_TEST_LOCK.lock().await;
    let Some(triple) = current_plugin_target_triple() else {
        return;
    };
    let agent = MinimalAgent::new_empty_isolated();
    let tmp = TempDir::new().unwrap();
    let (asset, bytes, sha) = make_remote_connect_archive(tmp.path(), triple);

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/SHA256SUMS.txt"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!("{sha}  {asset}\n")))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/{asset}")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes))
        .mount(&server)
        .await;

    let outcome = download_and_install_remote_connect(
        &agent,
        Some("0.1.2".into()),
        Some("v0.1.2".into()),
        Some(asset),
        None,
        true,
        Some(DownloadAccelerationOptions {
            mode: MirrorMode::CustomOnly,
            custom_mirror: Some(server.uri()),
        }),
        None,
    )
    .await
    .expect("remote-connect release download should succeed");
    assert_eq!(outcome.plugin_id, "remote-connect@inline");
    assert_eq!(outcome.sha256, sha);
    assert!(outcome.enabled);

    save_plugin_config(
        &agent,
        "remote-connect@inline".into(),
        serde_json::json!({
            "share_workspaces": false,
            "listen_port": 4899,
            "trust_mode": "token-only",
            "manual_peers": "100.107.6.115:4899"
        }),
    )
    .await
    .expect("save remote-connect user_config");

    let rcfg = agent.remote_config();
    assert!(!rcfg.share_workspaces);
    assert_eq!(rcfg.port, 4899);
    assert_eq!(rcfg.trust_mode, TailscaleTrustMode::TokenOnly);
    assert_eq!(rcfg.manual_peers, "100.107.6.115:4899");

    toggle_plugin(&agent, "remote-connect@inline".into(), false)
        .await
        .expect("disable remote-connect");
    let snap = remote_connect_status(&agent).await;
    assert!(!snap.enabled);

    uninstall_plugin(&agent, "remote-connect@inline", PluginScope::User)
        .await
        .expect("uninstall remote-connect");
}

#[tokio::test]
async fn local_binary_install_stages_plugin_and_enables() {
    let _serial = REMOTE_PLUGIN_TEST_LOCK.lock().await;
    let agent = MinimalAgent::new_empty_isolated();
    let tmp = TempDir::new().unwrap();
    let bin = tmp.path().join(bin_name("zhuye-remote-host"));
    write_fake_sidecar(&bin);

    let id = install_remote_connect_local(&agent, Some(&bin), true)
        .await
        .expect("local binary install should succeed");
    assert_eq!(id, "remote-connect@inline");
    let snap = remote_connect_status(&agent).await;
    assert!(snap.installed_id.as_deref() == Some("remote-connect@inline"));
    assert!(snap.enabled);

    uninstall_plugin(&agent, &id, PluginScope::User)
        .await
        .expect("uninstall remote-connect");
}

#[tokio::test]
async fn default_latest_rejects_unpublished_version_and_mismatched_caller_sha() {
    let Some(triple) = current_plugin_target_triple() else {
        return;
    };
    let agent = MinimalAgent::new_empty_isolated();
    let tmp = TempDir::new().unwrap();
    let (asset_012, bytes, sha) = make_remote_connect_archive(tmp.path(), triple);
    let ext = if triple.contains("windows") {
        "zip"
    } else {
        "tar.gz"
    };
    let old_asset = format!("zhuye-plugin-remote-connect-0.1.4-{triple}.{ext}");

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/SHA256SUMS.txt"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(format!("{sha}  {old_asset}\n{sha}  {asset_012}\n")),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/{asset_012}")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes))
        .mount(&server)
        .await;

    let accel = Some(DownloadAccelerationOptions {
        mode: MirrorMode::CustomOnly,
        custom_mirror: Some(server.uri()),
    });

    // H3：默认传全 None（追踪 latest），当清单仅含 0.1.4 而桌面版本为 0.1.5 时应明确提示尚未发布。
    let err = download_and_install_remote_connect(
        &agent,
        None,
        None,
        None,
        None,
        false,
        accel.clone(),
        None,
    )
    .await
    .expect_err("unpublished desktop version must fail closed with clear message");
    assert!(
        err.msg.contains("尚未在") && err.msg.contains("v0.1.4"),
        "got: {}",
        err.msg
    );

    // M10：即使调用方传入 64 位合法 hex 摘要，与官方清单不一致时也必须拒绝安装。
    let err = download_and_install_remote_connect(
        &agent,
        Some("0.1.2".into()),
        Some("v0.1.2".into()),
        Some(asset_012),
        Some("0".repeat(64)),
        false,
        accel,
        None,
    )
    .await
    .expect_err("mismatched caller sha256 must fail closed");
    assert!(err.msg.contains("不一致"), "got: {}", err.msg);
}
