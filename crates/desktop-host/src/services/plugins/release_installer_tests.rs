//! 官方 Release 插件下载安装、校验和与动态索引单元测试。

use super::*;
use sha2::{Digest, Sha256};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn make_valid_plugin_tar_gz(dir: &std::path::Path, name: &str) -> (Vec<u8>, String) {
    let src = dir.join(name);
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        src.join("plugin.toml"),
        format!("name = \"{name}\"\nversion = \"0.1.0\"\n"),
    )
    .unwrap();
    let archive = dir.join(format!("{name}.tar.gz"));
    let status = std::process::Command::new("tar")
        .arg("-czf")
        .arg(&archive)
        .arg("-C")
        .arg(dir)
        .arg(name)
        .status()
        .unwrap();
    assert!(status.success());
    let bytes = std::fs::read(&archive).unwrap();
    let sha: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    (bytes, sha)
}

#[tokio::test]
async fn download_and_install_release_plugin_verifies_sha256_and_enables() {
    let agent = MinimalAgent::new_empty_isolated();
    let work = tempfile::tempdir().unwrap();
    let (bytes, sha) = make_valid_plugin_tar_gz(work.path(), "kms");
    let asset = "zhuye-plugin-kms-0.1.0-aarch64-apple-darwin.tar.gz".to_string();
    let sums = format!("{sha}  {asset}\n");

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/{SHA256SUMS_FILENAME}")))
        .respond_with(ResponseTemplate::new(200).set_body_string(sums))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/{asset}")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes))
        .mount(&server)
        .await;

    let outcome = download_and_install_release_plugin(
        &agent,
        PluginInstallRequest {
            plugin_name: "kms".into(),
            version: Some("0.1.0".into()),
            release_tag: Some("kms-v0.1.0".into()),
            asset_name: Some(asset.clone()),
            expected_sha256: None,
            auto_enable: true,
            accel: DownloadAccelerationOptions {
                mode: crate::domain::download_mirrors::MirrorMode::CustomOnly,
                custom_mirror: Some(server.uri()),
            },
        },
        None,
    )
    .await
    .expect("release install should pass");

    assert_eq!(outcome.plugin_id, "kms@inline");
    assert_eq!(outcome.sha256, sha);
    assert!(outcome.enabled);

    let _ = crate::services::plugins::uninstall_plugin(
        &agent,
        "kms@inline",
        zhuye_plugin::PluginScope::User,
    )
    .await;
}

#[tokio::test]
async fn resolves_single_plugin_sha256_sidecar_when_sha256sums_absent() {
    let Some(host_triple) = current_plugin_target_triple() else {
        return;
    };
    let agent = MinimalAgent::new_empty_isolated();
    let work = tempfile::tempdir().unwrap();
    let (bytes, sha) = make_valid_plugin_tar_gz(work.path(), "shell");
    let asset = format!("zhuye-plugin-shell-0.1.0-{host_triple}.tar.gz");
    let sidecar = format!("{asset}.sha256");

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/{SHA256SUMS_FILENAME}")))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/{sidecar}")))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!("{sha}  {asset}\n")))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/{asset}")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes))
        .mount(&server)
        .await;

    let outcome = download_and_install_release_plugin(
        &agent,
        PluginInstallRequest {
            plugin_name: "shell".into(),
            version: Some("0.1.0".into()),
            release_tag: Some("shell-v0.1.0".into()),
            asset_name: Some(asset.clone()),
            expected_sha256: None,
            auto_enable: false,
            accel: DownloadAccelerationOptions {
                mode: crate::domain::download_mirrors::MirrorMode::CustomOnly,
                custom_mirror: Some(server.uri()),
            },
        },
        None,
    )
    .await
    .expect("single-plugin .sha256 sidecar install should pass");

    assert_eq!(outcome.plugin_id, "shell@inline");
    assert_eq!(outcome.sha256, sha);
    assert!(!outcome.enabled);

    let _ = crate::services::plugins::uninstall_plugin(
        &agent,
        "shell@inline",
        zhuye_plugin::PluginScope::User,
    )
    .await;
}

#[tokio::test]
async fn installs_dynamically_discovered_plugin_from_remote_index() {
    let Some(host_triple) = current_plugin_target_triple() else {
        return;
    };
    let agent = MinimalAgent::new_empty_isolated();
    let work = tempfile::tempdir().unwrap();
    let (bytes, sha) = make_valid_plugin_tar_gz(work.path(), "dynamic-ext");
    let ext = if host_triple.contains("windows") {
        "zip"
    } else {
        "tar.gz"
    };
    let asset = format!("zhuye-plugin-dynamic-ext-0.2.0-{host_triple}.{ext}");
    let index_json = format!(
        r#"{{
            "schema_version": 1,
            "repo": "Asketisch/ZhuYe-Plugins",
            "catalog_release_tag": "catalog",
            "plugins": [{{
                "dir": "dynamic-ext",
                "name": "dynamic-ext",
                "version": "0.2.0",
                "kind": "binary-release",
                "hosts": ["desktop"],
                "short_zh": "动态插件",
                "release_tag": "dynamic-ext-v0.2.0",
                "targets": ["{host_triple}"],
                "has_zip": true
            }}]
        }}"#
    );
    let idx_sha: String = Sha256::digest(index_json.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let sums = format!("{idx_sha}  plugins-index.json\n{sha}  {asset}\n");

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/plugins-index.json"))
        .respond_with(ResponseTemplate::new(200).set_body_string(index_json))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/{SHA256SUMS_FILENAME}")))
        .respond_with(ResponseTemplate::new(200).set_body_string(sums))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/{asset}")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes))
        .mount(&server)
        .await;

    let outcome = download_and_install_release_plugin(
        &agent,
        PluginInstallRequest {
            plugin_name: "dynamic-ext".into(),
            version: None,
            release_tag: None,
            asset_name: None,
            expected_sha256: None,
            auto_enable: true,
            accel: DownloadAccelerationOptions {
                mode: crate::domain::download_mirrors::MirrorMode::CustomOnly,
                custom_mirror: Some(server.uri()),
            },
        },
        None,
    )
    .await
    .expect("dynamic plugin from plugins-index.json should install");

    assert_eq!(outcome.plugin_id, "dynamic-ext@inline");
    let _ = crate::services::plugins::uninstall_plugin(
        &agent,
        "dynamic-ext@inline",
        zhuye_plugin::PluginScope::User,
    )
    .await;
}

#[tokio::test]
async fn rejects_mismatched_caller_sha_and_unlisted_plugin_bypass() {
    let agent = MinimalAgent::new_empty_isolated();
    let work = tempfile::tempdir().unwrap();
    let (bytes, sha) = make_valid_plugin_tar_gz(work.path(), "kms");
    let asset = "zhuye-plugin-kms-0.1.0-aarch64-apple-darwin.tar.gz".to_string();
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/{SHA256SUMS_FILENAME}")))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!("{sha}  {asset}\n")))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/{asset}")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes))
        .mount(&server)
        .await;
    let accel = DownloadAccelerationOptions {
        mode: crate::domain::download_mirrors::MirrorMode::CustomOnly,
        custom_mirror: Some(server.uri()),
    };

    // 1) 传入伪造 expected_sha256 不得跳过 SHA256SUMS.txt 核验。
    let err = download_and_install_release_plugin(
        &agent,
        PluginInstallRequest {
            plugin_name: "kms".into(),
            version: Some("0.1.0".into()),
            release_tag: Some("kms-v0.1.0".into()),
            asset_name: Some(asset),
            expected_sha256: Some("f".repeat(64)),
            auto_enable: false,
            accel: accel.clone(),
        },
        None,
    )
    .await
    .expect_err("caller sha mismatch must be rejected");
    assert!(err.msg.contains("不一致"), "got: {}", err.msg);

    // 2) 未开启 ZHUYE_ALLOW_UNSIGNED_INDEX 时，未知插件不得借 release_tag+asset_name 绕过 catalog。
    let err = download_and_install_release_plugin(
        &agent,
        PluginInstallRequest {
            plugin_name: "unlisted-evil".into(),
            version: Some("0.1.0".into()),
            release_tag: Some("evil-v0.1.0".into()),
            asset_name: Some(
                "zhuye-plugin-unlisted-evil-0.1.0-x86_64-unknown-linux-gnu.tar.gz".into(),
            ),
            expected_sha256: None,
            auto_enable: false,
            accel,
        },
        None,
    )
    .await
    .expect_err("unlisted plugin bypass must be rejected");
    assert!(err.msg.contains("未知官方发布插件"), "got: {}", err.msg);
}
