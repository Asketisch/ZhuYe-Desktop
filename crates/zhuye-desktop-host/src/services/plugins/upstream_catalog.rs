//! 上游 `zhuye-agent/plugins/catalog.toml` 单一事实源（SSOT）解析器。
//!
//! 统一为桌面端官方预编译插件目录（`release_catalog` / `release_installer`）与
//! 内置门控插件说明（`bundled_catalog`）提供版本、默认发布 tag、目标架构与描述信息，
//! 消除上游与桌面宿主机双写元数据带来的漂移。

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Deserialize;

/// 编译期嵌入上游 `zhuye-agent/plugins/catalog.toml`。
const RAW_CATALOG_TOML: &str = include_str!("../../../../../zhuye-agent/plugins/catalog.toml");

/// 编译期嵌入预编译插件的 `plugin.toml`（版本以各清单文件为唯一来源）。
const EMBEDDED_RELEASE_MANIFESTS: &[(&str, &str)] = &[
    (
        "kms",
        include_str!("../../../../../zhuye-agent/plugins/kms/plugin.toml"),
    ),
    (
        "shell",
        include_str!("../../../../../zhuye-agent/plugins/shell/plugin.toml"),
    ),
    (
        "git-tools",
        include_str!("../../../../../zhuye-agent/plugins/git-tools/plugin.toml"),
    ),
    (
        "computer-use",
        include_str!("../../../../../zhuye-agent/plugins/computer-use/plugin.toml"),
    ),
    (
        "memory-distill",
        include_str!("../../../../../zhuye-agent/plugins/memory-distill/plugin.toml"),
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
    release_tag: Option<String>,
    #[serde(default)]
    targets: Vec<String>,
    #[serde(default)]
    has_zip: Option<bool>,
    #[serde(default)]
    has_universal: Option<bool>,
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

/// 来自上游 `catalog.toml` + `plugin.toml` 的预编译官方插件规格。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UpstreamReleasePlugin {
    pub name: String,
    pub fallback_version: String,
    pub release_tag: String,
    pub summary: String,
    pub capabilities: String,
    pub targets: Vec<String>,
    pub has_zip: bool,
    pub has_universal: bool,
    pub requires_model: bool,
}

/// 解析后的上游插件目录快照。
#[derive(Debug, Clone)]
pub(crate) struct UpstreamCatalogSnapshot {
    pub repo: String,
    pub binary_release: Vec<UpstreamReleasePlugin>,
    pub descriptions: HashMap<String, String>,
}

fn capabilities_summary(dir: &str) -> String {
    match dir {
        "kms" => "MCP + /kms".to_string(),
        "shell" => "MCP + /shell".to_string(),
        "git-tools" => "MCP + Hook + /git".to_string(),
        "computer-use" => "MCP + /computer-use".to_string(),
        "memory-distill" => "MCP + TurnSettled + /memory-review".to_string(),
        other => format!("MCP + /{other}"),
    }
}

fn clean_catalog_summary(raw: &str) -> String {
    raw.replace("**", "").trim().to_string()
}

pub(crate) fn parse_upstream_catalog(
    catalog_toml: &str,
    manifests: &[(&str, &str)],
) -> Result<UpstreamCatalogSnapshot, String> {
    let parsed: RawCatalog =
        toml::from_str(catalog_toml).map_err(|e| format!("解析 catalog.toml 失败: {e}"))?;

    let mut manifest_meta: HashMap<&str, (String, String)> = HashMap::new();
    for (dir, content) in manifests {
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

        if entry.kind == "binary-release" {
            let (manifest_name, ver) = manifest_meta
                .get(dir.as_str())
                .cloned()
                .unwrap_or_else(|| (dir.clone(), "0.1.0".to_string()));
            let release_tag = entry
                .release_tag
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("latest")
                .to_string();
            let requires_model = dir == "memory-distill";
            let has_universal = entry.has_universal.unwrap_or(true);
            let has_zip = entry.has_zip.unwrap_or(true);
            let capabilities = capabilities_summary(&dir);
            descriptions.insert(manifest_name.clone(), clean_summary.clone());
            binary_release.push(UpstreamReleasePlugin {
                name: manifest_name,
                fallback_version: ver,
                release_tag,
                summary: clean_summary,
                capabilities,
                targets: entry.targets,
                has_zip,
                has_universal,
                requires_model,
            });
        } else if !clean_summary.is_empty() {
            descriptions.insert(dir, clean_summary);
        }
    }

    let repo = parsed.repo.github.trim().to_string();
    Ok(UpstreamCatalogSnapshot {
        repo: if repo.is_empty() {
            "Asketisch/ZhuYe".to_string()
        } else {
            repo
        },
        binary_release,
        descriptions,
    })
}

/// 返回嵌入并解析后的上游插件目录单一事实源快照。
pub(crate) fn upstream_catalog() -> &'static UpstreamCatalogSnapshot {
    static SNAPSHOT: OnceLock<UpstreamCatalogSnapshot> = OnceLock::new();
    SNAPSHOT.get_or_init(|| {
        parse_upstream_catalog(RAW_CATALOG_TOML, EMBEDDED_RELEASE_MANIFESTS)
            .expect("嵌入的上游 zhuye-agent/plugins/catalog.toml 必须合法")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn embedded_catalog_covers_all_upstream_binary_release_plugins_on_disk() {
        let snap = upstream_catalog();
        assert_eq!(snap.repo, "Asketisch/ZhuYe");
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

        let disk_catalog =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../zhuye-agent/plugins/catalog.toml");
        let raw_disk = std::fs::read_to_string(&disk_catalog).expect("catalog.toml exists");
        let parsed: RawCatalog = toml::from_str(&raw_disk).expect("parse catalog");
        for entry in parsed
            .plugins
            .into_iter()
            .filter(|e| e.kind == "binary-release")
        {
            assert!(
                EMBEDDED_RELEASE_MANIFESTS
                    .iter()
                    .any(|(d, _)| *d == entry.dir),
                "上游新增了 binary-release 插件 `{}`，请同步添加到 EMBEDDED_RELEASE_MANIFESTS",
                entry.dir
            );
        }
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
}
