//! `runtime_manifest` 单元测试：平台映射校验、多路加速候选排序、元数据与 Bundle 路径发现。

use super::*;

#[test]
fn macos_aarch64_maps_to_macosarm64_without_x() {
    let art = current_platform_artifact(PINNED_CEF_VERSION).expect("supported platform");
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    assert_eq!(art.cef_platform, "macosarm64");
    assert!(art.archive_name.contains("cef_binary_"));
    assert_eq!(
        resolve_download_url(&art, Some("https://mirror.example.com/cef/")),
        format!("https://mirror.example.com/cef/{}", art.archive_name)
    );
}

#[test]
fn resolve_candidate_urls_prioritizes_custom_and_builtin_proxies() {
    let gh = github_release_asset_url(
        "Asketisch/ZhuYe-Desktop",
        "browser-runtime-v0.1.0",
        "browser-runtime-manifest.json",
    );
    let cands = resolve_candidate_urls(
        &gh,
        RUNTIME_MANIFEST_FILENAME,
        Some("https://cdn.example.com/zhuye-cef/"),
    );
    assert_eq!(cands[0].label, "自定义镜像");
    assert_eq!(
        cands[0].url,
        "https://cdn.example.com/zhuye-cef/browser-runtime-manifest.json"
    );
    assert!(
        cands
            .iter()
            .any(|c| c.label == "gh-proxy.com" && c.url.starts_with("https://gh-proxy.com/"))
    );
    assert_eq!(cands.last().unwrap().label, "GitHub 直连");
    assert_eq!(cands.last().unwrap().url, gh);
}

#[test]
fn resolve_candidate_urls_supports_direct_json_manifest_and_proxy_override() {
    let gh = github_release_asset_url(
        "Asketisch/ZhuYe-Desktop",
        "browser-runtime-v0.1.0",
        "zhuye-browser-cef-0.1.0-macosarm64.tar.xz",
    );
    let json_override = resolve_candidate_urls(
        &gh,
        "zhuye-browser-cef-0.1.0-macosarm64.tar.xz",
        Some("https://mirror.example.com/custom/manifest.json"),
    );
    assert_eq!(
        json_override[0].url,
        "https://mirror.example.com/custom/zhuye-browser-cef-0.1.0-macosarm64.tar.xz"
    );

    let proxy_override = resolve_candidate_urls(
        &gh,
        "zhuye-browser-cef-0.1.0-macosarm64.tar.xz",
        Some("https://my-ghproxy.example.com/"),
    );
    assert_eq!(
        proxy_override[0].url,
        format!("https://my-ghproxy.example.com/{gh}")
    );
}

#[test]
fn discovers_bundle_layout_from_runtime_meta() {
    let tmp = tempfile::tempdir().unwrap();
    let current = tmp.path().join("current");

    #[cfg(target_os = "macos")]
    let (sidecar_rel, cef_rel) = (
        "ZhuyeBrowserHost.app/Contents/MacOS/zhuye-browser-host",
        "ZhuyeBrowserHost.app/Contents/Frameworks",
    );
    #[cfg(target_os = "windows")]
    let (sidecar_rel, cef_rel) = ("zhuye-browser-host.exe", ".");
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let (sidecar_rel, cef_rel) = ("zhuye-browser-host", ".");

    let sidecar_path = current.join(sidecar_rel);
    std::fs::create_dir_all(sidecar_path.parent().unwrap()).unwrap();
    std::fs::write(&sidecar_path, b"bin").unwrap();

    let cef_dir = if cef_rel == "." {
        current.clone()
    } else {
        current.join(cef_rel)
    };
    #[cfg(target_os = "macos")]
    std::fs::create_dir_all(cef_dir.join("Chromium Embedded Framework.framework")).unwrap();
    #[cfg(target_os = "windows")]
    std::fs::write(cef_dir.join("libcef.dll"), b"").unwrap();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    std::fs::write(cef_dir.join("libcef.so"), b"").unwrap();

    let meta = InstalledRuntimeMeta {
        release_version: "0.1.0".into(),
        cef_version: PINNED_CEF_VERSION.into(),
        ipc_protocol_version: IPC_PROTOCOL_VERSION,
        platform: "test".into(),
        source: "offline-archive".into(),
        sidecar_rel_path: sidecar_rel.into(),
        cef_rel_path: cef_rel.into(),
        cef_osr: true,
    };
    write_installed_meta(&current, &meta).unwrap();

    let found_cef = discover_cef_runtime_dir_in(tmp.path(), None).expect("cef dir");
    let found_sidecar = discover_sidecar_executable_in(tmp.path(), None).expect("sidecar");
    assert_eq!(found_cef, cef_dir);
    assert_eq!(found_sidecar, sidecar_path);
}

#[test]
fn rejects_path_traversal_in_installed_meta() {
    assert!(resolve_safe_rel(Path::new("/tmp/cur"), "../evil").is_none());
    assert!(resolve_safe_rel(Path::new("/tmp/cur"), "/abs/path").is_none());
    assert!(
        resolve_safe_rel(
            Path::new("/tmp/cur"),
            "ZhuyeBrowserHost.app/Contents/MacOS/bin"
        )
        .is_some()
    );
}

#[test]
fn parses_and_sorts_latest_runtime_tags_from_atom_json_and_html() {
    use super::super::runtime_release::{
        parse_runtime_tags_from_atom, parse_runtime_tags_from_html,
        parse_runtime_tags_from_releases_json, priority_runtime_tags, sort_runtime_tags_desc,
        with_latest_alias_fallback,
    };

    let atom = r#"
    <feed>
      <entry>
        <link rel="alternate" href="https://github.com/Asketisch/ZhuYe-Desktop/releases/tag/v0.0.10"/>
        <title>v0.0.10</title>
      </entry>
      <entry>
        <link rel="alternate" href="https://github.com/Asketisch/ZhuYe-Desktop/releases/tag/v0.1.1"/>
        <title>ZhuYe v0.1.1</title>
      </entry>
      <entry>
        <link rel="alternate" href="https://github.com/Asketisch/ZhuYe-Desktop/releases/tag/browser-runtime-v0.1.0"/>
        <title>browser-runtime-v0.1.0</title>
      </entry>
      <entry>
        <link rel="alternate" href="https://github.com/Asketisch/ZhuYe-Desktop/releases/tag/browser-runtime-v0.1.10"/>
        <title>browser-runtime-v0.1.10</title>
      </entry>
    </feed>"#;
    assert_eq!(
        parse_runtime_tags_from_atom(atom),
        vec![
            "browser-runtime-v0.1.10".to_string(),
            "v0.1.1".to_string(),
            "browser-runtime-v0.1.0".to_string(),
            "v0.0.10".to_string(),
        ]
    );

    let json = serde_json::json!([
        { "tag_name": "v0.0.10", "draft": false, "prerelease": false },
        { "tag_name": "v0.1.3", "draft": false, "prerelease": false },
        { "tag_name": "browser-runtime-v0.2.0-rc1", "draft": false, "prerelease": true },
        { "tag_name": "browser-runtime-v0.1.2", "draft": false, "prerelease": false },
        { "tag_name": "browser-runtime-v0.1.11", "draft": false, "prerelease": false },
        { "tag_name": "browser-runtime-v0.9.9", "draft": true, "prerelease": false }
    ])
    .to_string();
    assert_eq!(
        parse_runtime_tags_from_releases_json(json.as_bytes()).unwrap(),
        vec![
            "browser-runtime-v0.1.11".to_string(),
            "v0.1.3".to_string(),
            "browser-runtime-v0.1.2".to_string(),
            "v0.0.10".to_string(),
        ]
    );

    let html = r#"<a href="/Asketisch/ZhuYe-Desktop/releases/tag/v0.1.4">v0.1.4</a>
                  <a href="/Asketisch/ZhuYe-Desktop/releases/tag/browser-runtime-v0.1.3">v0.1.3</a>
                  <a href="/Asketisch/ZhuYe-Desktop/releases/tag/browser-runtime-v0.1.0">v0.1.0</a>"#;
    assert_eq!(
        parse_runtime_tags_from_html(html),
        vec![
            "v0.1.4".to_string(),
            "browser-runtime-v0.1.3".to_string(),
            "browser-runtime-v0.1.0".to_string()
        ]
    );

    let sorted = sort_runtime_tags_desc(vec![
        "browser-runtime-v0.1.0".into(),
        "v0.1.0".into(),
        "browser-runtime-v0.1.2".into(),
        "v0.1.10".into(),
        "browser-runtime-v0.1.2".into(),
        "bad/../tag".into(),
    ]);
    assert_eq!(
        sorted,
        vec![
            "v0.1.10",
            "browser-runtime-v0.1.2",
            "browser-runtime-v0.1.0",
            "v0.1.0",
        ]
    );
    assert_eq!(
        with_latest_alias_fallback(sorted)
            .last()
            .map(String::as_str),
        Some(LATEST_BROWSER_RUNTIME_TAG)
    );
    assert_eq!(
        priority_runtime_tags(&current_app_release_tag()),
        vec![
            LATEST_BROWSER_RUNTIME_TAG.to_string(),
            current_app_release_tag()
        ]
    );
}

#[test]
fn effective_runtime_repo_and_tag_defaults_to_dynamic_latest() {
    assert!(!is_direct_manifest_mirror(None));
    assert!(!is_direct_manifest_mirror(Some("https://gh-proxy.com/")));
    assert!(is_direct_manifest_mirror(Some(
        "https://cdn.example.com/zhuye-cef/"
    )));
    assert!(is_direct_manifest_mirror(Some(
        "https://mirror.example.com/browser-runtime-manifest.json"
    )));
    let (repo, tag) = effective_runtime_repo_and_tag();
    if std::env::var_os(RUNTIME_REPO_ENV).is_none() {
        assert_eq!(repo, DEFAULT_RUNTIME_REPO);
    }
    if std::env::var_os(RUNTIME_TAG_ENV).is_none() {
        assert_eq!(tag, None);
    }
}
