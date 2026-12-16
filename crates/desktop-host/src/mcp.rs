//! MCP 运行时接入(阶段 3d)。
//!
//! 参照 `ZhuYe/crates/runtime/exec/src/bootstrap.rs` 的 `bootstrap_m6`,
//! 但把 lifecycle event 推到 MinimalAgent 的 session broadcast(单一事件通道,
//! 前端 dispatcher 按 msg.type 分发)。LSP 同期接入在 `lsp_runtime.rs`
//! (为守 500 行文件预算拆出),工具注册所有权在 `mcp_tools.rs`。
//!
//! 设计:
//! - 读 `cfg.mcp_server_configs()`;
//! - 配置为空或非法 → warn + 跳过(单 server 错不阻塞 agent 启动);
//! - `McpConnectionManager` 的 internal lifecycle event 经后台 task 转成
//!   `EventMsg::McpServerStarted/Failed` / `McpElicitation` / ToolsChanged
//!   注册表同步,通过 `MinimalAgent::subscribe_session` 的 broadcast 反向
//!   推送(用 MinimalAgent 暴露的 session_tx 句柄);
//! - elicitation 请求登记进会话级等待表并带 TTL 兜底:到期未获宿主裁决按
//!   `cancel` 了结(fail-closed,请求不会永久挂在 MCP 连接上);
//! - MCP 工具按服务追踪注册所有权(`mcp_tools::McpTools`),避免卸载 /
//!   清单刷新时误删其他工具。
//!
//! manager 与工具调用通道由 MinimalAgent 持有，供运行时 MCP 管理命令使用。

use std::collections::HashSet;
use std::sync::Arc;

use zhuye_config::ZhuyeConfig;
use zhuye_mcp::{McpConnectionManager, McpLifecycleEvent, McpServerConfig, McpToolAdapter};
use zhuye_protocol::{EVENT_ID_NONE, Event, EventMsg, McpElicitationResponse};
use zhuye_tools::{McpElicitationWaiters, ToolRegistry};

pub use crate::mcp_tools::McpTools;

/// bootstrap MCP servers + 返回 manager 句柄(供热重载)。
///
/// `session_tx` = MinimalAgent 的 session broadcast sender;lifecycle event
/// 经它推给所有前端订阅者。
pub async fn bootstrap_mcp(
    agent: &crate::state::MinimalAgent,
    cfg: &ZhuyeConfig,
    tools: Arc<ToolRegistry>,
    session_tx: impl Into<crate::state::GlobalEventTx>,
) -> (Arc<McpConnectionManager>, tokio::sync::mpsc::Sender<Event>) {
    let session_tx = session_tx.into();
    let configs = match cfg.mcp_server_configs() {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!(error = %e, "MCP config invalid; skipping all MCP servers");
            Vec::new()
        }
    };

    let (internal_tx, internal_rx) = tokio::sync::mpsc::channel::<McpLifecycleEvent>(32);
    let manager = Arc::new(McpConnectionManager::new(internal_tx));

    // MCP 工具调用事件:adapter execute 完成后 emit `McpToolInvoked`
    // (upstream v1.3 起 from_descriptor 需要 event_tx)。mpsc → broadcast
    // 转发,前端按 msg.type 分发即可看到工具调用记录。
    // (clone 必须在 lifecycle forwarder move session_tx 之前。)
    let (invoked_tx, mut invoked_rx) = tokio::sync::mpsc::channel::<Event>(64);
    let invoked_forward = session_tx.clone();
    tokio::spawn(async move {
        while let Some(ev) = invoked_rx.recv().await {
            let _ = invoked_forward.send(ev);
        }
    });

    // 后台 task:internal lifecycle event → protocol Event → session broadcast。
    // elicitation 等待表 + ToolsChanged 注册表同步挂在用户 MCP 路径上。
    spawn_mcp_lifecycle_forwarder(
        internal_rx,
        session_tx,
        McpLifecycleDeps::new(
            agent.inner.mcp_elicitations.lock().clone(),
            Some(McpToolsSync {
                registry: tools.clone(),
                ownership: agent.inner.mcp_tools.clone(),
                manager: manager.clone(),
                invoked_tx: Some(invoked_tx.clone()),
            }),
        ),
    );

    // 释放配置读锁后再并发启动各 MCP server，避免阻塞配置写事务及串行化慢启服务。
    for cfg_shape in &configs {
        let mut mcp_cfg: McpServerConfig = McpServerConfig::from(cfg_shape.clone());
        crate::shell_env::inject_effective_path(&mut mcp_cfg.env);
        let mgr = manager.clone();
        let inner = agent.inner.clone();
        let expected = cfg.mcp_servers.servers.get(&cfg_shape.name).cloned();
        tokio::spawn(async move {
            let still_matches = {
                let _config = inner.config_write_lock.lock().await;
                inner.cfg.read().mcp_servers.servers.get(&mcp_cfg.name) == expected.as_ref()
            };
            if !still_matches {
                return;
            }
            if let Err(error) = start_one_server(&mgr, mcp_cfg.clone()).await {
                tracing::warn!(server = %mcp_cfg.name, %error, "MCP server failed to start");
            }
        });
    }

    tracing::info!(
        mcp_servers = configs.len(),
        "MCP bootstrap: spawning start tasks"
    );
    (manager, invoked_tx)
}

/// 构造供插件挂载运行时使用的 MCP 连接管理器（启用 `with_runtime_sync`：串行注册表对账、
/// `ToolsChanged` 热刷新、`Elicitation` 宿主弹窗及 `McpToolInvoked` 遥测转发）。
pub fn new_plugin_mcp_manager(
    tools: Arc<ToolRegistry>,
    elicitations: McpElicitationWaiters,
    session_tx: impl Into<crate::state::GlobalEventTx>,
) -> Arc<McpConnectionManager> {
    let session_tx = session_tx.into();
    let (host_event_tx, mut host_event_rx) = tokio::sync::mpsc::channel::<Event>(64);
    tokio::spawn(async move {
        while let Some(ev) = host_event_rx.recv().await {
            let _ = session_tx.send(ev);
        }
    });
    McpConnectionManager::with_runtime_sync(zhuye_mcp::McpRuntimeSyncOptions {
        tools,
        elicitation_waiters: Some(elicitations),
        host_event_tx: Some(host_event_tx),
        on_tools_synced: None,
    })
}

/// 运行时启动**单个** MCP server。
///
/// 与 `bootstrap_mcp` 的逐 server 启动路径同款:只负责启动,工具注册由
/// manager 对应的 lifecycle 转发器在 `Started` 分支完成 —— 启动任务各自
/// 注册会与 `ToolsChanged` 并发互踩(按过期快照把刚下线的工具复活)。
///
/// 返回启动快照里的工具全名列表;启动失败 → `Err(原因)`。
pub async fn start_one_server(
    manager: &Arc<McpConnectionManager>,
    cfg: McpServerConfig,
) -> Result<Vec<String>, String> {
    let handle = manager.start_server(cfg).await.map_err(|e| e.to_string())?;
    Ok(handle
        .tools
        .iter()
        .map(|desc| desc.full_name.clone())
        .collect())
}

/// 运行时停止单个 MCP server 并反注册其工具。
///
/// 返回被反注册的工具全名列表;server 未在跑 → `Ok(vec![])`(幂等)。
pub async fn stop_one_server(
    manager: &Arc<McpConnectionManager>,
    tools: &Arc<ToolRegistry>,
    ownership: &McpTools,
    name: &str,
) -> Vec<String> {
    let Some(_) = manager.stop_server(name).await else {
        return Vec::new();
    };
    ownership.remove(tools, name)
}

/// `[mcp_servers]` 配置段热重载：增量停止已删除/变更的服务并重启新增/变更服务。
pub(crate) async fn reload_user_mcp(
    agent: &crate::state::MinimalAgent,
    new_cfg: &ZhuyeConfig,
) -> Result<(), String> {
    let Some(manager) = agent.inner.mcp_manager.lock().clone() else {
        return Ok(());
    };
    let shapes = new_cfg
        .mcp_server_configs()
        .map_err(|e| format!("MCP config invalid on reload: {e}"))?;
    let new_configs: Vec<zhuye_mcp::McpServerConfig> = shapes
        .into_iter()
        .map(|shape| {
            let mut cfg = zhuye_mcp::McpServerConfig::from(shape);
            crate::shell_env::inject_effective_path(&mut cfg.env);
            cfg
        })
        .collect();
    let tools = agent.tools();
    let mcp_tools = agent.inner.mcp_tools.clone();
    manager
        .reload(new_configs, |server, _tool_names| {
            mcp_tools.remove(&tools, server);
        })
        .await
        .map(|_| ())
        .map_err(|e| format!("mcp reload: {e}"))
}

fn transport_mirror(transport: zhuye_mcp::McpTransport) -> zhuye_protocol::McpTransportMirror {
    match transport {
        zhuye_mcp::McpTransport::Stdio => zhuye_protocol::McpTransportMirror::Stdio,
        zhuye_mcp::McpTransport::Http => zhuye_protocol::McpTransportMirror::Http,
        zhuye_mcp::McpTransport::Sse => zhuye_protocol::McpTransportMirror::Sse,
    }
}

/// MCP elicitation 默认裁决死线（秒），可通过 `ZHUYE_MCP_ELICITATION_TTL_SECS` 覆盖。
const MCP_ELICITATION_TTL_SECS: u64 = 300;

fn mcp_elicitation_ttl() -> std::time::Duration {
    let secs = std::env::var("ZHUYE_MCP_ELICITATION_TTL_SECS")
        .ok()
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(MCP_ELICITATION_TTL_SECS);
    std::time::Duration::from_secs(secs)
}

/// lifecycle 转发器的宿主侧依赖。
pub struct McpLifecycleDeps {
    /// 会话级 MCP elicitation 等待表（须与 `AgentConfig.approval_context` 同表）。
    pub elicitations: McpElicitationWaiters,
    /// 用户 MCP 的工具注册表同步上下文；插件挂载级 manager 传 `None`。
    pub tools: Option<McpToolsSync>,
    /// 单条 elicitation 请求等待宿主裁决的超时死线。
    pub elicitation_ttl: std::time::Duration,
}

impl McpLifecycleDeps {
    /// 按本进程生效的 TTL 装配依赖(用户 MCP 与插件 MCP 两条路径共用)。
    pub fn new(elicitations: McpElicitationWaiters, tools: Option<McpToolsSync>) -> Self {
        Self {
            elicitations,
            tools,
            elicitation_ttl: mcp_elicitation_ttl(),
        }
    }
}

/// 工具注册表同步所需的一组句柄(用户 MCP 路径专用)。
pub struct McpToolsSync {
    registry: Arc<ToolRegistry>,
    ownership: Arc<McpTools>,
    manager: Arc<McpConnectionManager>,
    invoked_tx: Option<tokio::sync::mpsc::Sender<Event>>,
}

impl McpToolsSync {
    /// 按 manager 的最新快照对账某个 server 的工具注册表:反注册清单里
    /// 消失的,补登新增的(同名已被别的实现占用则跳过)。返回快照里的工具
    /// 全名(保持声明序)。
    async fn reconcile(
        &self,
        server: &str,
        descriptors: &[zhuye_mcp::McpToolDescriptor],
    ) -> Vec<String> {
        // 注册表是 LLM 可见面的唯一真相 —— 不同步就会让模型看见已下线的
        // 工具(调用报错)或看不见新工具。
        let keep: HashSet<String> = descriptors
            .iter()
            .map(|descriptor| descriptor.full_name.clone())
            .collect();
        let removed = self.ownership.remove_except(&self.registry, server, &keep);
        // 新增工具必须绑到该 server 的**活连接**上(不是新建 peer);
        // 已在册的名字 register_if_absent 会跳过(含被顶替实现)。
        let Some((client, timeout, always_load)) =
            self.manager.server_client_with_options(server).await
        else {
            tracing::warn!(server = %server, "同步工具清单时找不到活连接,跳过注册");
            return descriptors
                .iter()
                .map(|descriptor| descriptor.full_name.clone())
                .collect();
        };
        for descriptor in descriptors {
            if self.registry.get(&descriptor.full_name).is_none() {
                let adapter = McpToolAdapter::from_descriptor(
                    client.clone(),
                    descriptor,
                    server,
                    timeout,
                    self.invoked_tx.clone(),
                );
                self.ownership
                    .register(&self.registry, server, Arc::new(adapter));
            }
            if self.registry.is_tool_always_load(&descriptor.full_name) != always_load {
                self.registry
                    .set_tool_always_load(&descriptor.full_name, always_load);
            }
        }
        tracing::info!(
            server = %server,
            current = descriptors.len(),
            removed = removed.len(),
            "MCP 工具清单已同步"
        );
        descriptors
            .iter()
            .map(|descriptor| descriptor.full_name.clone())
            .collect()
    }
}

/// 将 `McpConnectionManager` 的内部生命周期事件转发到会话广播并同步工具注册表。
pub fn spawn_mcp_lifecycle_forwarder(
    mut internal_rx: tokio::sync::mpsc::Receiver<McpLifecycleEvent>,
    session_tx: impl Into<crate::state::GlobalEventTx>,
    deps: McpLifecycleDeps,
) {
    let session_tx = session_tx.into();
    tokio::spawn(async move {
        while let Some(evt) = internal_rx.recv().await {
            let msg = match evt {
                McpLifecycleEvent::Started {
                    server,
                    mut tools,
                    mut tool_names,
                    transport,
                } => {
                    // 按 manager 最新快照串行对账，确保事件清单与注册表一致。
                    if let Some(sync) = &deps.tools
                        && let Some(descriptors) = sync.manager.server_tool_snapshot(&server).await
                    {
                        tool_names = sync.reconcile(&server, &descriptors).await;
                        tools = tool_names.len();
                    }
                    EventMsg::McpServerStarted(zhuye_protocol::McpServerStartedEvent {
                        server,
                        tool_count: tools,
                        tool_names,
                        transport: transport_mirror(transport),
                    })
                }
                McpLifecycleEvent::Failed {
                    server,
                    error,
                    will_retry,
                } => EventMsg::McpServerFailed(zhuye_protocol::McpServerFailedEvent {
                    server,
                    error,
                    will_retry,
                }),
                McpLifecycleEvent::Stopped { server: _ } => continue,
                McpLifecycleEvent::Elicitation { event, respond } => {
                    // 先登记 waiter 再发事件，避免回执早于登记被丢弃。
                    let request_id = event.request_id.clone();
                    let server = event.server.clone();
                    deps.elicitations.lock().insert(request_id.clone(), respond);
                    let ev = Event::new(EVENT_ID_NONE, EventMsg::McpElicitation(event));
                    if session_tx.send(ev).is_err() {
                        cancel_elicitation(&deps.elicitations, &request_id);
                    } else {
                        spawn_elicitation_ttl(
                            deps.elicitations.clone(),
                            request_id,
                            server,
                            deps.elicitation_ttl,
                        );
                    }
                    continue;
                }
                McpLifecycleEvent::ToolsChanged { server, tools } => {
                    let Some(sync) = &deps.tools else {
                        tracing::debug!(server = %server, count = tools.len(), "插件 MCP 工具清单刷新(跳过同步)");
                        continue;
                    };
                    sync.reconcile(&server, &tools).await;
                    continue;
                }
                McpLifecycleEvent::ResourcesChanged { server } => {
                    tracing::debug!(server = %server, "MCP server resource list changed");
                    continue;
                }
                McpLifecycleEvent::ResourceUpdated { server, uri } => {
                    tracing::debug!(server = %server, uri = %uri, "MCP server resource updated");
                    continue;
                }
                McpLifecycleEvent::Disconnected { server, reason } => {
                    tracing::warn!(server = %server, error = %reason, "MCP server disconnected unexpectedly; cleaning up");
                    if let Some(sync) = &deps.tools {
                        sync.manager.cleanup_disconnected_server(&server).await;
                        sync.ownership.remove(&sync.registry, &server);
                    }
                    EventMsg::McpServerFailed(zhuye_protocol::McpServerFailedEvent {
                        server,
                        error: reason,
                        will_retry: false,
                    })
                }
            };
            let _ = session_tx.send(Event::new(EVENT_ID_NONE, msg));
        }
    });
}

/// 按 fail-closed 口径了结一条 elicitation 请求:摘下 waiter 并回 `cancel`
/// (不带内容)。waiter 已被宿主回执摘走时什么也不做。
fn cancel_elicitation(waiters: &McpElicitationWaiters, request_id: &str) {
    if let Some(tx) = waiters.lock().remove(request_id) {
        let _ = tx.send(McpElicitationResponse {
            id: request_id.to_string(),
            action: "cancel".into(),
            content: None,
        });
    }
}

/// 为一条已登记的 elicitation 请求起 TTL 兜底任务:到期仍未被宿主裁决即
/// 按 `cancel` 了结(oneshot 送达 `zhuye-mcp` 客户端,rmcp 请求随即返回)。
fn spawn_elicitation_ttl(
    waiters: McpElicitationWaiters,
    request_id: String,
    server: String,
    ttl: std::time::Duration,
) {
    tokio::spawn(async move {
        tokio::time::sleep(ttl).await;
        if waiters.lock().contains_key(&request_id) {
            tracing::warn!(
                server = %server,
                request_id = %request_id,
                "MCP elicitation 未在 TTL 内获宿主裁决;按 cancel 了结"
            );
            cancel_elicitation(&waiters, &request_id);
        }
    });
}

#[cfg(test)]
mod elicitation_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn server_config(name: &str) -> ZhuyeConfig {
        zhuye_config::load_from_str(&format!(
            "[mcp_servers.{name}]\ntype = \"stdio\"\ncommand = \"/nonexistent/zhuye-mcp-test\"\n"
        ))
        .unwrap()
    }

    #[tokio::test]
    async fn empty_bootstrap_keeps_lifecycle_channel_for_later_servers() {
        let agent = crate::state::MinimalAgent::new_empty();
        let mut events = agent.subscribe_session();
        let (manager, invoked) = bootstrap_mcp(
            &agent,
            &ZhuyeConfig::default(),
            agent.tools(),
            agent.session_tx(),
        )
        .await;
        invoked
            .send(Event::new(
                "mcp-invocation-probe",
                EventMsg::ShutdownComplete,
            ))
            .await
            .unwrap();
        let forwarded = tokio::time::timeout(std::time::Duration::from_secs(2), events.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(forwarded.id, "mcp-invocation-probe");
        let shape = server_config("later")
            .mcp_server_configs()
            .unwrap()
            .remove(0);
        assert!(start_one_server(&manager, shape.into()).await.is_err());
        let event = tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                let event = events.recv().await.unwrap();
                if matches!(&event.msg, EventMsg::McpServerFailed(info) if info.server == "later") {
                    break event;
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(event.id, EVENT_ID_NONE);
    }

    #[tokio::test]
    async fn queued_bootstrap_ignores_server_removed_before_start() {
        let agent = crate::state::MinimalAgent::new_empty();
        let config = server_config("stale");
        *agent.inner.cfg.write() = config.clone();
        let mut events = agent.subscribe_session();
        let guard = agent.inner.config_write_lock.lock().await;
        let (_manager, _invoked) =
            bootstrap_mcp(&agent, &config, agent.tools(), agent.session_tx()).await;
        *agent.inner.cfg.write() = ZhuyeConfig::default();
        drop(guard);
        let event =
            tokio::time::timeout(std::time::Duration::from_millis(150), events.recv()).await;
        assert!(
            event.is_err(),
            "removed server should not start or emit a failure"
        );
    }
}
