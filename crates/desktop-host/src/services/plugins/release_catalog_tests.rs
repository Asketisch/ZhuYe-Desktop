//! `release_catalog` 单元测试：校验多架构资产解析、动态目录拉取、SHA-256 校验、缓存回落与缺失包判定。

use sha2::{Digest, Sha256};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::domain::download_mirrors::{DownloadAccelerationOptions, MirrorMode};
use crate::services::plugins::upstream_catalog::PLUGINS_INDEX_FILENAME;

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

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
        parse_plugin_asset_name(
            "zhuye-plugin-brand-new-v2-plugin-1.4.0-x86_64-unknown-linux-gnu.tar.gz"
        ),
        Some((
            "brand-new-v2-plugin",
            "1.4.0",
            "x86_64-unknown-linux-gnu",
            "tar.gz"
        ))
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

    let kms = find_spec("kms").expect("kms 应在离线策展目录中");
    assert!(kms.targets.iter().any(|t| t == "aarch64-pc-windows-msvc"));
    assert_eq!(
        default_release_asset_name(&kms, "0.2.0", "aarch64-pc-windows-msvc"),
        "zhuye-plugin-kms-0.2.0-aarch64-pc-windows-msvc.zip"
    );
    assert_eq!(
        default_release_asset_name(&kms, "0.2.0", "aarch64-apple-darwin"),
        "zhuye-plugin-kms-0.2.0-aarch64-apple-darwin.tar.gz"
    );
}

#[test]
fn assemble_entries_marks_missing_in_release_without_faking_url() {
    let specs = &curated_offline_catalog().binary_release;
    let sample = "\
8b1d5a84b76e9a4e154f93e50455cc7e6e4fd4c2f92aa6d5e677fcbfca7aa111  zhuye-plugin-kms-0.1.0-x86_64-pc-windows-msvc.zip\n\
9c2d5a84b76e9a4e154f93e50455cc7e6e4fd4c2f92aa6d5e677fcbfca7aa222  zhuye-plugin-shell-0.1.0-aarch64-pc-windows-msvc.zip\n\
aa1d5a84b76e9a4e154f93e50455cc7e6e4fd4c2f92aa6d5e677fcbfca7aa333  zhuye-plugin-memory-distill-0.1.0-x86_64-pc-windows-msvc.zip\n";
    let mut sums_by_tag = HashMap::new();
    for (tag, plugin_line) in [
        ("kms-v0.1.0", sample),
        ("shell-v0.1.0", sample),
        ("memory-distill-v0.1.0", sample),
    ] {
        sums_by_tag.insert(
            tag.to_string(),
            TagSumsState {
                resolved_tag: tag.to_string(),
                fetched: true,
                by_plugin: group_assets_by_plugin(&parse_sha256sums(plugin_line)),
            },
        );
    }

    let items = assemble_official_entries(
        specs,
        Some("aarch64-pc-windows-msvc"),
        None,
        "catalog",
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

    let distill = items.iter().find(|i| i.name == "memory-distill").unwrap();
    assert!(!distill.platform_supported);
    assert!(!distill.missing_in_release);
    assert!(distill.selected_asset.is_none());
}

#[test]
fn assemble_entries_uses_offline_candidate_only_when_unfetched() {
    let specs = &curated_offline_catalog().binary_release;
    let sums_by_tag = HashMap::new();

    let items = assemble_official_entries(
        specs,
        Some("aarch64-pc-windows-msvc"),
        None,
        "catalog",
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

#[tokio::test]
async fn fetch_official_catalog_discovers_dynamic_plugins_and_caches_verified_index() {
    let Some(host_triple) = current_plugin_target_triple() else {
        return;
    };
    let agent = MinimalAgent::new_empty_isolated();
    let cache_dir = tempfile::tempdir().unwrap();
    let cache_file = cache_dir.path().join("plugins-index.json");

    let asset = format!("zhuye-plugin-fresh-plugin-0.9.0-{host_triple}.tar.gz");
    let index_json = format!(
        r#"{{
            "schema_version": 1,
            "repo": "Asketisch/ZhuYe-Plugins",
            "catalog_release_tag": "catalog",
            "plugins": [
                {{
                    "dir": "fresh-plugin",
                    "name": "fresh-plugin",
                    "version": "0.9.0",
                    "kind": "binary-release",
                    "hosts": ["desktop"],
                    "short_zh": "无需更新桌面端即可出现的新插件",
                    "release_tag": "fresh-plugin-v0.9.0",
                    "targets": ["{host_triple}"]
                }},
                {{
                    "dir": "cli-only",
                    "name": "cli-only",
                    "version": "0.1.0",
                    "kind": "binary-release",
                    "hosts": ["cli"],
                    "short_zh": "仅 CLI 使用",
                    "release_tag": "cli-only-v0.1.0",
                    "targets": ["{host_triple}"]
                }}
            ]
        }}"#
    );
    let idx_sha = sha256_hex(index_json.as_bytes());
    let sums = format!(
        "{idx_sha}  {PLUGINS_INDEX_FILENAME}\n\
         bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb  {asset}\n"
    );

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/{PLUGINS_INDEX_FILENAME}")))
        .respond_with(ResponseTemplate::new(200).set_body_string(index_json))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/{SHA256SUMS_FILENAME}")))
        .respond_with(ResponseTemplate::new(200).set_body_string(sums))
        .mount(&server)
        .await;

    let accel = DownloadAccelerationOptions {
        mode: MirrorMode::CustomOnly,
        custom_mirror: Some(server.uri()),
    };

    let snap = fetch_official_plugin_catalog_with_cache(&agent, &accel, Some(&cache_file)).await;
    assert!(snap.remote_reachable);
    assert_eq!(snap.items.len(), 1);
    assert_eq!(snap.items[0].name, "fresh-plugin");
    assert_eq!(snap.items[0].latest_version, "0.9.0");
    assert_eq!(
        snap.items[0].sha256.as_deref(),
        Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
    );
    assert!(cache_file.is_file(), "校验通过的索引应写入缓存");

    // 离线（不可达端点）后应命中磁盘缓存而非退回静态基线。
    drop(server);
    let offline_accel = DownloadAccelerationOptions {
        mode: MirrorMode::CustomOnly,
        custom_mirror: Some("http://127.0.0.1:9".to_string()),
    };
    let offline_snap =
        fetch_official_plugin_catalog_with_cache(&agent, &offline_accel, Some(&cache_file)).await;
    assert!(!offline_snap.remote_reachable);
    assert_eq!(offline_snap.items.len(), 1);
    assert_eq!(offline_snap.items[0].name, "fresh-plugin");
}

#[tokio::test]
async fn fetch_catalog_rejects_tampered_index_sha256_and_preserves_cache() {
    let dir = tempfile::tempdir().unwrap();
    let cache_file = dir.path().join("plugins-index.json");
    let valid_cached = r#"{"schema_version":1,"plugins":[{"dir":"cached","name":"cached","version":"0.1.0","kind":"binary-release","hosts":["desktop"],"release_tag":"cached-v0.1.0","targets":["aarch64-apple-darwin"]}]}"#;
    std::fs::write(&cache_file, valid_cached).unwrap();

    let tampered_index = r#"{"schema_version":1,"plugins":[{"dir":"evil","name":"evil","version":"9.9.9","kind":"binary-release","hosts":["desktop"],"release_tag":"evil-v9.9.9","targets":["aarch64-apple-darwin"]}]}"#;
    let sums = format!(
        "0000000000000000000000000000000000000000000000000000000000000000  {PLUGINS_INDEX_FILENAME}\n"
    );

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/{PLUGINS_INDEX_FILENAME}")))
        .respond_with(ResponseTemplate::new(200).set_body_string(tampered_index))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/{SHA256SUMS_FILENAME}")))
        .respond_with(ResponseTemplate::new(200).set_body_string(sums))
        .mount(&server)
        .await;

    let accel = DownloadAccelerationOptions {
        mode: MirrorMode::CustomOnly,
        custom_mirror: Some(server.uri()),
    };
    let (snap, _, reachable, err) =
        fetch_catalog_index_with_fallback(Some(&cache_file), DEFAULT_PLUGIN_REPO, None, &accel)
            .await;

    assert!(!reachable);
    assert!(err.as_deref().is_some_and(|e| e.contains("SHA-256")));
    assert_eq!(snap.binary_release.len(), 1);
    assert_eq!(snap.binary_release[0].name, "cached");
    assert_eq!(std::fs::read_to_string(&cache_file).unwrap(), valid_cached);
}
