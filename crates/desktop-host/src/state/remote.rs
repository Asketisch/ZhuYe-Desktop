//! SSH 远程会话:远端跑 `zhuye serve`(stdio JSONL),桌面以 SSH 子进程为
//! 传输成为协议客户端(会话层接缝,见 docs/plans/ssh-remote.md)。

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::Arc;

use parking_lot::Mutex as ParkingMutex;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use zhuye_protocol::{RolloutRecord, ThreadId};

use super::MinimalAgent;

/// SSH 密码认证临时 askpass 守护、密库存储与多行握手辅助。
pub mod askpass;
/// 远端 zhuye CLI 一键安装(bootstrap):脚本生成 + 经 ssh stdin 执行。
pub mod bootstrap;
/// 全量本地模型组与 `secret://` 加密凭据向远端的安全同步。
pub mod config_sync;
/// 首次 `known_hosts` 主机公钥预检、指纹核验与原子信任写入。
pub mod known_hosts;
/// SSH 远端 `zhuye serve` 异步 stdout/stderr 转发与断线检测。
pub(in crate::state) mod pump;
/// SSH 远程会话状态、历史枚举与远端 Rollout 拉取。
pub mod sessions;
/// 跨平台 OpenSSH 二进制解析、`CREATE_NO_WINDOW`、`known_hosts` 路径与复用配置。
pub mod transport;
/// SSH 远程工作区代理执行器与路径沙盒约束。
pub mod workspace_proxy;

pub use sessions::{RemoteConnState, RemoteProcess, RemoteSessionHandle, RemoteSessionRecord};
pub use transport::{
    SshCommandOpts, prepare_ssh_command_with_opts, sh_quote, spawn_error_message,
    validate_ssh_target, validate_ssh_user,
};

#[cfg(test)]
mod tests;

/// 连接握手等待上限(ssh 建连 + 远端 serve 启动)。
const HANDSHAKE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

fn default_port() -> u16 {
    22
}

fn default_true() -> bool {
    true
}

/// 一台远程主机(注册表条目)。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteHost {
    /// 显示名(唯一键)。
    pub name: String,
    /// 主机名或 IP(ssh 直达;Tailscale MagicDNS 名同样可用)。
    pub host: String,
    /// SSH 端口(默认 22)。
    #[serde(default = "default_port")]
    pub port: u16,
    /// 登录用户(缺省走 ssh 默认)。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// 是否已在 `zhuye-secrets` 中加密存储 SSH 密码。
    #[serde(default)]
    pub has_password: bool,
    /// 是否在建连前自动将本地全部模型组与凭据同步至远端。
    #[serde(default = "default_true")]
    pub sync_local_models: bool,
    /// 可选默认远端工作目录（空则连接时回退用户输入或远端 `$HOME`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_cwd: Option<String>,
    /// 可选自定义本机 `ssh` 可执行路径覆盖。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh_bin: Option<String>,
}

impl Default for RemoteHost {
    fn default() -> Self {
        Self {
            name: String::new(),
            host: String::new(),
            port: default_port(),
            user: None,
            has_password: false,
            sync_local_models: true,
            default_cwd: None,
            ssh_bin: None,
        }
    }
}

/// 远程会话管理器(MinimalAgentInner 持有;tokio Mutex —— 握手与写入跨 await)。
#[derive(Default)]
pub struct RemoteManager {
    /// 活跃或已断线可恢复会话:uuid 字符串 → 句柄。
    sessions: HashMap<String, Arc<RemoteSessionHandle>>,
    /// 已预拉取的远端 Rollout 回放记录缓存（用于冷打开/切回 `--resume` 复原气泡）。
    rollout_cache: HashMap<String, Vec<RolloutRecord>>,
}

impl RemoteManager {
    pub fn new() -> Self {
        Self::default()
    }
}

// ====== host 注册表(持久化) ======

fn hosts_file() -> Option<std::path::PathBuf> {
    zhuye_config::paths::data_path(&["remote-hosts.json"])
}

/// 读 host 注册表(文件缺失 = 空表)。
pub fn load_hosts() -> Vec<RemoteHost> {
    let Some(path) = hosts_file() else {
        return Vec::new();
    };
    let Ok(content) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    serde_json::from_str(&content).unwrap_or_default()
}

/// 写 host 注册表。
pub fn save_hosts(hosts: &[RemoteHost]) -> Result<(), String> {
    let path = hosts_file().ok_or_else(|| "无数据目录".to_string())?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("创建目录失败: {e}"))?;
    }
    let content = serde_json::to_string_pretty(hosts).map_err(|e| e.to_string())?;
    std::fs::write(&path, content).map_err(|e| format!("写入失败: {e}"))
}

// ====== 前台插槽 ======

/// 当前前台远程会话(有 → submit/submit_op 路由到远端 stdin)。
pub fn foreground_remote(agent: &MinimalAgent) -> Option<String> {
    agent.sessions().foreground_remote()
}

/// 置前台远程会话;`None` = 切回本地会话时清除。
pub fn set_foreground_remote(agent: &MinimalAgent, sid: Option<String>) {
    agent.sessions().set_foreground_remote(sid);
}

/// 绑定前台远程会话 `sid`，并把其 `(host, cwd)` 写入同步状态槽供标题栏与终端读取。
pub async fn bind_foreground_remote(agent: &MinimalAgent, sid: &str) {
    let ws = {
        let manager = agent.inner.remote_manager.lock().await;
        manager
            .sessions
            .get(sid)
            .map(|h| (h.host.clone(), h.current_cwd()))
    };
    agent.sessions().set_foreground_remote_ws(ws);
    agent
        .sessions()
        .set_foreground_remote(Some(sid.to_string()));
}

/// 读取当前前景远程会话目标 `(RemoteHost, Option<password>, remote_cwd)` 供文件/Git 双模代理使用。
pub async fn foreground_remote_target(
    agent: &MinimalAgent,
) -> Option<(RemoteHost, Option<String>, String)> {
    let sid = foreground_remote(agent)?;
    let (host_cfg, cwd) = {
        let manager = agent.inner.remote_manager.lock().await;
        let h = manager.sessions.get(&sid)?;
        (h.host_config.clone(), h.current_cwd())
    };
    let pw = if host_cfg.has_password {
        askpass::load_ssh_password(&host_cfg.name)
    } else {
        None
    };
    Some((host_cfg, pw, cwd))
}

#[cfg(test)]
fn ssh_argv(host: &RemoteHost, cwd: &str) -> Vec<String> {
    let script = format!("exec zhuye serve --cwd {}", sh_quote(cwd));
    ssh_argv_with_mode(host, &script, false)
}

#[cfg(test)]
pub fn ssh_argv_with_mode(host: &RemoteHost, script: &str, use_password: bool) -> Vec<String> {
    let opts = SshCommandOpts {
        use_password,
        known_hosts_file: transport::known_hosts_path().map(|p| p.to_string_lossy().into_owned()),
        ..Default::default()
    };
    transport::ssh_argv_with_options(host, script, &opts)
}

/// 执行单次探测命令并返回版本输出或结构化错误。
pub async fn probe_host_with_password(
    host: &RemoteHost,
    password: Option<&str>,
) -> Result<String, String> {
    let kh = known_hosts::ensure_host_trusted_for_cli(host).await?;
    let opts = SshCommandOpts {
        known_hosts_file: kh.clone(),
        strict_host_key: kh.as_ref().map(|_| "yes"),
        ..Default::default()
    };
    let (mut command, bin, guard) =
        prepare_ssh_command_with_opts(host, "exec zhuye --version", password, opts)?;
    command.stdin(Stdio::null());
    let out = command
        .output()
        .await
        .map_err(|e| spawn_error_message(&bin, e))?;
    drop(guard);
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "远端不可达或 zhuye 未安装(退出码 {:?}): {}; 确认已配密钥/密码且远端已装 zhuye CLI",
            out.status.code(),
            stderr.trim()
        ));
    }
    let version = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if version.is_empty() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "远端探测未返回版本信息(退出码 {:?}): {}",
            out.status.code(),
            stderr.trim()
        ));
    }
    Ok(version)
}

/// 建连或 `--resume` 恢复远程会话；返回会话 sid(uuid 字符串)。
pub async fn connect_or_resume_with_password(
    agent: &MinimalAgent,
    host: &RemoteHost,
    cwd: &str,
    password: Option<&str>,
    resume_sid: Option<&str>,
) -> Result<String, String> {
    let kh = known_hosts::ensure_host_trusted_for_cli(host).await?;
    let resolved_cwd = sessions::resolve_remote_cwd(host, password, kh.clone(), cwd).await?;
    let clean_resume = match resume_sid.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            let tid =
                ThreadId::parse_str(raw).map_err(|_| format!("无效的恢复会话 UUID: {raw}"))?;
            Some(tid.to_string())
        }
        None => None,
    };

    // 建连前同步全量本地模型组与加密凭据至远端 `$HOME/.zhuye/`。
    let _ = config_sync::sync_local_models_to_remote(agent, host, password, kh.clone()).await?;

    // 如果是恢复远端会话且本地尚未缓存 Rollout 记录，先从远端读取供桌面界面重放。
    if let Some(ref rsid) = clean_resume {
        let need_fetch = {
            let manager = agent.inner.remote_manager.lock().await;
            !manager.rollout_cache.contains_key(rsid)
        };
        if need_fetch
            && let Ok(recs) =
                sessions::fetch_remote_rollout_records(host, password, kh.clone(), rsid).await
            && !recs.is_empty()
        {
            let mut manager = agent.inner.remote_manager.lock().await;
            manager.rollout_cache.insert(rsid.clone(), recs);
        }
    }

    let script = match &clean_resume {
        Some(rsid) => format!(
            "exec zhuye serve --cwd {} --resume {}",
            sh_quote(&resolved_cwd),
            sh_quote(rsid)
        ),
        None => format!("exec zhuye serve --cwd {}", sh_quote(&resolved_cwd)),
    };
    let opts = SshCommandOpts {
        known_hosts_file: kh.clone(),
        strict_host_key: kh.as_ref().map(|_| "yes"),
        ..Default::default()
    };
    let (mut command, bin, askpass_guard) =
        prepare_ssh_command_with_opts(host, &script, password, opts)?;
    let mut child = command.spawn().map_err(|e| spawn_error_message(&bin, e))?;
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| "ssh 子进程无 stdin".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "ssh 子进程无 stdout".to_string())?;
    let mut stderr_opt = child.stderr.take();

    let mut reader = BufReader::new(stdout);
    let handshake =
        askpass::read_handshake_session_id(&mut reader, &mut stderr_opt, HANDSHAKE_TIMEOUT).await;
    drop(askpass_guard);
    let (sid_str, pre_events) = match handshake {
        Ok(res) => res,
        Err(e) => {
            let _ = child.kill().await;
            return Err(e);
        }
    };

    let cancel = CancellationToken::new();
    let proc_arc = Arc::new(RemoteProcess {
        child: Mutex::new(child),
        stdin: Mutex::new(stdin),
        cancel: cancel.clone(),
    });
    let handle = {
        let mut manager = agent.inner.remote_manager.lock().await;
        if let Some(existing) = manager.sessions.get(&sid_str).cloned() {
            if let Some(old_proc) = existing.process.lock().await.take() {
                old_proc.cancel.cancel();
                let _ = old_proc.child.lock().await.kill().await;
            }
            *existing.cwd.lock() = resolved_cwd.clone();
            *existing.state.lock() = RemoteConnState::Connected;
            *existing.process.lock().await = Some(proc_arc.clone());
            existing
        } else {
            let h = Arc::new(RemoteSessionHandle {
                host_config: host.clone(),
                host: host.name.clone(),
                cwd: ParkingMutex::new(resolved_cwd.clone()),
                state: ParkingMutex::new(RemoteConnState::Connected),
                process: Mutex::new(Some(proc_arc.clone())),
            });
            manager.sessions.insert(sid_str.clone(), h.clone());
            h
        }
    };

    for ev in pre_events {
        pump::route_remote_event(agent, &sid_str, ev);
    }

    pump::spawn_remote_pumps(
        agent,
        pump::RemotePumpArgs {
            sid_str: sid_str.clone(),
            host_name: host.name.clone(),
            cwd: resolved_cwd,
            reader,
            stderr_opt,
            handle,
            cancel,
        },
    );

    Ok(sid_str)
}

/// 兼容旧签名：新建远程 SSH 会话。
pub async fn connect_with_password(
    agent: &MinimalAgent,
    host: &RemoteHost,
    cwd: &str,
    password: Option<&str>,
) -> Result<String, String> {
    connect_or_resume_with_password(agent, host, cwd, password, None).await
}

fn set_foreground_remote_if(agent: &MinimalAgent, sid: &str, value: Option<String>) {
    agent.sessions().set_foreground_remote_if(sid, value);
}

/// 断开并销毁远程会话记录。
pub async fn disconnect(agent: &MinimalAgent, sid: &str) -> Result<(), String> {
    let handle = {
        let mut manager = agent.inner.remote_manager.lock().await;
        manager.rollout_cache.remove(sid);
        manager.sessions.remove(sid)
    }
    .ok_or_else(|| format!("远程会话不存在: {sid}"))?;
    if let Some(proc_h) = handle.process.lock().await.take() {
        proc_h.cancel.cancel();
        let mut child = proc_h.child.lock().await;
        let _ = child.kill().await;
    }
    set_foreground_remote_if(agent, sid, None);
    Ok(())
}

/// 读取远端会话已缓存或现场拉取的 Rollout 回放记录。
pub async fn take_or_fetch_remote_records(agent: &MinimalAgent, sid: &str) -> Vec<RolloutRecord> {
    if let Some(cached) = {
        let mut manager = agent.inner.remote_manager.lock().await;
        manager.rollout_cache.remove(sid)
    } {
        return cached;
    }
    let host_cfg = {
        let manager = agent.inner.remote_manager.lock().await;
        manager.sessions.get(sid).map(|h| h.host_config.clone())
    };
    let Some(host) = host_cfg else {
        return Vec::new();
    };
    let pw = if host.has_password {
        askpass::load_ssh_password(&host.name)
    } else {
        None
    };
    let Ok(kh) = known_hosts::ensure_host_trusted_for_cli(&host).await else {
        return Vec::new();
    };
    sessions::fetch_remote_rollout_records(&host, pw.as_deref(), kh, sid)
        .await
        .unwrap_or_default()
}

/// 切换活跃远程会话记录的工作目录（供远端 Worktree / 目录切换与下次重连沿用）。
pub async fn update_session_cwd(agent: &MinimalAgent, sid: &str, new_cwd: String) -> bool {
    let host_opt = {
        let manager = agent.inner.remote_manager.lock().await;
        if let Some(handle) = manager.sessions.get(sid) {
            *handle.cwd.lock() = new_cwd.clone();
            Some(handle.host.clone())
        } else {
            None
        }
    };
    let Some(host_name) = host_opt else {
        return false;
    };
    if foreground_remote(agent).as_deref() == Some(sid) {
        agent
            .sessions()
            .set_foreground_remote_ws(Some((host_name, new_cwd)));
    }
    true
}

/// 列出进程内全部已知远程会话（含活跃与断线可恢复）。
pub async fn active_sessions(agent: &MinimalAgent) -> Vec<RemoteSessionRecord> {
    let manager = agent.inner.remote_manager.lock().await;
    manager
        .sessions
        .iter()
        .map(|(sid, h)| RemoteSessionRecord {
            sid: sid.clone(),
            host: h.host.clone(),
            cwd: h.current_cwd(),
            connected: h.is_connected(),
            disconnect_reason: h.disconnect_reason(),
        })
        .collect()
}

/// sid 是否为已知远程会话（含已断开但未手动销毁的会话，防止提交误落本地）。
pub async fn is_remote_session(agent: &MinimalAgent, sid: &str) -> bool {
    let manager = agent.inner.remote_manager.lock().await;
    manager.sessions.contains_key(sid)
}

/// 把 Submission 写远端 stdin（断开态拒绝回落本地，返回明确重连指引）。
pub async fn submit_to_session(
    agent: &MinimalAgent,
    sid: &str,
    submission: zhuye_protocol::Submission,
) -> anyhow::Result<()> {
    let handle = {
        let manager = agent.inner.remote_manager.lock().await;
        manager.sessions.get(sid).cloned()
    }
    .ok_or_else(|| anyhow::anyhow!("远程会话不存在或已销毁，请重新连接"))?;
    if !handle.is_connected() {
        let detail = handle
            .disconnect_reason()
            .unwrap_or_else(|| "连接已断开".to_string());
        anyhow::bail!("远程 SSH 会话已断开（{detail}），请先重连并恢复会话（--resume）后再发送");
    }
    let proc_opt = handle.process.lock().await.clone();
    let proc_h = proc_opt.ok_or_else(|| anyhow::anyhow!("远程 SSH 通道已关闭，请重连恢复"))?;
    let mut line = serde_json::to_string(&submission)?;
    line.push('\n');
    let mut stdin = proc_h.stdin.lock().await;
    stdin
        .write_all(line.as_bytes())
        .await
        .map_err(|e| anyhow::anyhow!("写入远端失败(会话可能已断开): {e}"))?;
    stdin.flush().await?;
    Ok(())
}
