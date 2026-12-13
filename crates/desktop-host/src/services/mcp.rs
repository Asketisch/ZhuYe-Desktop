//! MCP 服务配置持久化、运行时启停、离线目录及资源/Prompt 列举服务（UI 无关）。

use serde::{Deserialize, Serialize};
use zhuye_config::{McpServerEntry, McpTransport};

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

pub use super::mcp_oauth::{
    McpOAuthStartParams, PendingMcpOAuthLogin, finish_mcp_oauth_login, has_mcp_oauth_token,
    logout_mcp_oauth, start_mcp_oauth_login,
};

/// 已配置的 MCP server（或插件携带的命名空间 server）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerInfo {
    pub name: String,
    pub transport: String,
    pub command: Option<String>,
    pub args: Vec<String>,
    pub url: Option<String>,
    pub running: bool,
    pub has_oauth_token: bool,
}

/// 离线精选 MCP 目录条目。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpCatalogEntry {
    pub id: String,
    pub name: String,
    pub description: String,
    pub category: String,
    pub command: String,
    pub args: Vec<String>,
    pub install_hint: String,
}

/// MCP 暴露的只读资源摘要。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpResourceInfo {
    pub server: String,
    pub name: String,
    pub uri: String,
    pub description: Option<String>,
    pub mime_type: Option<String>,
}

/// MCP 暴露的 Prompt 模板摘要。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpPromptInfo {
    pub server: String,
    pub name: String,
    pub description: Option<String>,
    pub arguments: Vec<String>,
}

/// 列出配置表及插件能力中的全部 MCP server 与当前运行态（合并用户态与插件态连接管理器）。
pub async fn list_mcp_servers(agent: &MinimalAgent) -> HostResult<Vec<McpServerInfo>> {
    let cfg = agent.inner.cfg.read().clone();
    let user_mgr = { agent.inner.mcp_manager.lock().clone() };
    let user_running: Vec<String> = match user_mgr {
        Some(m) => m.server_names().await,
        None => Vec::new(),
    };
    let plugin_mgr = agent
        .inner
        .plugin_runtime_context
        .lock()
        .as_ref()
        .map(|ctx| ctx.mcp.clone());
    let plugin_running: Vec<String> = match plugin_mgr {
        Some(m) => m.server_names().await,
        None => Vec::new(),
    };

    let mut out: Vec<McpServerInfo> = cfg
        .mcp_servers
        .servers
        .iter()
        .map(|(name, entry)| McpServerInfo {
            name: name.clone(),
            transport: transport_str(entry.transport).to_string(),
            command: entry.command.clone(),
            args: entry.args.clone().unwrap_or_default(),
            url: entry.url.clone(),
            running: user_running.iter().any(|r| r == name),
            has_oauth_token: entry.transport != McpTransport::Stdio && has_mcp_oauth_token(name),
        })
        .collect();
    for (_, caps) in super::plugins::plugin_capabilities(agent).await {
        for srv in &caps.mcp_servers {
            out.push(McpServerInfo {
                name: srv.scoped_name.clone(),
                transport: match srv.transport {
                    zhuye_plugin::capabilities::mcp::McpTransportKind::Stdio => "stdio",
                    zhuye_plugin::capabilities::mcp::McpTransportKind::Http => "http",
                }
                .to_string(),
                command: srv.config.command.clone(),
                args: srv.config.args.clone().unwrap_or_default(),
                url: srv.config.url.clone(),
                running: plugin_running.iter().any(|r| r == &srv.scoped_name)
                    || user_running.iter().any(|r| r == &srv.scoped_name),
                has_oauth_token: srv.transport
                    != zhuye_plugin::capabilities::mcp::McpTransportKind::Stdio
                    && has_mcp_oauth_token(&srv.scoped_name),
            });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// 列出内嵌精选 MCP 目录（过滤本地文件系统条目：工作区文件读写/检索已作为内置核心工具提供）。
pub fn mcp_catalog() -> Vec<McpCatalogEntry> {
    zhuye_mcp::catalog::registry::curated_catalog()
        .into_iter()
        .filter(|e| e.id != "filesystem")
        .map(|e| {
            let install_hint = zhuye_mcp::catalog::registry::install_hint(&e);
            McpCatalogEntry {
                id: e.id,
                name: e.name,
                description: e.description,
                category: e.category,
                command: e.command,
                args: e.args,
                install_hint,
            }
        })
        .collect()
}

/// 新增或更新 MCP server 并按最新配置重启对应实例。
pub async fn upsert_mcp_server(
    agent: &MinimalAgent,
    name: String,
    entry: McpServerEntry,
) -> HostResult<()> {
    validate_name(&name)?;
    let (existed, mcp_cfg) = crate::state::config_tx::mutate_config(
        agent,
        crate::state::config_tx::ReloadMode::PersistOnly,
        crate::state::config_tx::CatalogSync::ReconcileFromConfig,
        |cfg| {
            let existed = cfg.mcp_servers.servers.contains_key(&name);
            cfg.mcp_servers.servers.insert(name.clone(), entry);
            let shapes = cfg.mcp_server_configs().map_err(|e| HostError {
                msg: format!("invalid MCP server config: {e}"),
            })?;
            let shape = shapes
                .into_iter()
                .find(|s| s.name == name)
                .ok_or_else(|| HostError {
                    msg: format!("MCP server {name} not found after insert"),
                })?;
            Ok((existed, zhuye_mcp::McpServerConfig::from(shape)))
        },
    )
    .await?;

    let mgr = agent.inner.mcp_manager.lock().clone();
    if let Some(mgr) = mgr {
        if existed {
            crate::mcp::stop_one_server(&mgr, &agent.tools(), &agent.inner.mcp_tools, &name).await;
        }
        // 工具注册由 manager 对应的 lifecycle 转发器在 `Started` 分支完成。
        if let Err(e) = crate::mcp::start_one_server(&mgr, mcp_cfg).await {
            tracing::warn!(server = %name, error = %e, "MCP server failed to start");
        }
    }
    Ok(())
}

/// 删除配置中的 MCP server 并停止其运行实例（若已不存在则幂等成功）。
pub async fn delete_mcp_server(agent: &MinimalAgent, name: &str) -> HostResult<()> {
    let removed = crate::state::config_tx::mutate_config_checked(
        agent,
        crate::state::config_tx::ReloadMode::PersistOnly,
        crate::state::config_tx::CatalogSync::ReconcileFromConfig,
        |cfg| {
            if cfg.mcp_servers.servers.remove(name).is_none() {
                return Ok(crate::state::config_tx::TxStep::Unchanged(false));
            }
            Ok(crate::state::config_tx::TxStep::Commit(true))
        },
    )
    .await?;
    if !removed {
        return Ok(());
    }
    let mgr = agent.inner.mcp_manager.lock().clone();
    if let Some(mgr) = mgr {
        let tools = agent.tools();
        crate::mcp::stop_one_server(&mgr, &tools, &agent.inner.mcp_tools, name).await;
    }
    Ok(())
}

fn collect_all_mcp_managers(
    agent: &MinimalAgent,
) -> Vec<std::sync::Arc<zhuye_mcp::McpConnectionManager>> {
    let mut managers = Vec::new();
    if let Some(m) = agent.inner.mcp_manager.lock().clone() {
        managers.push(m);
    }
    if let Some(ctx) = agent.inner.plugin_runtime_context.lock().as_ref() {
        managers.push(ctx.mcp.clone());
    }
    managers
}

/// 查询当前已连接 MCP server（含用户配置与插件自带）暴露的全部资源（并发探测各服务）。
pub async fn list_mcp_resources(agent: &MinimalAgent) -> Vec<McpResourceInfo> {
    let mut pairs = Vec::new();
    for mgr in collect_all_mcp_managers(agent) {
        pairs.extend(mgr.server_peers().await);
    }
    let results = futures::future::join_all(
        pairs
            .into_iter()
            .map(|(server, peer)| async move { (server, peer.list_all_resources().await) }),
    )
    .await;
    let mut out = Vec::new();
    for (server, res) in results {
        if let Ok(resources) = res {
            for r in resources {
                out.push(McpResourceInfo {
                    server: server.clone(),
                    name: r.name.clone(),
                    uri: r.uri.clone(),
                    description: r.description.clone(),
                    mime_type: r.mime_type.clone(),
                });
            }
        }
    }
    out.sort_by(|a, b| (&a.server, &a.name).cmp(&(&b.server, &b.name)));
    out
}

/// 查询当前已连接 MCP server（含用户配置与插件自带）暴露的全部 Prompt 模板（并发探测各服务）。
pub async fn list_mcp_prompts(agent: &MinimalAgent) -> Vec<McpPromptInfo> {
    let mut pairs = Vec::new();
    for mgr in collect_all_mcp_managers(agent) {
        pairs.extend(mgr.server_peers().await);
    }
    let results = futures::future::join_all(
        pairs
            .into_iter()
            .map(|(server, peer)| async move { (server, peer.list_all_prompts().await) }),
    )
    .await;
    let mut out = Vec::new();
    for (server, res) in results {
        if let Ok(prompts) = res {
            for p in prompts {
                out.push(McpPromptInfo {
                    server: server.clone(),
                    name: p.name.clone(),
                    description: p.description.clone(),
                    arguments: p
                        .arguments
                        .as_ref()
                        .map(|args| args.iter().map(|a| a.name.clone()).collect())
                        .unwrap_or_default(),
                });
            }
        }
    }
    out.sort_by(|a, b| (&a.server, &a.name).cmp(&(&b.server, &b.name)));
    out
}

fn transport_str(t: McpTransport) -> &'static str {
    match t {
        McpTransport::Stdio => "stdio",
        McpTransport::Http => "http",
        McpTransport::Sse => "sse",
    }
}

pub fn validate_name(name: &str) -> HostResult<()> {
    if name.trim().is_empty() {
        return Err(HostError {
            msg: "MCP server name cannot be empty".into(),
        });
    }
    if name.contains('/') || name.contains('\\') || name.contains('\0') || name == ".." {
        return Err(HostError {
            msg: format!("MCP server name contains invalid characters: {name:?}"),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_catalog_and_name_validation_work() {
        let catalog = mcp_catalog();
        assert!(!catalog.is_empty());
        assert!(
            catalog.iter().all(|c| c.id != "filesystem"),
            "本地文件系统已是内置能力，不应出现在外部 MCP 目录"
        );
        assert!(validate_name("fs-tools").is_ok());
        assert!(validate_name("../bad").is_err());
    }

    #[tokio::test]
    async fn plugin_mcp_manager_uses_runtime_sync_and_exposes_running_state() {
        let agent = MinimalAgent::new_empty_isolated();
        let mgr = crate::mcp::new_plugin_mcp_manager(
            agent.tools(),
            agent.inner.mcp_elicitations.lock().clone(),
            agent.session_tx(),
        );
        assert!(mgr.has_runtime_sync());
        let servers = list_mcp_servers(&agent).await.unwrap();
        assert!(servers.is_empty());
    }
}
