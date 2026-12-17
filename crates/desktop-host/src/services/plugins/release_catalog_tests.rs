//! `release_catalog` 单元测试：校验多架构资产解析、Windows ARM64 支持、远端缺失包判定与离线回退。

use super::*;
use crate::services::plugins::upstream_catalog::upstream_catalog;

#[test]
fn parses_platform_plugin_assets_and_ignores_universal() {
    let sample = "\
8b1d5a84b76e9a4e154f93e50455cc7e6e4fd4c2f92aa6d5e677fcbfca7aa111  zhuye-plugin-memory-distill-0.1.0-aarch64-apple-darwin.tar.gz\n\
9c2d5a84b76e9a4e154f93e50455cc7e6e4fd4c2f92aa6d5e677fcbfca7aa222  zhuye-plugin-computer-use-0.1.0-aarch64-pc-windows-msvc.zip\n\
1a2d5a84b76e9a4e154f93e50455cc7e6e4fd4c2f92aa6d5e677fcbfca7aa333  zhuye-plugin-git-tools-0.1.0-universal.tar.gz\n\
badline_ignore_me\n";
    let map = parse_sha256sums(sample);
    assert_eq!(map.len(), 3);
    assert_eq!(
        parse_plugin_asset_name("zhuye-plugin-memory-distill-0.1.0-aarch64-apple-darwin.tar.gz"),
        Some(("memory-distill", "0.1.0", "aarch64-apple-darwin", "tar.gz"))
    );
    assert_eq!(
        parse_plugin_asset_name("zhuye-plugin-computer-use-0.1.0-aarch64-pc-windows-msvc.zip"),
        Some(("computer-use", "0.1.0", "aarch64-pc-windows-msvc", "zip"))
    );
    assert_eq!(
        parse_plugin_asset_name("zhuye-plugin-git-tools-0.1.0-universal.tar.gz"),
        None
    );
}

#[test]
fn supports_all_six_upstream_targets_and_prefers_zip_on_windows() {
    for triple in [
        "aarch64-apple-darwin",
        "x86_64-apple-darwin",
        "x86_64-unknown-linux-gnu",
        "aarch64-unknown-linux-gnu",
        "x86_64-pc-windows-msvc",
        "aarch64-pc-windows-msvc",
    ] {
        assert!(
            is_prebuilt_target_supported(Some(triple)),
            "{triple} 应受官方预编译插件支持"
        );
    }
    assert!(!is_prebuilt_target_supported(Some("i686-pc-windows-msvc")));
    assert!(!is_prebuilt_target_supported(None));

    let kms = find_spec("kms").expect("kms 应在 upstream_catalog 中");
    assert!(kms.targets.iter().any(|t| t == "aarch64-pc-windows-msvc"));
    assert_eq!(
        default_release_asset_name(kms, "0.2.0", "aarch64-pc-windows-msvc"),
        "zhuye-plugin-kms-0.2.0-aarch64-pc-windows-msvc.zip"
    );
    assert_eq!(
        default_release_asset_name(kms, "0.2.0", "aarch64-apple-darwin"),
        "zhuye-plugin-kms-0.2.0-aarch64-apple-darwin.tar.gz"
    );
}

#[test]
fn assemble_entries_marks_missing_in_release_without_faking_url() {
    let specs = &upstream_catalog().binary_release;
    // 模拟已拉取到远端清单（例如仅含 Windows x64 而尚缺 Windows ARM64 的旧 Release）
    let sample = "\
8b1d5a84b76e9a4e154f93e50455cc7e6e4fd4c2f92aa6d5e677fcbfca7aa111  zhuye-plugin-kms-0.1.0-x86_64-pc-windows-msvc.zip\n\
9c2d5a84b76e9a4e154f93e50455cc7e6e4fd4c2f92aa6d5e677fcbfca7aa222  zhuye-plugin-shell-0.1.0-aarch64-pc-windows-msvc.zip\n\
aa1d5a84b76e9a4e154f93e50455cc7e6e4fd4c2f92aa6d5e677fcbfca7aa333  zhuye-plugin-memory-distill-0.1.0-x86_64-pc-windows-msvc.zip\n";
    let mut sums_by_tag = HashMap::new();
    for tag in [
        "kms-v0.1.0",
        "shell-v0.1.0",
        "git-tools-v0.1.0",
        "computer-use-v0.1.0",
        "memory-distill-v0.1.0",
    ] {
        sums_by_tag.insert(
            tag.to_string(),
            TagSumsState {
                resolved_tag: tag.to_string(),
                fetched: true,
                by_plugin: group_assets_by_plugin(&parse_sha256sums(sample)),
            },
        );
    }

    let items = assemble_official_entries(
        specs,
        Some("aarch64-pc-windows-msvc"),
        None,
        "latest",
        &sums_by_tag,
        &[],
    );

    let shell = items.iter().find(|i| i.name == "shell").unwrap();
    assert!(shell.platform_supported);
    assert!(!shell.missing_in_release);
    assert_eq!(shell.archive_format.as_deref(), Some("zip"));
    assert_eq!(
        shell.selected_asset.as_deref(),
        Some("zhuye-plugin-shell-0.1.0-aarch64-pc-windows-msvc.zip")
    );
    assert!(shell.sha256.is_some());

    let kms = items.iter().find(|i| i.name == "kms").unwrap();
    assert!(kms.platform_supported);
    assert!(kms.missing_in_release);
    assert!(kms.selected_asset.is_none());
    assert_eq!(
        kms.available_targets,
        vec!["x86_64-pc-windows-msvc".to_string()]
    );

    // memory-distill Phase 1 在 catalog.toml 中未列入 aarch64-pc-windows-msvc
    let distill = items.iter().find(|i| i.name == "memory-distill").unwrap();
    assert!(!distill.platform_supported);
    assert!(!distill.missing_in_release);
    assert!(distill.selected_asset.is_none());
}

#[test]
fn assemble_entries_uses_offline_candidate_only_when_unfetched() {
    let specs = &upstream_catalog().binary_release;
    let mut sums_by_tag = HashMap::new();
    for tag in [
        "kms-v0.1.0",
        "shell-v0.1.0",
        "git-tools-v0.1.0",
        "computer-use-v0.1.0",
        "memory-distill-v0.1.0",
    ] {
        sums_by_tag.insert(
            tag.to_string(),
            TagSumsState {
                resolved_tag: tag.to_string(),
                fetched: false,
                by_plugin: HashMap::new(),
            },
        );
    }

    let items = assemble_official_entries(
        specs,
        Some("aarch64-pc-windows-msvc"),
        None,
        "latest",
        &sums_by_tag,
        &[],
    );

    let kms = items.iter().find(|i| i.name == "kms").unwrap();
    assert!(kms.platform_supported);
    assert!(!kms.missing_in_release);
    assert!(kms.sha256.is_none());
    assert_eq!(kms.archive_format.as_deref(), Some("zip"));
    assert!(
        kms.selected_asset
            .as_deref()
            .is_some_and(|a| a.ends_with("-aarch64-pc-windows-msvc.zip"))
    );
}

#[test]
fn live_plugins_index_filters_cli_only_and_updates_release_tags() {
    let mut specs = upstream_catalog().binary_release.clone();
    let json = serde_json::json!({
        "plugins": [
            {
                "dir": "browser",
                "name": "browser",
                "version": "0.2.0",
                "kind": "binary-release",
                "hosts": ["cli"],
                "release_tag": "browser-v0.2.0",
                "targets": ["aarch64-apple-darwin"],
                "has_zip": true
            },
            {
                "dir": "kms",
                "name": "kms",
                "version": "0.1.9",
                "kind": "binary-release",
                "hosts": ["cli", "desktop"],
                "release_tag": "kms-v0.1.9",
                "targets": ["aarch64-apple-darwin"],
                "has_zip": true
            },
            {
                "dir": "remote-connect",
                "name": "remote-connect",
                "version": "0.1.2",
                "kind": "binary-release",
                "hosts": ["desktop"],
                "release_tag": "remote-connect-v0.1.2",
                "targets": ["aarch64-apple-darwin"],
                "has_zip": true
            }
        ]
    });
    let doc: crate::services::plugins::release_checksums::PluginsIndexDocument =
        serde_json::from_value(json).unwrap();
    crate::services::plugins::release_checksums::apply_live_index_to_specs(&mut specs, &doc);
    assert!(!specs.iter().any(|s| s.name == "browser"));
    assert!(!specs.iter().any(|s| s.name == "remote-connect"));
    let kms = specs.iter().find(|s| s.name == "kms").unwrap();
    assert_eq!(kms.fallback_version, "0.1.9");
    assert_eq!(kms.release_tag, "kms-v0.1.9");
}
