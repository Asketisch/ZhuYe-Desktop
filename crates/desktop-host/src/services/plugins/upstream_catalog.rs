//! 插件目录单一事实源（SSOT）解析器（内嵌自 `Asketisch/ZhuYe-Plugins` 同步快照）。
//!
//! 统一为桌面端官方预编译插件目录（`release_catalog` / `release_installer`）、
//! `remote-connect` 与内置门控插件说明（`bundled_catalog`）提供版本、发布 tag、宿主域（`hosts`）
//! 与目标架构信息；在线时还会由 `release_catalog` / `remote_connect` 拉取 `ZhuYe-Plugins`
//! 浮动 `catalog` Release 中的 `plugins-index.json` 自动发现新增或升级的插件。

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Deserialize;

/// 默认插件发布仓（与 CLI 共享 `Asketisch/ZhuYe-Plugins`，仅按 `hosts` 区分端侧）。
pub const DEFAULT_PLUGINS_GITHUB_REPO: &str = "Asketisch/ZhuYe-Plugins";

/// 编译期嵌入同步自 `ZhuYe-Plugins` 的 `catalog.toml` 快照。
const RAW_CATALOG_TOML: &str = include_str!("../../../assets/plugins/catalog.toml");

/// 编译期嵌入预编译插件的 `plugin.toml`（版本以各清单文件为唯一来源）。
const EMBEDDED_RELEASE_MANIFESTS: &[(&str, &str)] = &[
    (
        "kms",
        include_str!("../../../assets/plugins/manifests/kms/plugin.toml"),
    ),
    (
        "shell",
        include_str!("../../../assets/plugins/manifests/shell/plugin.toml"),
    ),
    (
        "git-tools",
        include_str!("../../../assets/plugins/manifests/git-tools/plugin.toml"),
    ),
    (
        "computer-use",
        include_str!("../../../assets/plugins/manifests/computer-use/plugin.toml"),
    ),
    (
        "memory-distill",
        include_str!("../../../assets/plugins/manifests/memory-distill/plugin.toml"),
    ),
];

/// 编译期嵌入本地集成 / 专用卡片插件的 `plugin.toml`。
const EMBEDDED_LOCAL_MANIFESTS: &[(&str, &str)] = &[
    (
        "code-search",
        include_str!("../../../assets/plugins/manifests/code-search/plugin.toml"),
    ),
    (
        "remote-connect",
        include_str!("../../../assets/plugins/manifests/remote-connect/plugin.toml"),
    ),
];

#[derive(Debug, Deserialize)]
struct RawCatalog {
    #[serde(default)]
    repo: RawRepo,
    #[serde(default)]
    plugins: Vec<RawCatalogEntry>,
}

#[derive(Debug, Default, Deserialize)]
struct RawRepo {
    #[serde(default)]
    github: String,
}

#[derive(Debug, Deserialize)]
struct RawCatalogEntry {
    dir: String,
    kind: String,
    #[serde(default)]
    source_crate: Option<String>,
    #[serde(default)]
    build_script: Option<String>,
    #[serde(default)]
    release_tag: Option<String>,
    #[serde(default)]
    targets: Vec<String>,
    #[serde(default)]
    hosts: Vec<String>,
    #[serde(default)]
    has_zip: Option<bool>,
    #[serde(default)]
    requires_model: Option<bool>,
    #[serde(default)]
    short_zh: Option<String>,
    #[serde(default)]
    summary_zh: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawPluginManifest {
    name: String,
    #[serde(default)]
    version: Option<String>,
}

/// 来自 `catalog.toml` / `plugins-index.json` 的桌面可用预编译插件规格。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UpstreamReleasePlugin {
    pub name: String,
    pub fallback_version: String,
    pub release_tag: String,
    pub summary: String,
    pub capabilities: String,
    pub hosts: Vec<String>,
    pub targets: Vec<String>,
    pub has_zip: bool,
    pub requires_model: bool,
}

/// 来自上游 `catalog.toml` + `plugin.toml` 的本地集成插件规格（`kind = "binary-local"`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UpstreamLocalPlugin {
    pub name: String,
    pub version: String,
    pub summary: String,
    pub capabilities: String,
    pub source_crate: String,
    pub build_script: String,
}

/// 解析后的插件目录快照（已按 `hosts` 过滤仅属于 CLI 的插件）。
#[derive(Debug, Clone)]
pub(crate) struct UpstreamCatalogSnapshot {
    pub repo: String,
    pub binary_release: Vec<UpstreamReleasePlugin>,
    pub binary_local: Vec<UpstreamLocalPlugin>,
    pub remote_connect: Option<UpstreamReleasePlugin>,
    pub descriptions: HashMap<String, String>,
}

pub(crate) fn capabilities_summary(dir: &str) -> String {
    match dir {
        "kms" => "MCP + /kms".to_string(),
        "shell" => "MCP + /shell".to_string(),
        "git-tools" => "MCP + Hook + /git".to_string(),
        "computer-use" => "MCP + /computer-use".to_string(),
        "memory-distill" => "MCP + TurnSettled + /memory-review".to_string(),
        "code-search" => "MCP + Skill + /code-search".to_string(),
        "remote-connect" => "MCP + Sidecar + /remote + /tailscale".to_string(),
        other => format!("MCP + /{other}"),
    }
}

pub(crate) fn hosts_allow_desktop(hosts: &[String]) -> bool {
    hosts.is_empty() || hosts.iter().any(|h| h.eq_ignore_ascii_case("desktop"))
}

fn default_desktop_hosts() -> Vec<String> {
    vec!["cli".to_string(), "desktop".to_string()]
}

fn clean_catalog_summary(raw: &str) -> String {
    raw.replace("**", "").trim().to_string()
}

#[cfg(test)]
pub(crate) fn parse_upstream_catalog(
    catalog_toml: &str,
    manifests: &[(&str, &str)],
) -> Result<UpstreamCatalogSnapshot, String> {
    parse_upstream_catalog_with_local(catalog_toml, manifests, &[])
}

pub(crate) fn parse_upstream_catalog_with_local(
    catalog_toml: &str,
    manifests: &[(&str, &str)],
    local_manifests: &[(&str, &str)],
) -> Result<UpstreamCatalogSnapshot, String> {
    let parsed: RawCatalog =
        toml::from_str(catalog_toml).map_err(|e| format!("解析 catalog.toml 失败: {e}"))?;

    let mut manifest_meta: HashMap<&str, (String, String)> = HashMap::new();
    for (dir, content) in manifests.iter().chain(local_manifests.iter()) {
        let m: RawPluginManifest = toml::from_str(content)
            .map_err(|e| format!("解析 plugins/{dir}/plugin.toml 失败: {e}"))?;
        let ver = m
            .version
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "0.1.0".to_string());
        manifest_meta.insert(*dir, (m.name, ver));
    }

    let mut binary_release = Vec::new();
    let mut binary_local = Vec::new();
    let mut remote_connect = None;
    let mut descriptions = HashMap::new();

    for entry in parsed.plugins {
        let dir = entry.dir.trim().to_string();
        let summary_raw = entry
            .short_zh
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or(entry.summary_zh.as_deref())
            .unwrap_or("");
        let clean_summary = clean_catalog_summary(summary_raw);
        let hosts = if entry.hosts.is_empty() {
            default_desktop_hosts()
        } else {
            entry.hosts
        };

        if !hosts_allow_desktop(&hosts) {
            if !clean_summary.is_empty() {
                descriptions.insert(dir, clean_summary);
            }
            continue;
        }

        if dir == "code-search" {
            if !clean_summary.is_empty() {
                descriptions.insert(dir.clone(), clean_summary.clone());
            }
            if let Some((manifest_name, ver)) = manifest_meta.get(dir.as_str()).cloned() {
                let capabilities = capabilities_summary(&dir);
                descriptions.insert(manifest_name.clone(), clean_summary.clone());
                binary_local.push(UpstreamLocalPlugin {
                    name: manifest_name,
                    version: ver,
                    summary: clean_summary,
                    capabilities,
                    source_crate: entry.source_crate.unwrap_or_default(),
                    build_script: entry.build_script.unwrap_or_default(),
                });
            }
        } else if entry.kind == "binary-release" {
            let (manifest_name, ver) = manifest_meta
                .get(dir.as_str())
                .cloned()
                .unwrap_or_else(|| (dir.clone(), "0.1.0".to_string()));
            let release_tag = entry
                .release_tag
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("{dir}-v{ver}"));
            let requires_model = entry
                .requires_model
                .unwrap_or_else(|| dir == "memory-distill");
            let has_zip = entry.has_zip.unwrap_or(true);
            let capabilities = capabilities_summary(&dir);
            descriptions.insert(manifest_name.clone(), clean_summary.clone());
            let spec = UpstreamReleasePlugin {
                name: manifest_name,
                fallback_version: ver,
                release_tag,
                summary: clean_summary,
                capabilities,
                hosts,
                targets: entry.targets,
                has_zip,
                requires_model,
            };
            if dir == "remote-connect" {
                remote_connect = Some(spec);
            } else {
                binary_release.push(spec);
            }
        } else if entry.kind == "binary-local" {
            if !clean_summary.is_empty() {
                descriptions.insert(dir.clone(), clean_summary.clone());
            }
            if let Some((manifest_name, ver)) = manifest_meta.get(dir.as_str()).cloned() {
                let capabilities = capabilities_summary(&dir);
                descriptions.insert(manifest_name.clone(), clean_summary.clone());
                binary_local.push(UpstreamLocalPlugin {
                    name: manifest_name,
                    version: ver,
                    summary: clean_summary,
                    capabilities,
                    source_crate: entry.source_crate.unwrap_or_default(),
                    build_script: entry.build_script.unwrap_or_default(),
                });
            }
        } else if !clean_summary.is_empty() {
            descriptions.insert(dir, clean_summary);
        }
    }

    let repo = parsed.repo.github.trim().to_string();
    Ok(UpstreamCatalogSnapshot {
        repo: if repo.is_empty() {
            DEFAULT_PLUGINS_GITHUB_REPO.to_string()
        } else {
            repo
        },
        binary_release,
        binary_local,
        remote_connect,
        descriptions,
    })
}

/// 返回嵌入并解析后的插件目录单一事实源快照。
pub(crate) fn upstream_catalog() -> &'static UpstreamCatalogSnapshot {
    static SNAPSHOT: OnceLock<UpstreamCatalogSnapshot> = OnceLock::new();
    SNAPSHOT.get_or_init(|| {
        parse_upstream_catalog_with_local(
            RAW_CATALOG_TOML,
            EMBEDDED_RELEASE_MANIFESTS,
            EMBEDDED_LOCAL_MANIFESTS,
        )
        .expect("嵌入的 assets/plugins/catalog.toml 必须合法")
    })
}

/// 探测已安装插件目录 `bin/` 下的多架构目标子目录与当前宿主兼容性。
///
/// 返回 `(detected_targets, host_compatible)`：
/// - 含 `bin/<triple>/` 或 `bin/<slug>/` 子目录时收集有序列表，并检查是否命中当前宿主；
/// - 仅含扁平二进制（`bin/<exe>`）时标记 `"flat"` 并认为兼容；
/// - 无 `bin/` 目录或为空的纯脚本/提示词插件返回 `(vec![], true)`。
pub(crate) fn inspect_installed_bin_layout(install_path: &std::path::Path) -> (Vec<String>, bool) {
    let bin_dir = install_path.join("bin");
    let Ok(entries) = std::fs::read_dir(&bin_dir) else {
        return (Vec::new(), true);
    };
    let mut subdirs = Vec::new();
    let mut has_flat_files = false;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            subdirs.push(name);
        } else if path.is_file() {
            has_flat_files = true;
        }
    }
    subdirs.sort();
    let host_triple = crate::domain::download_mirrors::current_plugin_target_triple();
    let host_slug = crate::domain::download_mirrors::current_plugin_platform_slug();
    if subdirs.is_empty() {
        if has_flat_files {
            return (vec!["flat".to_string()], true);
        }
        return (Vec::new(), true);
    }
    let matches_host = has_flat_files
        || subdirs.iter().any(|dir| {
            crate::domain::download_mirrors::plugin_target_matches_host(dir, host_triple, host_slug)
        });
    (subdirs, matches_host)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn embedded_catalog_covers_all_upstream_binary_release_plugins_on_disk() {
        let snap = upstream_catalog();
        assert_eq!(snap.repo, "Asketisch/ZhuYe-Plugins");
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
                "memory-distill"
            ]
        );
        assert!(
            !names.contains(&"browser"),
            "CLI 专用 browser 不应进入桌面下载列表"
        );
        let rc = snap
            .remote_connect
            .as_ref()
            .expect("remote_connect 应绑定至 Desktop 专属规格");
        assert_eq!(rc.name, "remote-connect");
        assert_eq!(rc.hosts, vec!["desktop".to_string()]);
        assert_eq!(rc.release_tag, "remote-connect-v0.1.2");

        let disk_catalog =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/plugins/catalog.toml");
        let raw_disk = std::fs::read_to_string(&disk_catalog).expect("catalog.toml exists");
        let parsed: RawCatalog = toml::from_str(&raw_disk).expect("parse catalog");
        for entry in parsed.plugins.into_iter().filter(|e| {
            e.kind == "binary-release"
                && hosts_allow_desktop(&e.hosts)
                && !matches!(e.dir.as_str(), "code-search" | "remote-connect")
        }) {
            assert!(
                EMBEDDED_RELEASE_MANIFESTS
                    .iter()
                    .any(|(d, _)| *d == entry.dir),
                "新增了桌面 binary-release 插件 `{}`，请同步添加到 EMBEDDED_RELEASE_MANIFESTS",
                entry.dir
            );
        }

        let cs = snap
            .binary_local
            .iter()
            .find(|p| p.name == "code-search")
            .expect("binary_local 应包含 code-search");
        assert_eq!(cs.version, "0.1.0");
        assert_eq!(cs.capabilities, "MCP + Skill + /code-search");
        assert_eq!(cs.source_crate, "crates/code-search");
        assert_eq!(cs.build_script, "scripts/build_code_search_plugin.sh");
    }

    #[test]
    fn parses_standalone_hotfix_release_tag_override() {
        let toml = r#"
[repo]
github = "Asketisch/ZhuYe"

[[plugins]]
dir = "kms"
kind = "binary-release"
release_tag = "plugin-kms-v0.1.2"
targets = ["aarch64-apple-darwin"]
short_zh = "知识库热修包"
"#;
        let snap =
            parse_upstream_catalog(toml, &[("kms", "name = \"kms\"\nversion = \"0.1.2\"\n")])
                .unwrap();
        assert_eq!(snap.binary_release.len(), 1);
        assert_eq!(snap.binary_release[0].fallback_version, "0.1.2");
        assert_eq!(snap.binary_release[0].release_tag, "plugin-kms-v0.1.2");
        assert_eq!(snap.binary_release[0].summary, "知识库热修包");
    }

    #[test]
    fn inspects_multi_arch_and_flat_bin_layouts() {
        let dir = tempfile::tempdir().unwrap();
        // 无 bin/ 目录的纯提示词/脚本插件默认兼容当前宿主。
        let (targets, compat) = inspect_installed_bin_layout(dir.path());
        assert!(targets.is_empty());
        assert!(compat);

        // 仅含非宿主架构子目录时报告具体架构并标记不兼容。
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

        // 同时含当前宿主目标子目录时标记兼容并有序列出全部架构。
        if let Some(host) = crate::domain::download_mirrors::current_plugin_target_triple() {
            std::fs::create_dir_all(other.path().join("bin").join(host)).unwrap();
            let (targets, compat) = inspect_installed_bin_layout(other.path());
            assert!(compat);
            assert!(targets.contains(&host.to_string()));
            assert!(targets.contains(&alien_triple.to_string()));
        }
    }
}
