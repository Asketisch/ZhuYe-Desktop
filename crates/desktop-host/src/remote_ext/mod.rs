//! 独立下载式 `remote-connect` 扩展 Sidecar 宿主桥接门面（`remote_ext`）。
//!
//! 当用户未安装或未启用 `remote-connect` 扩展时，桌面宿主零启动、零监听 4732 端口、
//! 零调用 Tailscale/SSH 探针；启用后通过 loopback TCP 帧驱动 `zhuye-remote-host`。

pub(crate) mod hosted_pool;
pub(crate) mod hosted_pty;
pub(crate) mod live_preview;
pub(crate) mod live_sessions;
mod local_http_git;
pub(crate) mod local_http_rpc;
pub mod model_sync;
pub(crate) mod reverse_rpc;
pub(crate) mod supervisor;
mod supervisor_loop;
pub(crate) mod workspace_scope;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_scope;

use std::time::Duration;

use tokio::sync::broadcast;
use zhuye_remote_ipc::{
    RemoteConnectStage, RemoteExtensionHealth, SidecarRequest, SidecarResponse, WorkspaceRpcKind,
};

pub(crate) use supervisor::RemoteSupervisor;
#[cfg(any(test, feature = "test-support"))]
pub use supervisor::register_inprocess_test_spawner;
pub use supervisor::{
    PtyEventCallback, REMOTE_HOST_BIN_ENV, REMOTE_PLUGIN_NAME, installed_remote_plugin_entry,
    is_remote_extension_enabled, is_remote_extension_ready, resolve_sidecar_bin,
    snapshot_download_accel,
};

use crate::error::{HostError, HostResult};
use crate::services::shell::ShellOutputCallback;
use crate::state::MinimalAgent;

/// 与插件启用态及配置对齐运行态 Sidecar（启动、停止或热推最新配置）。
pub async fn sync_extension_state(agent: &MinimalAgent) -> Result<(), String> {
    if is_remote_extension_ready(agent) {
        let sup = &agent.inner.remote_manager;
        let (running, _, _) = sup.active_info().await;
        if running {
            sup.push_config_if_running(agent).await;
        } else {
            let _ = sup.ensure_started(agent).await?;
        }
    } else {
        agent.inner.remote_manager.stop().await;
    }
    Ok(())
}

/// 停止正在运行的 `zhuye-remote-host` Sidecar 子进程并释放 4732 端口。
pub async fn stop_sidecar(agent: &MinimalAgent) {
    agent.inner.remote_manager.stop().await;
}

/// 调用已启用扩展的 Sidecar RPC。
pub async fn call_sidecar(
    agent: &MinimalAgent,
    req: SidecarRequest,
) -> HostResult<SidecarResponse> {
    agent
        .inner
        .remote_manager
        .call(agent, req)
        .await
        .map_err(|msg| HostError { msg })
}

/// 仅当 Sidecar 已处于运行态时发送 RPC（不因轮询/清理触发冷启动）。
pub async fn try_call_if_running(
    agent: &MinimalAgent,
    req: SidecarRequest,
) -> Option<HostResult<SidecarResponse>> {
    agent
        .inner
        .remote_manager
        .try_call_if_running(req)
        .await
        .map(|r| r.map_err(|msg| HostError { msg }))
}

/// 通过 Sidecar 在远端 SSH 主机执行受控工作区/Git 脚本并返回原始输出。
pub(crate) async fn ssh_exec_raw(
    agent: &MinimalAgent,
    host_name: &str,
    script: &str,
    stdin_bytes: Option<&[u8]>,
    timeout: Duration,
) -> HostResult<(Option<i32>, bool, Vec<u8>, Vec<u8>)> {
    let resp = call_sidecar(
        agent,
        SidecarRequest::SshExecRaw {
            host_name: host_name.to_string(),
            script: script.to_string(),
            stdin_bytes: stdin_bytes.map(|b| b.to_vec()),
            timeout_secs: timeout.as_secs().max(1),
        },
    )
    .await?;
    match resp {
        SidecarResponse::RawCmdOutput {
            code,
            success,
            stdout,
            stderr,
        } => Ok((code, success, stdout, stderr)),
        _ => Err(HostError {
            msg: "Sidecar 返回非预期 SshExecRaw 响应".into(),
        }),
    }
}

/// 经 Sidecar 向 Tailscale P2P 对端执行 `/v1/{fs,search,git}/*` 透明工作区 RPC。
pub(crate) async fn call_workspace_rpc<T: serde::de::DeserializeOwned>(
    agent: &MinimalAgent,
    host_key: &str,
    cwd: &str,
    kind: WorkspaceRpcKind,
) -> HostResult<T> {
    let resp = call_sidecar(
        agent,
        SidecarRequest::WorkspaceRpc {
            host_key: host_key.to_string(),
            cwd: cwd.to_string(),
            kind,
        },
    )
    .await?;
    match resp {
        SidecarResponse::Json(val) => serde_json::from_value(val).map_err(|e| HostError {
            msg: format!("解析对端工作区响应失败: {e}"),
        }),
        _ => Err(HostError {
            msg: "Sidecar 返回非预期 WorkspaceRpc 响应".into(),
        }),
    }
}

/// 查询当前 `remote-connect` 扩展安装/启用/Sidecar 健康快照。
pub async fn extension_health(agent: &MinimalAgent) -> RemoteExtensionHealth {
    let installed_entry = installed_remote_plugin_entry();
    let enabled = is_remote_extension_enabled(agent);
    let bin_path = resolve_sidecar_bin();
    let (running, sidecar_ver, active_bin) = agent.inner.remote_manager.active_info().await;
    let status_port = agent.inner.remote_manager.status_port();
    let version = sidecar_ver.or_else(|| installed_entry.as_ref().map(|(_, v)| v.clone()));
    let message = if installed_entry.is_none() && bin_path.is_none() {
        Some("尚未安装 Remote Connect 扩展，默认不占用端口且保持纯本地运行".into())
    } else if !enabled {
        Some("已安装 Remote Connect 扩展（当前未启用）".into())
    } else if running {
        Some(match status_port {
            Some(p) => format!("Sidecar 运行中，Tailscale P2P/HTTP 监听 :{p}"),
            None => "Sidecar 运行中（HTTP 服务未开启）".into(),
        })
    } else if bin_path.is_some() {
        Some("已启用 Remote Connect，将在按需操作或同步时拉起 Sidecar".into())
    } else {
        Some("插件目录缺少对应平台二进制 zhuye-remote-host".into())
    };
    RemoteExtensionHealth {
        installed: installed_entry.is_some(),
        enabled,
        running,
        version,
        bin_path: active_bin.or_else(|| bin_path.map(|p| p.display().to_string())),
        status_port,
        message,
    }
}

pub fn subscribe_progress(
    agent: &MinimalAgent,
) -> broadcast::Receiver<(String, RemoteConnectStage)> {
    agent.inner.remote_manager.subscribe_progress()
}

pub fn status_server_port(agent: &MinimalAgent) -> Option<u16> {
    agent.inner.remote_manager.status_port()
}

pub fn track_remote_sid(agent: &MinimalAgent, sid: &str) {
    agent.inner.remote_manager.track_sid(sid);
}

pub fn untrack_remote_sid(agent: &MinimalAgent, sid: &str) {
    agent.inner.remote_manager.untrack_sid(sid);
}

pub fn has_tracked_remote_sid(agent: &MinimalAgent, sid: &str) -> bool {
    agent.inner.remote_manager.has_tracked_sid(sid)
}

pub fn register_pty_callback(agent: &MinimalAgent, id: &str, cb: PtyEventCallback) {
    agent.inner.remote_manager.register_pty_cb(id, cb);
}

pub fn unregister_pty_callback(agent: &MinimalAgent, id: &str) {
    agent.inner.remote_manager.unregister_pty_cb(id);
}

pub fn register_shell_callback(agent: &MinimalAgent, id: &str, cb: ShellOutputCallback) {
    agent.inner.remote_manager.register_shell_cb(id, cb);
}

pub fn unregister_shell_callback(agent: &MinimalAgent, id: &str) {
    agent.inner.remote_manager.unregister_shell_cb(id);
}

/// POSIX sh 单引号引用（供远端工作区/Git 脚本构建复用）。
pub(crate) fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// 校验传入远端的路径不含控制零字节与 `..` 父级逃逸片段。
pub(crate) fn validate_remote_rel_path(path: &str) -> Result<(), String> {
    if path.contains('\0') {
        return Err("路径不能包含空字节".into());
    }
    let normalized = path.replace('\\', "/");
    if normalized.split('/').any(|seg| seg == "..") {
        return Err(format!("路径禁止包含 '..': {path}"));
    }
    Ok(())
}

/// 测试辅助：为隔离 `MinimalAgent` 启用 `remote-connect` 扩展（真实二进制优先，否则使用测试内嵌 Sidecar）。
#[cfg(any(test, feature = "test-support"))]
pub fn stage_dev_extension_for_test(agent: &MinimalAgent) {
    use zhuye_plugin::PluginId;
    let mut cfg = agent.inner.cfg.write();
    if !cfg.plugins.enabled_plugins.iter().any(|id| {
        PluginId::parse_user_input(id)
            .map(|p| p.name() == REMOTE_PLUGIN_NAME)
            .unwrap_or_else(|_| id.trim() == REMOTE_PLUGIN_NAME)
    }) {
        cfg.plugins
            .enabled_plugins
            .push("remote-connect@local".to_string());
    }
}
