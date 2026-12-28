//! 官方独立插件仓库（`Asketisch/ZhuYe-Plugins`）动态索引解析、离线缓存与策展回退目录。
//!
//! 运行时从 `catalog` Release 拉取 `plugins-index.json`（按 `hosts` 含 `"desktop"`
//! 自动发现新插件并排除已有专属卡片的 `remote-connect`），同时维护
//! `$ZHUYE_HOME/cache/plugin-catalog/plugins-index.json` 原子磁盘缓存与零网络回退基线，
//! 不在编译期依赖 `zhuye-agent` 或 `ZhuYe-Plugins` 仓库源码。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::Deserialize;

use crate::persistence::write_atomic;

/// 默认官方插件独立仓库。
pub(crate) const DEFAULT_PLUGIN_REPO: &str = "Asketisch/ZhuYe-Plugins";
/// 存放 `plugins-index.json` 与校验和的滚动 Catalog Release Tag。
pub(crate) const DEFAULT_CATALOG_RELEASE_TAG: &str = "catalog";
/// Catalog Release 中的标准索引文件名。
pub(crate) const PLUGINS_INDEX_FILENAME: &str = "plugins-index.json";

/// 官方预编译插件支持的目标三元组清单（拒绝 `-universal` 聚合包）。
pub(crate) const SUPPORTED_PLUGIN_TARGETS: &[&str] = &[
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "x86_64-pc-windows-msvc",
    "aarch64-pc-windows-msvc",
];

#[derive(Debug, Default, Deserialize)]
struct RawPluginsIndex {
    #[cfg(test)]
    #[serde(default)]
    repo: String,
    #[serde(default)]
    catalog_release_tag: String,
    #[serde(default)]
    plugins: Vec<RawIndexPlugin>,
}

#[derive(Debug, Default, Deserialize)]
struct RawIndexPlugin {
    #[serde(default)]
    dir: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    hosts: Vec<String>,
    #[serde(default)]
    short_zh: String,
    #[serde(default)]
    short_en: String,
    #[serde(default)]
    summary_zh: String,
    #[serde(default)]
    summary_en: String,
    #[serde(default)]
    release_tag: Option<String>,
    #[serde(default)]
    targets: Vec<String>,
    #[serde(default)]
    has_zip: Option<bool>,
    #[serde(default)]
    requires_model: Option<bool>,
    #[serde(default)]
    binaries: Vec<String>,
}

/// 来自 `plugins-index.json` 或离线策展回退的官方可下载插件规格。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UpstreamReleasePlugin {
    pub name: String,
    pub fallback_version: String,
    pub release_tag: String,
    pub summary: String,
    pub capabilities: String,
    pub targets: Vec<String>,
    pub has_zip: bool,
    pub requires_model: bool,
}

/// 解析后的官方插件目录快照。
#[derive(Debug, Clone)]
pub(crate) struct UpstreamCatalogSnapshot {
    #[cfg(test)]
    pub repo: String,
    pub catalog_release_tag: String,
    pub binary_release: Vec<UpstreamReleasePlugin>,
    pub descriptions: HashMap<String, String>,
}

fn capabilities_summary(name: &str, binaries: &[String]) -> String {
    match name {
        "kms" => "MCP + /kms".to_string(),
        "shell" => "MCP + /shell".to_string(),
        "git-tools" => "MCP + Hook + /git".to_string(),
        "computer-use" => "MCP + /computer-use".to_string(),
        "memory-distill" => "MCP + TurnSettled + /memory-review".to_string(),
        "code-search" => "MCP + Skill + /code-search".to_string(),
        other if !binaries.is_empty() => format!("MCP + /{other}"),
        other => format!("Plugin · /{other}"),
    }
}

fn clean_catalog_summary(raw: &str) -> String {
    raw.replace("**", "").trim().to_string()
}

fn pick_summary(entry: &RawIndexPlugin) -> String {
    for cand in [
        entry.short_zh.as_str(),
        entry.summary_zh.as_str(),
        entry.short_en.as_str(),
        entry.summary_en.as_str(),
    ] {
        let cleaned = clean_catalog_summary(cand);
        if !cleaned.is_empty() {
            return cleaned;
        }
    }
    String::new()
}

/// 解析 `ZhuYe-Plugins` 发布的 `plugins-index.json`。
pub(crate) fn parse_plugins_index_json(
    index_json: &str,
) -> Result<UpstreamCatalogSnapshot, String> {
    let parsed: RawPluginsIndex = serde_json::from_str(index_json)
        .map_err(|e| format!("解析 plugins-index.json 失败: {e}"))?;

    let mut binary_release = Vec::new();
    let mut descriptions = HashMap::new();

    for entry in parsed.plugins {
        let dir = entry.dir.trim().to_string();
        let name = if entry.name.trim().is_empty() {
            dir.clone()
        } else {
            entry.name.trim().to_string()
        };
        if name.is_empty() {
            continue;
        }
        let clean_summary = pick_summary(&entry);
        if !clean_summary.is_empty() {
            descriptions.insert(name.clone(), clean_summary.clone());
            if !dir.is_empty() && dir != name {
                descriptions.insert(dir.clone(), clean_summary.clone());
            }
        }

        let host_compatible = entry.hosts.is_empty() || entry.hosts.iter().any(|h| h == "desktop");
        if !host_compatible {
            continue;
        }
        // `remote-connect` 在扩展中心拥有专属交互卡片，不进入通用 Release 插件列表以免重复展示。
        if name == "remote-connect" || dir == "remote-connect" {
            continue;
        }

        let is_downloadable_release = entry.kind == "binary-release"
            || (entry.release_tag.is_some()
                && !entry.targets.is_empty()
                && entry.kind != "remote-ext"
                && entry.kind != "builtin-metadata");
        if !is_downloadable_release {
            continue;
        }

        let ver = if entry.version.trim().is_empty() {
            "0.1.0".to_string()
        } else {
            entry.version.trim().to_string()
        };
        let release_tag = entry
            .release_tag
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{name}-v{ver}"));
        let requires_model = entry
            .requires_model
            .unwrap_or_else(|| name == "memory-distill");
        let has_zip = entry.has_zip.unwrap_or(true);
        let capabilities = capabilities_summary(&name, &entry.binaries);

        binary_release.push(UpstreamReleasePlugin {
            name,
            fallback_version: ver,
            release_tag,
            summary: clean_summary,
            capabilities,
            targets: entry.targets,
            has_zip,
            requires_model,
        });
    }

    #[cfg(test)]
    let repo = parsed.repo.trim();
    let catalog_release_tag = parsed.catalog_release_tag.trim();
    Ok(UpstreamCatalogSnapshot {
        #[cfg(test)]
        repo: if repo.is_empty() {
            DEFAULT_PLUGIN_REPO.to_string()
        } else {
            repo.to_string()
        },
        catalog_release_tag: if catalog_release_tag.is_empty() {
            DEFAULT_CATALOG_RELEASE_TAG.to_string()
        } else {
            catalog_release_tag.to_string()
        },
        binary_release,
        descriptions,
    })
}

fn all_six_targets() -> Vec<String> {
    SUPPORTED_PLUGIN_TARGETS
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

fn windows_x64_only_targets() -> Vec<String> {
    vec![
        "aarch64-apple-darwin".to_string(),
        "x86_64-apple-darwin".to_string(),
        "x86_64-unknown-linux-gnu".to_string(),
        "aarch64-unknown-linux-gnu".to_string(),
        "x86_64-pc-windows-msvc".to_string(),
    ]
}

fn release_spec(
    name: &str,
    summary: &str,
    capabilities: &str,
    targets: Vec<String>,
    requires_model: bool,
) -> UpstreamReleasePlugin {
    UpstreamReleasePlugin {
        name: name.to_string(),
        fallback_version: "0.1.0".to_string(),
        release_tag: format!("{name}-v0.1.0"),
        summary: summary.to_string(),
        capabilities: capabilities.to_string(),
        targets,
        has_zip: true,
        requires_model,
    }
}

/// 纯静态离线策展回退目录：仅当远端 `catalog` 与磁盘缓存均不可用时兜底。
pub(crate) fn curated_offline_catalog() -> &'static UpstreamCatalogSnapshot {
    static SNAPSHOT: OnceLock<UpstreamCatalogSnapshot> = OnceLock::new();
    SNAPSHOT.get_or_init(|| {
        let specs = vec![
            release_spec(
                "kms",
                "本地知识库管理（Wiki CRUD / /dream 会话挖掘 / BM25 检索）",
                "MCP + /kms",
                all_six_targets(),
                false,
            ),
            release_spec(
                "shell",
                "常驻后台 Shell 会话池（启动、增量读取、stdin 写入、整树终止）",
                "MCP + /shell",
                all_six_targets(),
                false,
            ),
            release_spec(
                "git-tools",
                "Git 增强工作流与安全提交护栏（Diff 分析、冲突诊断、PreToolUse 拦截）",
                "MCP + Hook + /git",
                all_six_targets(),
                false,
            ),
            release_spec(
                "computer-use",
                "桌面截图与键鼠自动化（xcap / enigo；需要系统辅助功能与屏幕录制权限）",
                "MCP + /computer-use",
                all_six_targets(),
                false,
            ),
            release_spec(
                "memory-distill",
                "异步记忆提炼（独立本地 1.2B LFM GGUF 模型 + TurnSettled 自动沉淀 + /memory-review）",
                "MCP + TurnSettled + /memory-review",
                windows_x64_only_targets(),
                true,
            ),
            release_spec(
                "code-search",
                "持久化代码索引检索（兼容 coidx）：远程共享索引与本机 trigram/符号检索",
                "MCP + Skill + /code-search",
                all_six_targets(),
                false,
            ),
        ];

        let mut descriptions: HashMap<String, String> = specs
            .iter()
            .map(|s| (s.name.clone(), s.summary.clone()))
            .collect();
        for (k, v) in [
            ("web-search", "联网搜索与网页内容抓取工具"),
            ("notebook", "Jupyter `.ipynb` 笔记本单元读取、编辑与插入工具"),
            ("smart-switch", "按意图强度自动切换快慢思考模型"),
            ("goal-queue", "目标驱动后台任务队列与自动续跑编排"),
            ("verify-hooks", "代码修改后自动触发测试与构建验证钩子"),
            ("lsp", "集成语言服务器诊断、跳转定义与引用查询"),
            ("model-routing", "多模型供应商自动故障转移与意图路由器"),
            ("background-watch", "定时触发与无唤醒守护监听任务"),
        ] {
            descriptions.insert(k.to_string(), v.to_string());
        }

        UpstreamCatalogSnapshot {
            #[cfg(test)]
            repo: DEFAULT_PLUGIN_REPO.to_string(),
            catalog_release_tag: DEFAULT_CATALOG_RELEASE_TAG.to_string(),
            binary_release: specs,
            descriptions,
        }
    })
}

/// 默认磁盘缓存路径：`$ZHUYE_HOME/cache/plugin-catalog/plugins-index.json`。
pub(crate) fn default_catalog_cache_path() -> PathBuf {
    zhuye_config::paths::data_path_or_relative(&["cache", "plugin-catalog", PLUGINS_INDEX_FILENAME])
}

/// 从磁盘缓存读取并解析 `plugins-index.json`。
pub(crate) fn load_cached_catalog(cache_path: &Path) -> Option<UpstreamCatalogSnapshot> {
    let raw = std::fs::read_to_string(cache_path).ok()?;
    parse_plugins_index_json(&raw).ok()
}

/// 将经校验的 `plugins-index.json` 原子写入磁盘缓存。
pub(crate) fn save_catalog_cache(cache_path: &Path, json_str: &str) {
    if let Some(parent) = cache_path.parent()
        && std::fs::create_dir_all(parent).is_err()
    {
        return;
    }
    let _ = write_atomic(cache_path, json_str.as_bytes());
}

/// 按“有效磁盘缓存 → 纯静态策展兜底”返回插件目录（供单元测试校验缓存与兜底回退优先级）。
#[cfg(test)]
pub(crate) fn load_cached_or_curated_catalog(cache_path: Option<&Path>) -> UpstreamCatalogSnapshot {
    if let Some(path) = cache_path
        && let Some(cached) = load_cached_catalog(path)
    {
        return cached;
    }
    curated_offline_catalog().clone()
}

/// 探测已安装插件目录 `bin/` 下的多架构目标子目录与当前宿主兼容性。
pub(crate) fn inspect_installed_bin_layout(install_path: &Path) -> (Vec<String>, bool) {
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
#[path = "upstream_catalog_tests.rs"]
mod tests;
