//! `bootstrap_relay` 单元测试：验证平台解析、submodule 版本锁定回退与 `gh-proxy` 缓存复用。

use super::*;
use crate::domain::download_mirrors::MirrorMode;
use sha2::{Digest, Sha256};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[test]
fn not_found_detector_matches_common_posix_shells_only() {
    assert!(is_zhuye_not_found_error(
        "SSH/远端 serve 提前退出: sh: 1: exec: zhuye: not found"
    ));
    assert!(is_zhuye_not_found_error(
        "bash: line 1: zhuye: command not found"
    ));
    assert!(is_zhuye_not_found_error("zsh:1: command not found: zhuye"));
    assert!(is_zhuye_not_found_error(
        "远端同步失败(退出码 Some(127)): sh: 1: exec: zhuye: not found"
    ));
    assert!(!is_zhuye_not_found_error(
        "SSH/远端 serve 提前退出: Permission denied (publickey,password)."
    ));
    assert!(!is_zhuye_not_found_error(
        "远端 serve 报错: missing active model group"
    ));
}

#[test]
fn sha256sums_parser_selects_linux_targz_darwin_dmg_and_windows_zip() {
    let sums = "\
1111111111111111111111111111111111111111111111111111111111111111  zhuye-plugin-kms-0.1.0-aarch64-unknown-linux-gnu.tar.gz
2222222222222222222222222222222222222222222222222222222222222222  zhuye-0.1.27-aarch64-unknown-linux-gnu.tar.gz
3333333333333333333333333333333333333333333333333333333333333333  zhuye-0.1.27-arm64-apple-darwin.dmg
4444444444444444444444444444444444444444444444444444444444444444  zhuye-0.1.27-x86_64-pc-windows-msvc.zip
";
    let linux_arm = parse_remote_platform("Linux\naarch64\n").unwrap();
    let (f1, s1) = parse_cli_asset_from_sha256sums(sums, &linux_arm).unwrap();
    assert_eq!(f1, "zhuye-0.1.27-aarch64-unknown-linux-gnu.tar.gz");
    assert_eq!(
        s1,
        "2222222222222222222222222222222222222222222222222222222222222222"
    );

    let mac_arm = parse_remote_platform("Darwin\narm64\n").unwrap();
    let (f2, _) = parse_cli_asset_from_sha256sums(sums, &mac_arm).unwrap();
    assert_eq!(f2, "zhuye-0.1.27-arm64-apple-darwin.dmg");

    let win_x64 = parse_remote_platform("Windows_NT\nAMD64\n").unwrap();
    let (f3, s3) = parse_cli_asset_from_sha256sums(sums, &win_x64).unwrap();
    assert_eq!(f3, "zhuye-0.1.27-x86_64-pc-windows-msvc.zip");
    assert_eq!(
        s3,
        "4444444444444444444444444444444444444444444444444444444444444444"
    );
}

#[tokio::test]
async fn resolve_asset_prefers_pinned_submodule_tag_and_falls_back_to_latest() {
    let server = MockServer::start().await;
    let tag = upstream_submodule_tag();
    let ver = upstream_submodule_version();
    let pinned_asset = format!("zhuye-{ver}-x86_64-unknown-linux-gnu.tar.gz");
    let latest_asset = "zhuye-9.9.9-x86_64-unknown-linux-gnu.tar.gz";

    let gh_proxy_prefix = format!("{}/gh-proxy", server.uri());
    Mock::given(method("GET"))
        .and(path(format!(
            "/gh-proxy/https://github.com/Asketisch/ZhuYe/releases/download/{tag}/SHA256SUMS.txt"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  {pinned_asset}\n"
        )))
        .mount(&server)
        .await;

    let accel = DownloadAccelerationOptions {
        mode: MirrorMode::CustomOnly,
        custom_mirror: Some(gh_proxy_prefix.clone()),
    };
    let client = build_download_client().unwrap();
    let plat = CliTargetPlatform::linux("x86_64");
    let (asset, tag_opt, _) = resolve_remote_cli_asset_with_policy(
        &client,
        UPSTREAM_CLI_REPO,
        &plat,
        &accel,
        CliPinPolicy::SubmodulePinned,
    )
    .await
    .unwrap();
    assert_eq!(asset, pinned_asset);
    assert_eq!(tag_opt.as_deref(), Some(tag));

    // 当指定 tag 未发布（404）时，SubmodulePinned 自动回退到 latest。
    let server2 = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!(
            "/gh-proxy/https://github.com/Asketisch/ZhuYe/releases/download/{tag}/SHA256SUMS.txt"
        )))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server2)
        .await;
    Mock::given(method("GET"))
        .and(path(
            "/gh-proxy/https://github.com/Asketisch/ZhuYe/releases/latest/download/SHA256SUMS.txt",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb  {latest_asset}\n"
        )))
        .mount(&server2)
        .await;
    let accel2 = DownloadAccelerationOptions {
        mode: MirrorMode::CustomOnly,
        custom_mirror: Some(format!("{}/gh-proxy", server2.uri())),
    };
    let (asset2, tag2, _) = resolve_remote_cli_asset_with_policy(
        &client,
        UPSTREAM_CLI_REPO,
        &plat,
        &accel2,
        CliPinPolicy::SubmodulePinned,
    )
    .await
    .unwrap();
    assert_eq!(asset2, latest_asset);
    assert_eq!(tag2, None);
}

#[tokio::test]
async fn download_cli_asset_uses_mirror_verifies_sha256_and_hits_cache() {
    let work = tempfile::tempdir().unwrap();
    let pkg_dir = work.path().join("zhuye-0.1.27-aarch64-unknown-linux-gnu");
    std::fs::create_dir_all(&pkg_dir).unwrap();
    std::fs::write(pkg_dir.join("zhuye"), b"stub-zhuye-bin").unwrap();
    let archive = work.path().join("sample.tar.gz");
    let status = std::process::Command::new("tar")
        .args(["-czf"])
        .arg(&archive)
        .arg("-C")
        .arg(work.path())
        .arg("zhuye-0.1.27-aarch64-unknown-linux-gnu")
        .status()
        .unwrap();
    assert!(status.success());
    let bytes = std::fs::read(&archive).unwrap();
    let sha: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let asset = "zhuye-0.1.27-aarch64-unknown-linux-gnu.tar.gz";

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/SHA256SUMS.txt"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!("{sha}  {asset}\n")))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/{asset}")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes.clone()))
        .mount(&server)
        .await;

    let plat = parse_remote_platform("Linux\naarch64\n").unwrap();
    let cache = work.path().join("cache");
    let accel = DownloadAccelerationOptions {
        mode: MirrorMode::CustomOnly,
        custom_mirror: Some(server.uri()),
    };
    let (path1, _, is_dmg) =
        download_cli_asset_with_cache(UPSTREAM_CLI_REPO, &plat, &accel, &cache)
            .await
            .expect("relay download should pass");
    assert!(!is_dmg);
    assert_eq!(std::fs::read(&path1).unwrap(), bytes);

    // 第二次应直接命中已校验缓存
    let (_path2, mirror2, _) =
        download_cli_asset_with_cache(UPSTREAM_CLI_REPO, &plat, &accel, &cache)
            .await
            .expect("cache hit should pass");
    assert!(mirror2.contains("缓存"));
}
