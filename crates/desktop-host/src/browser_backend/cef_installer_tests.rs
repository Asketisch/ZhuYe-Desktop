//! `cef_installer` 单元测试：防 zip-slip/软链逃逸、IPC 版本校验、`wiremock` 多源清单安装与离线导入。

use std::process::Command;

use sha2::{Digest, Sha256};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};
use zhuye_browser_ipc::IPC_PROTOCOL_VERSION;

use super::*;

fn make_bundle_tarball(work_dir: &Path, archive_name: &str) -> (PathBuf, String, u64) {
    let src = work_dir.join("pkg-src");
    #[cfg(target_os = "macos")]
    let (sidecar_rel, cef_rel) = (
        "ZhuyeBrowserHost.app/Contents/MacOS/zhuye-browser-host",
        "ZhuyeBrowserHost.app/Contents/Frameworks",
    );
    #[cfg(target_os = "windows")]
    let (sidecar_rel, cef_rel) = ("zhuye-browser-host.exe", ".");
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let (sidecar_rel, cef_rel) = ("zhuye-browser-host", ".");

    let sidecar = src.join(sidecar_rel);
    std::fs::create_dir_all(sidecar.parent().unwrap()).unwrap();
    std::fs::write(&sidecar, b"mock-sidecar-bin").unwrap();

    let cef_dir = if cef_rel == "." {
        src.clone()
    } else {
        src.join(cef_rel)
    };
    #[cfg(target_os = "macos")]
    {
        let fw = cef_dir.join("Chromium Embedded Framework.framework/Versions/A");
        std::fs::create_dir_all(&fw).unwrap();
        std::fs::write(fw.join("Chromium Embedded Framework"), b"mock-cef-fw").unwrap();
        std::os::unix::fs::symlink(
            "Versions/A/Chromium Embedded Framework",
            cef_dir.join("Chromium Embedded Framework.framework/Chromium Embedded Framework"),
        )
        .unwrap();
    }
    #[cfg(target_os = "windows")]
    std::fs::write(cef_dir.join("libcef.dll"), b"mock-cef").unwrap();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    std::fs::write(cef_dir.join("libcef.so"), b"mock-cef").unwrap();

    let meta = InstalledRuntimeMeta {
        release_version: "0.1.0".into(),
        cef_version: PINNED_CEF_VERSION.into(),
        ipc_protocol_version: IPC_PROTOCOL_VERSION,
        platform: current_platform_slug().unwrap().into(),
        source: "ci".into(),
        sidecar_rel_path: sidecar_rel.into(),
        cef_rel_path: cef_rel.into(),
        cef_osr: true,
    };
    write_installed_meta(&src, &meta).unwrap();

    let archive = work_dir.join(archive_name);
    let status = Command::new("tar")
        .arg("-czf")
        .arg(&archive)
        .arg("-C")
        .arg(&src)
        .arg(".")
        .status()
        .unwrap();
    assert!(status.success());

    let bytes = std::fs::read(&archive).unwrap();
    let sha: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    (archive, sha, bytes.len() as u64)
}

#[test]
fn unsafe_path_detection_blocks_traversal_and_absolute() {
    assert!(has_unsafe_path_component(Path::new("../etc/passwd")));
    assert!(has_unsafe_path_component(Path::new("foo/../../bar")));
    assert!(has_unsafe_path_component(Path::new("/etc/passwd")));
    assert!(!has_unsafe_path_component(Path::new(
        "ZhuyeBrowserHost.app/Contents/MacOS/zhuye-browser-host"
    )));
}

#[test]
fn symlink_escape_detection_allows_framework_links_but_blocks_escapes() {
    assert!(is_safe_symlink_target(
        Path::new("ZhuyeBrowserHost.app/Contents/Frameworks/CEF.framework/CEF"),
        Path::new("Versions/Current/CEF"),
    ));
    assert!(is_safe_symlink_target(
        Path::new("CEF.framework/Versions/Current"),
        Path::new("A"),
    ));
    assert!(!is_safe_symlink_target(
        Path::new("sub/link"),
        Path::new("../../etc/passwd"),
    ));
    assert!(!is_safe_symlink_target(
        Path::new("link"),
        Path::new("/etc/passwd"),
    ));
}

#[tokio::test]
async fn remote_install_with_failover_and_protocol_check_succeeds() {
    let server = MockServer::start().await;
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let (archive, sha, size_bytes) = make_bundle_tarball(&work, "runtime-bundle.tar.gz");
    let archive_bytes = std::fs::read(&archive).unwrap();
    let platform = current_platform_slug().unwrap();

    #[cfg(target_os = "macos")]
    let (sidecar_rel, cef_rel) = (
        "ZhuyeBrowserHost.app/Contents/MacOS/zhuye-browser-host",
        "ZhuyeBrowserHost.app/Contents/Frameworks",
    );
    #[cfg(target_os = "windows")]
    let (sidecar_rel, cef_rel) = ("zhuye-browser-host.exe", ".");
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let (sidecar_rel, cef_rel) = ("zhuye-browser-host", ".");

    let manifest = serde_json::json!({
        "schemaVersion": 1,
        "releaseVersion": "0.1.0",
        "cefVersion": PINNED_CEF_VERSION,
        "ipcProtocolVersion": IPC_PROTOCOL_VERSION,
        "platforms": {
            platform: {
                "filename": "runtime-bundle.tar.gz",
                "sha256": sha,
                "sizeBytes": size_bytes,
                "sidecarRelPath": sidecar_rel,
                "cefRelPath": cef_rel,
                "cefOsr": true
            }
        }
    });

    Mock::given(method("GET"))
        .and(path("/bad/browser-runtime-manifest.json"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/good/browser-runtime-manifest.json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(manifest))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/good/runtime-bundle.tar.gz"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(archive_bytes))
        .mount(&server)
        .await;

    let manifest_cands = vec![
        MirrorCandidate {
            label: "失效源".into(),
            url: format!("{}/bad/browser-runtime-manifest.json", server.uri()),
        },
        MirrorCandidate {
            label: "加速源".into(),
            url: format!("{}/good/browser-runtime-manifest.json", server.uri()),
        },
    ];
    let root = tmp.path().join("runtimes");
    let uri = server.uri();
    let (_current, ver, mirror) = install_from_remote_in_root(
        &root,
        &manifest_cands,
        |file| {
            vec![MirrorCandidate {
                label: "加速源".into(),
                url: format!("{uri}/good/{file}"),
            }]
        },
        None,
    )
    .await
    .expect("remote install should succeed");

    assert_eq!(ver, "0.1.0");
    assert_eq!(mirror, "加速源");
    assert!(discover_cef_runtime_dir_in(&root, None).is_some());
    assert!(discover_sidecar_executable_in(&root, None).is_some());
    let installed_meta = read_installed_meta(&root.join("current")).expect("meta exists");
    assert!(installed_meta.cef_osr);
}

#[tokio::test]
async fn rejects_incompatible_ipc_protocol_version() {
    let server = MockServer::start().await;
    let bad_manifest = serde_json::json!({
        "schemaVersion": 1,
        "releaseVersion": "9.9.9",
        "cefVersion": PINNED_CEF_VERSION,
        "ipcProtocolVersion": IPC_PROTOCOL_VERSION + 99,
        "platforms": {}
    });
    Mock::given(method("GET"))
        .and(path("/manifest.json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(bad_manifest))
        .mount(&server)
        .await;

    let tmp = tempfile::tempdir().unwrap();
    let err = install_from_remote_in_root(
        tmp.path(),
        &[MirrorCandidate {
            label: "源".into(),
            url: format!("{}/manifest.json", server.uri()),
        }],
        |_| vec![],
        None,
    )
    .await
    .unwrap_err();
    assert!(err.contains("IPC 协议版本不兼容"));
}

#[test]
fn offline_archive_install_succeeds() {
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let (archive, _, _) = make_bundle_tarball(&work, "offline.tar.gz");
    let root = tmp.path().join("runtimes");
    let current = install_from_archive_in_root(&root, &archive, None, "offline-archive")
        .expect("offline archive import should pass");
    assert!(current.exists());
    assert!(discover_cef_runtime_dir_in(&root, None).is_some());
}

#[tokio::test]
async fn candidate_tags_pick_latest_compatible_and_follow_release_tag_redirect() {
    let server = MockServer::start().await;
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let (archive, sha, size_bytes) = make_bundle_tarball(&work, "latest-bundle.tar.gz");
    let archive_bytes = std::fs::read(&archive).unwrap();
    let platform = current_platform_slug().unwrap();

    #[cfg(target_os = "macos")]
    let (sidecar_rel, cef_rel) = (
        "ZhuyeBrowserHost.app/Contents/MacOS/zhuye-browser-host",
        "ZhuyeBrowserHost.app/Contents/Frameworks",
    );
    #[cfg(target_os = "windows")]
    let (sidecar_rel, cef_rel) = ("zhuye-browser-host.exe", ".");
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let (sidecar_rel, cef_rel) = ("zhuye-browser-host", ".");

    let incompatible = serde_json::json!({
        "schemaVersion": 1,
        "releaseVersion": "9.0.0",
        "releaseTag": "browser-runtime-v9.0.0",
        "cefVersion": PINNED_CEF_VERSION,
        "ipcProtocolVersion": IPC_PROTOCOL_VERSION + 10,
        "platforms": {}
    });
    let latest_redirect = serde_json::json!({
        "schemaVersion": 1,
        "releaseVersion": "0.1.3",
        "releaseTag": "browser-runtime-v0.1.3",
        "cefVersion": PINNED_CEF_VERSION,
        "ipcProtocolVersion": IPC_PROTOCOL_VERSION,
        "platforms": {
            platform: {
                "filename": "latest-bundle.tar.gz",
                "sha256": sha,
                "sizeBytes": size_bytes,
                "sidecarRelPath": sidecar_rel,
                "cefRelPath": cef_rel,
                "cefOsr": true
            }
        }
    });

    Mock::given(method("GET"))
        .and(path(
            "/browser-runtime-v9.0.0/browser-runtime-manifest.json",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(incompatible))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(
            "/browser-runtime-latest/browser-runtime-manifest.json",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(latest_redirect))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/browser-runtime-v0.1.3/latest-bundle.tar.gz"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(archive_bytes))
        .mount(&server)
        .await;

    let uri = server.uri();
    let client = build_download_client().unwrap();
    let root = tmp.path().join("runtimes");
    let tags = vec![
        "browser-runtime-v9.0.0".to_string(),
        "browser-runtime-latest".to_string(),
    ];
    let (_cur, ver, mirror) = install_from_candidate_tags_in_root(
        &root,
        &client,
        "Asketisch/ZhuYe-Desktop",
        &tags,
        |tag| {
            vec![MirrorCandidate {
                label: "模拟源".into(),
                url: format!("{uri}/{tag}/browser-runtime-manifest.json"),
            }]
        },
        |asset_tag, file| {
            vec![MirrorCandidate {
                label: "模拟源".into(),
                url: format!("{uri}/{asset_tag}/{file}"),
            }]
        },
        None,
    )
    .await
    .expect("should skip incompatible v9 and follow releaseTag redirect");

    assert_eq!(ver, "0.1.3");
    assert_eq!(mirror, "模拟源");
    assert!(discover_cef_runtime_dir_in(&root, None).is_some());
}

#[tokio::test]
async fn priority_tags_fall_back_from_incompatible_latest_to_synced_app_tag() {
    use super::super::cef_download::resolve_latest_manifest_with_discovery;

    let server = MockServer::start().await;
    let incompatible = serde_json::json!({
        "schemaVersion": 1,
        "releaseVersion": "0.2.0",
        "releaseTag": "v0.2.0",
        "cefVersion": PINNED_CEF_VERSION,
        "ipcProtocolVersion": IPC_PROTOCOL_VERSION + 10,
        "platforms": {}
    });
    let app_synced = serde_json::json!({
        "schemaVersion": 1,
        "releaseVersion": "0.0.11",
        "releaseTag": "v0.0.11",
        "cefVersion": PINNED_CEF_VERSION,
        "ipcProtocolVersion": IPC_PROTOCOL_VERSION,
        "platforms": {}
    });

    Mock::given(method("GET"))
        .and(path(
            "/browser-runtime-latest/browser-runtime-manifest.json",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(incompatible))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v0.0.11/browser-runtime-manifest.json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(app_synced))
        .mount(&server)
        .await;

    let uri = server.uri();
    let client = build_download_client().unwrap();
    let (manifest, asset_tag, used) = resolve_latest_manifest_with_discovery(
        &client,
        "Asketisch/ZhuYe-Desktop",
        None,
        None,
        "v0.0.11",
        IPC_PROTOCOL_VERSION,
        |tag| {
            vec![MirrorCandidate {
                label: "模拟直连".into(),
                url: format!("{uri}/{tag}/browser-runtime-manifest.json"),
            }]
        },
    )
    .await
    .expect("should fall back from incompatible latest to synced v0.0.11");

    assert_eq!(manifest.release_version, "0.0.11");
    assert_eq!(asset_tag, "v0.0.11");
    assert_eq!(used, "模拟直连");
}
