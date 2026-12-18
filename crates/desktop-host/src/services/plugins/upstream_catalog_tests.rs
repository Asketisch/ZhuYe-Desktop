//! `upstream_catalog` 单元测试：验证 `plugins-index.json` 动态解析、宿主过滤、离线缓存与 `bin/` 架构布局探测。

use super::*;

#[test]
fn curated_offline_catalog_covers_baseline_desktop_plugins() {
    let snap = curated_offline_catalog();
    assert_eq!(snap.repo, "Asketisch/ZhuYe-Plugins");
    assert_eq!(snap.catalog_release_tag, "catalog");
    let names: Vec<&str> = snap
        .binary_release
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(
        names,
        vec![
            "kms",
            "shell",
            "git-tools",
            "computer-use",
            "memory-distill",
            "code-search",
        ]
    );
    let cs = snap
        .binary_release
        .iter()
        .find(|p| p.name == "code-search")
        .expect("curated catalog 应包含 code-search");
    assert_eq!(cs.capabilities, "MCP + Skill + /code-search");
    assert_eq!(cs.release_tag, "code-search-v0.1.0");
}

#[test]
fn parses_plugins_index_json_filters_hosts_and_discovers_new_plugins() {
    let index_json = r#"{
        "schema_version": 1,
        "repo": "Asketisch/ZhuYe-Plugins",
        "catalog_release_tag": "catalog",
        "plugins": [
            {
                "dir": "browser",
                "name": "browser",
                "version": "0.1.0",
                "kind": "binary-release",
                "hosts": ["cli"],
                "short_zh": "仅 CLI 浏览器插件",
                "release_tag": "browser-v0.1.0",
                "targets": ["aarch64-apple-darwin"]
            },
            {
                "dir": "remote-connect",
                "name": "remote-connect",
                "version": "0.1.0",
                "kind": "binary-release",
                "hosts": ["desktop"],
                "short_zh": "远程连接扩展",
                "release_tag": "remote-connect-v0.1.0",
                "targets": ["aarch64-apple-darwin"]
            },
            {
                "dir": "custom-analyzer",
                "name": "custom-analyzer",
                "version": "0.3.2",
                "kind": "binary-release",
                "hosts": ["cli", "desktop"],
                "short_zh": "**动态发现**的新分析插件",
                "release_tag": "custom-analyzer-v0.3.2",
                "targets": ["aarch64-apple-darwin", "x86_64-unknown-linux-gnu"],
                "has_zip": true,
                "requires_model": false,
                "binaries": ["zhuye-custom-analyzer"]
            },
            {
                "dir": "kms",
                "name": "kms",
                "version": "0.2.0",
                "kind": "binary-release",
                "hosts": ["cli", "desktop"],
                "short_zh": "知识库",
                "release_tag": "plugin-kms-v0.2.0",
                "targets": ["aarch64-apple-darwin"]
            }
        ]
    }"#;

    let snap = parse_plugins_index_json(index_json).expect("合法 index json 应解析成功");
    let names: Vec<&str> = snap
        .binary_release
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(names, vec!["custom-analyzer", "kms"]);

    let custom = &snap.binary_release[0];
    assert_eq!(custom.fallback_version, "0.3.2");
    assert_eq!(custom.release_tag, "custom-analyzer-v0.3.2");
    assert_eq!(custom.summary, "动态发现的新分析插件");
    assert_eq!(custom.capabilities, "MCP + /custom-analyzer");

    let kms = &snap.binary_release[1];
    assert_eq!(kms.fallback_version, "0.2.0");
    assert_eq!(kms.release_tag, "plugin-kms-v0.2.0");
}

#[test]
fn cache_roundtrip_writes_atomically_and_recovers_offline() {
    let dir = tempfile::tempdir().unwrap();
    let cache_file = dir.path().join("cache/plugin-catalog/plugins-index.json");
    let json = r#"{
        "schema_version": 1,
        "repo": "Asketisch/ZhuYe-Plugins",
        "catalog_release_tag": "catalog",
        "plugins": [{
            "dir": "cached-ext",
            "name": "cached-ext",
            "version": "0.4.0",
            "kind": "binary-release",
            "hosts": ["desktop"],
            "short_zh": "缓存扩展",
            "release_tag": "cached-ext-v0.4.0",
            "targets": ["x86_64-unknown-linux-gnu"]
        }]
    }"#;
    save_catalog_cache(&cache_file, json);
    let loaded = load_cached_or_curated_catalog(Some(&cache_file));
    assert_eq!(loaded.binary_release.len(), 1);
    assert_eq!(loaded.binary_release[0].name, "cached-ext");

    let missing = dir.path().join("missing.json");
    let fallback = load_cached_or_curated_catalog(Some(&missing));
    assert!(fallback.binary_release.iter().any(|p| p.name == "kms"));
}

#[test]
fn inspects_multi_arch_and_flat_bin_layouts() {
    let dir = tempfile::tempdir().unwrap();
    let (targets, compat) = inspect_installed_bin_layout(dir.path());
    assert!(targets.is_empty());
    assert!(compat);

    let other = tempfile::tempdir().unwrap();
    let alien_triple = if cfg!(target_os = "windows") {
        "aarch64-unknown-linux-gnu"
    } else {
        "aarch64-pc-windows-msvc"
    };
    std::fs::create_dir_all(other.path().join("bin").join(alien_triple)).unwrap();
    let (targets, compat) = inspect_installed_bin_layout(other.path());
    assert_eq!(targets, vec![alien_triple.to_string()]);
    assert!(!compat);

    if let Some(host) = crate::domain::download_mirrors::current_plugin_target_triple() {
        std::fs::create_dir_all(other.path().join("bin").join(host)).unwrap();
        let (targets, compat) = inspect_installed_bin_layout(other.path());
        assert!(compat);
        assert!(targets.contains(&host.to_string()));
        assert!(targets.contains(&alien_triple.to_string()));
    }
}
