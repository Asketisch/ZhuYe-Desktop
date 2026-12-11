//! LSP 运行时开关、文件预热与诊断查询服务（UI 无关）。

use std::str::FromStr;

use lsp_types::Uri;
use serde::Serialize;

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

/// LSP 当前状态（camelCase 出线）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LspStatus {
    pub enabled: bool,
    pub servers: Vec<String>,
    pub diagnostics: LspDiagnosticCounts,
}

/// 诊断聚合计数（camelCase 出线）。
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LspDiagnosticCounts {
    pub documents: usize,
    pub count: usize,
    pub status_line: String,
}

/// 单条诊断（1-based 行/列）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LspDiagnostic {
    pub line: u32,
    pub column: u32,
    pub end_line: u32,
    pub end_column: u32,
    pub severity: String,
    pub message: String,
    pub source: Option<String>,
    pub code: Option<String>,
}

/// 文件预热结果。
#[derive(Debug, Clone, Serialize)]
pub struct LspWarmupResult {
    pub warmed: bool,
    pub server: Option<String>,
}

/// 读取当前 LSP 状态快照。
pub async fn lsp_status(agent: &MinimalAgent) -> LspStatus {
    let mgr = agent.inner.lsp_manager.lock().clone();
    match mgr {
        Some(m) => {
            let reg = m.diagnostics();
            LspStatus {
                enabled: true,
                servers: m.server_names().await,
                diagnostics: LspDiagnosticCounts {
                    documents: reg.document_count(),
                    count: reg.diagnostic_count(),
                    status_line: reg.status_line(),
                },
            }
        }
        None => LspStatus {
            enabled: false,
            servers: vec![],
            diagnostics: LspDiagnosticCounts::default(),
        },
    }
}

/// 开启或关闭按工作区作用域的 LSP 运行时。
pub async fn lsp_set_enabled(agent: &MinimalAgent, enabled: bool) -> HostResult<LspStatus> {
    let _lifecycle = agent.inner.lsp_lifecycle_lock.lock().await;
    if enabled {
        if agent.read_cfg(|cfg| cfg.plugins.is_disabled("lsp")) {
            return Err(HostError {
                msg: "lsp plugin is disabled via [plugins].disabled_plugins; remove 'lsp' from that list to enable LSP".into(),
            });
        }
        if agent.read_cfg(|cfg| {
            cfg.plugins.profile == zhuye_protocol::PluginProfile::Pure
                && !cfg.plugins.is_enabled("lsp")
        }) {
            return Err(HostError {
                msg: "lsp plugin is disabled under [plugins].profile = \"pure\"; add 'lsp' to enabled_plugins or switch to 'standard' profile".into(),
            });
        }
        if agent.inner.lsp_manager.lock().is_none() {
            let cfg = agent.cfg_snapshot();
            crate::lsp_runtime::bootstrap_lsp(agent, &cfg)
                .await
                .map_err(|msg| HostError { msg })?;
        }
    } else {
        let mgr = agent.inner.lsp_manager.lock().take();
        if let Some(mgr) = mgr {
            agent.tools().unregister("lsp");
            mgr.shutdown().await;
        }
    }
    Ok(lsp_status(agent).await)
}

/// 预热指定文件（对匹配的 LSP server 发送 `didOpen`）。
pub async fn lsp_warmup(agent: &MinimalAgent, path: &str) -> HostResult<LspWarmupResult> {
    let mgr = agent.inner.lsp_manager.lock().clone();
    let Some(mgr) = mgr else {
        return Ok(LspWarmupResult {
            warmed: false,
            server: None,
        });
    };
    let abs = super::files::resolve_under_workspace(&agent.workspace(), path)?;
    let handles = mgr.all_handles().await;
    if handles.is_empty() {
        return Ok(LspWarmupResult {
            warmed: false,
            server: None,
        });
    }
    let workspace = agent.workspace();
    let Some(route) =
        zhuye_lsp::session::matching::pick_server_for(&abs, &workspace, &handles, None)
    else {
        return Ok(LspWarmupResult {
            warmed: false,
            server: None,
        });
    };
    let client = mgr
        .get_client(&route.server_name)
        .await
        .ok_or_else(|| HostError {
            msg: format!("lsp server {} disappeared during warmup", route.server_name),
        })?;
    let uri = file_uri(&abs)?;
    client
        .ensure_open(&abs, &uri, &route.language_id)
        .await
        .map_err(|e| HostError {
            msg: format!("lsp warmup: {e}"),
        })?;
    Ok(LspWarmupResult {
        warmed: true,
        server: Some(route.server_name),
    })
}

/// 查询某文件已缓存的被动诊断列表。
pub async fn lsp_diagnostics(agent: &MinimalAgent, path: &str) -> HostResult<Vec<LspDiagnostic>> {
    let mgr = agent.inner.lsp_manager.lock().clone();
    let Some(mgr) = mgr else {
        return Ok(Vec::new());
    };
    let abs = super::files::resolve_under_workspace(&agent.workspace(), path)?;
    let uri = file_uri(&abs)?;
    let reg = mgr.diagnostics();
    Ok(reg
        .get(&uri)
        .into_iter()
        .map(|d| LspDiagnostic {
            line: d.range.start.line + 1,
            column: d.range.start.character + 1,
            end_line: d.range.end.line + 1,
            end_column: d.range.end.character + 1,
            severity: severity_str(d.severity).to_string(),
            message: d.message,
            source: d.source,
            code: d.code.map(|c| match c {
                lsp_types::NumberOrString::Number(n) => n.to_string(),
                lsp_types::NumberOrString::String(s) => s,
            }),
        })
        .collect())
}

fn severity_str(s: Option<lsp_types::DiagnosticSeverity>) -> &'static str {
    use lsp_types::DiagnosticSeverity;
    match s {
        Some(DiagnosticSeverity::ERROR) => "error",
        Some(DiagnosticSeverity::WARNING) => "warning",
        Some(DiagnosticSeverity::INFORMATION) => "info",
        Some(DiagnosticSeverity::HINT) => "hint",
        _ => "info",
    }
}

fn file_uri(path: &std::path::Path) -> HostResult<Uri> {
    let url = url::Url::from_file_path(path).map_err(|()| HostError {
        msg: "file:// conversion failed (path not absolute)".into(),
    })?;
    Uri::from_str(url.as_str()).map_err(|e| HostError {
        msg: format!("uri parse: {e}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_uri_validates_absolute_paths() {
        let abs = std::env::temp_dir().join("lsp test").join("main.rs");
        let uri = file_uri(&abs).unwrap();
        assert!(!uri.as_str().contains(' '));
        assert!(file_uri(std::path::Path::new("rel/path.rs")).is_err());
    }
}
