//! `code-search` 代码索引检索插件（兼容 coidx）宿主管理、配置校验与一键安装。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use zhuye_code_search::config::{
    BootTarget, EnvSnapshot, PLUGIN_CONFIG_ENV, PluginMode, UPSTREAM_MCP_BIN, resolve_boot_target,
    resolve_config, validate_base_url,
};
use zhuye_plugin::manifest::PluginManifest;
use zhuye_plugin::{PluginId, PluginScope};

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

use super::bundled_catalog::lookup_plugin_config_value;
use super::code_search_shim::{
    COIDX_BUILD_BIN, EMBEDDED_PLUGIN_TOML, build_shim_from_submodule, detect_installed_mcp_target,
    discover_prebuilt_shim, exe_file_name, find_submodule_manifest, is_desktop_cli_executable,
    stage_code_search_bundle,
};
use super::load_plugin_manager;
use super::upstream_catalog::upstream_catalog;

pub use super::code_search_shim::run_code_search_stdio_shim;

/// `code-search` 代码索引检索插件的桌面宿主状态快照。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeSearchStatusSnapshot {
    pub version: String,
    pub description: String,
    pub capabilities: String,
    pub installed_id: Option<String>,
    pub installed_version: Option<String>,
    pub enabled: bool,
    pub install_path: Option<String>,
    /// `"binary"` / `"desktop-cli"` / `None`。
    pub shim_mode: Option<String>,
    pub shim_path: Option<String>,
    pub shim_ready: bool,
    pub source_build_available: bool,
    pub configured_mode: String,
    /// `"remote"` / `"local"` / `"degraded"`。
    pub effective_mode: String,
    pub remote_url: Option<String>,
    pub index_dir: String,
    pub coidx_mcp_path: Option<String>,
    pub coidx_build_path: Option<String>,
    pub status_message: String,
}

impl Default for CodeSearchStatusSnapshot {
    fn default() -> Self {
        Self {
            version: "0.1.0".to_string(),
            description: String::new(),
            capabilities: "MCP + Skill + /code-search".to_string(),
            installed_id: None,
            installed_version: None,
            enabled: false,
            install_path: None,
            shim_mode: None,
            shim_path: None,
            shim_ready: false,
            source_build_available: false,
            configured_mode: "auto".to_string(),
            effective_mode: "degraded".to_string(),
            remote_url: None,
            index_dir: String::new(),
            coidx_mcp_path: None,
            coidx_build_path: None,
            status_message: String::new(),
        }
    }
}

fn build_code_search_env_snapshot(
    raw_cfg: Option<&Value>,
    shim_probe_path: Option<&Path>,
) -> EnvSnapshot {
    let mut snap = EnvSnapshot::from_process();
    snap.fallback_data_dir = Some(zhuye_config::paths::data_path_or_relative(&[]));
    snap.self_exe = shim_probe_path.map(Path::to_path_buf);
    if let Ok(manifest) = toml::from_str::<PluginManifest>(EMBEDDED_PLUGIN_TOML)
        && let Ok(resolved) = zhuye_plugin::resolve_plugin_config(&manifest, raw_cfg)
    {
        snap.vars
            .insert(PLUGIN_CONFIG_ENV.to_string(), resolved.to_string());
    } else if let Some(val) = raw_cfg {
        snap.vars
            .insert(PLUGIN_CONFIG_ENV.to_string(), val.to_string());
    }
    snap
}

/// 查询 `code-search` 插件安装状态、配置生效模式（Remote / Local / Degraded）及 `coidx` 探测摘要。
pub async fn code_search_status(agent: &MinimalAgent) -> CodeSearchStatusSnapshot {
    let meta = upstream_catalog()
        .binary_local
        .iter()
        .find(|p| p.name == "code-search")
        .cloned();
    let version = meta
        .as_ref()
        .map_or_else(|| "0.1.0".to_string(), |m| m.version.clone());
    let description = meta
        .as_ref()
        .map(|m| m.summary.clone())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "持久化代码索引检索（兼容 coidx HTTP/MCP）".to_string());
    let capabilities = meta.map_or_else(
        || "MCP + Skill + /code-search".to_string(),
        |m| m.capabilities,
    );

    let cfg = agent.inner.cfg.read().clone();
    let enabled_set: std::collections::HashSet<String> = cfg
        .plugins
        .enabled_plugins
        .iter()
        .filter_map(|id| PluginId::parse_user_input(id).ok().map(|p| p.to_string()))
        .collect();
    let installed_entry = load_plugin_manager().ok().and_then(|mgr| {
        mgr.list_with_enabled(&enabled_set)
            .into_iter()
            .find(|(id, _, _)| id.name() == "code-search")
            .map(|(id, entry, en)| (id.as_str().to_string(), entry, en))
    });

    let raw_cfg = installed_entry
        .as_ref()
        .and_then(|(id, _, _)| lookup_plugin_config_value(&cfg.plugins.config, id))
        .or_else(|| lookup_plugin_config_value(&cfg.plugins.config, "code-search"));

    let install_path = installed_entry
        .as_ref()
        .map(|(_, e, _)| e.install_path.clone());
    let (shim_mode, installed_shim_path, installed_ready) = install_path
        .as_deref()
        .map(detect_installed_mcp_target)
        .unwrap_or((None, None, false));
    let prebuilt_shim = discover_prebuilt_shim(agent, install_path.as_deref());
    let probe_shim_path = installed_shim_path
        .as_deref()
        .map(PathBuf::from)
        .or_else(|| prebuilt_shim.clone());

    let env_snap = build_code_search_env_snapshot(raw_cfg.as_ref(), probe_shim_path.as_deref());
    let resolved_cfg = resolve_config(&env_snap);
    let configured_mode = resolved_cfg
        .as_ref()
        .map_or("auto", |c| c.mode.as_str())
        .to_string();
    let index_dir = resolved_cfg
        .as_ref()
        .map(|c| c.index_dir.display().to_string())
        .unwrap_or_else(|_| {
            zhuye_config::paths::data_path_or_relative(&["code-search", "index"])
                .display()
                .to_string()
        });

    let (effective_mode, remote_url, coidx_mcp_path, coidx_build_path, status_message) =
        match resolve_boot_target(&env_snap) {
            BootTarget::Remote(rc) => (
                "remote".to_string(),
                Some(rc.base_url.clone()),
                None,
                None,
                format!("Remote HTTP 就绪：{}", rc.base_url),
            ),
            BootTarget::Local {
                bin_path,
                index_dir,
                ..
            } => {
                let build_bin = bin_path
                    .parent()
                    .map(|p| p.join(exe_file_name(COIDX_BUILD_BIN)))
                    .filter(|p| p.is_file());
                (
                    "local".to_string(),
                    None,
                    Some(bin_path.display().to_string()),
                    build_bin.map(|p| p.display().to_string()),
                    format!("Local coidx 就绪（索引目录 {}）", index_dir.display()),
                )
            }
            BootTarget::Degraded(reason) => (
                "degraded".to_string(),
                resolved_cfg.ok().and_then(|c| c.base_url),
                None,
                None,
                reason.message(),
            ),
        };

    let (shim_mode, shim_path, shim_ready) = if installed_entry.is_some() {
        (shim_mode, installed_shim_path, installed_ready)
    } else if let Some(p) = prebuilt_shim {
        (
            Some("binary".to_string()),
            Some(p.display().to_string()),
            true,
        )
    } else if let Ok(exe) = std::env::current_exe()
        && is_desktop_cli_executable(&exe)
    {
        (
            Some("desktop-cli".to_string()),
            Some(exe.display().to_string()),
            true,
        )
    } else {
        (None, None, false)
    };

    CodeSearchStatusSnapshot {
        version,
        description,
        capabilities,
        installed_id: installed_entry.as_ref().map(|(id, _, _)| id.clone()),
        installed_version: installed_entry.as_ref().map(|(_, e, _)| e.version.clone()),
        enabled: installed_entry.is_some_and(|(_, _, en)| en),
        install_path: install_path.map(|p| p.display().to_string()),
        shim_mode,
        shim_path,
        shim_ready,
        source_build_available: find_submodule_manifest(agent).is_some(),
        configured_mode,
        effective_mode,
        remote_url,
        index_dir,
        coidx_mcp_path,
        coidx_build_path,
        status_message,
    }
}

/// 校验 `[plugins.config.code-search]` 中的 `mode` 与 `base_url` 语义。
pub(crate) fn validate_code_search_user_config(values: &Value) -> HostResult<Value> {
    let mut normalized = values.clone();
    let Some(obj) = normalized.as_object_mut() else {
        return Err(HostError {
            msg: "code-search config must be a JSON object".into(),
        });
    };
    if let Some(raw_mode) = obj.get("mode").and_then(Value::as_str) {
        let parsed = PluginMode::parse(raw_mode).map_err(|e| HostError { msg: e.to_string() })?;
        obj.insert(
            "mode".to_string(),
            Value::String(parsed.as_str().to_string()),
        );
    }
    if let Some(raw_url) = obj.get("base_url").and_then(Value::as_str) {
        let trimmed = raw_url.trim();
        if trimmed.is_empty() {
            obj.remove("base_url");
        } else {
            let clean = validate_base_url(trimmed).map_err(|e| HostError { msg: e.to_string() })?;
            obj.insert("base_url".to_string(), Value::String(clean));
        }
    }
    Ok(normalized)
}

/// 一键安装并可选启用上游 `code-search` 插件（优先复用或源码编译独立 shim，桌面发布包回退内嵌 `--mcp-code-search` 入口）。
pub async fn install_code_search_plugin(
    agent: &MinimalAgent,
    coidx_bin_dir: Option<&Path>,
    auto_enable: bool,
) -> HostResult<String> {
    let built = if let Some(prebuilt) = discover_prebuilt_shim(agent, None) {
        Some(prebuilt)
    } else if let Some(manifest) = find_submodule_manifest(agent) {
        Some(build_shim_from_submodule(&manifest).await?)
    } else {
        None
    };
    install_code_search_from_shim(agent, built.as_deref(), coidx_bin_dir, auto_enable).await
}

/// 使用指定 shim 二进制（或当 `shim_bin` 为空时使用 `zhuye-desktop --mcp-code-search` 入口）暂存并安装 `code-search`。
pub async fn install_code_search_from_shim(
    agent: &MinimalAgent,
    shim_bin: Option<&Path>,
    coidx_bin_dir: Option<&Path>,
    auto_enable: bool,
) -> HostResult<String> {
    let (_stage, root) = stage_code_search_bundle(shim_bin, coidx_bin_dir)?;
    super::marketplace_ops::install_plugin_archive(
        agent,
        &root,
        "inline",
        PluginScope::User,
        auto_enable,
    )
    .await
}

/// 绑定本机 `coidx` 工具链目录至 `[plugins.config.code-search].bin_dir` 并热重载运行时。
pub async fn bind_coidx_bin_dir(
    agent: &MinimalAgent,
    dir: &Path,
) -> HostResult<CodeSearchStatusSnapshot> {
    let mcp = dir.join(exe_file_name(UPSTREAM_MCP_BIN));
    if !mcp.is_file() {
        return Err(HostError {
            msg: format!(
                "目录 {} 下未找到 {}，请选择包含 coidx 二进制的发布目录",
                dir.display(),
                exe_file_name(UPSTREAM_MCP_BIN)
            ),
        });
    }
    let cur = code_search_status(agent).await;
    let key = cur
        .installed_id
        .clone()
        .unwrap_or_else(|| "code-search@inline".to_string());
    let mut cfg_obj = lookup_plugin_config_value(&agent.inner.cfg.read().plugins.config, &key)
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    cfg_obj.insert(
        "bin_dir".to_string(),
        Value::String(dir.display().to_string()),
    );
    super::save_plugin_config(agent, key, Value::Object(cfg_obj)).await?;
    Ok(code_search_status(agent).await)
}
