//! SSH 远程会话:远端跑 `zhuye serve`(stdio JSONL),桌面以 SSH 子进程为
//! 传输成为协议客户端(会话层接缝,见 docs/plans/ssh-remote.md)。

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use zhuye_protocol::RolloutRecord;

use super::MinimalAgent;

/// SSH 密码认证临时 askpass 守护、密库存储与多行握手辅助。
pub mod askpass;
/// 远端 zhuye CLI 一键安装(bootstrap):脚本生成 + 经 ssh stdin 执行。
pub mod bootstrap;
/// 远端缺失 `zhuye` 时桌面端经 `gh-proxy.com` 下载并经 SSH 推送中继与建连阶段类型。
pub mod bootstrap_relay;
/// Windows OpenSSH 远端平台探测与 `.zip` PowerShell 推送安装辅助。
pub(crate) mod bootstrap_win;
/// 上游 CLI 归档校验、本机解包与 macOS DMG 预打包辅助。
pub mod cli_archive;
/// 全量本地模型组与 `secret://` 加密凭据向远端的安全同步。
pub mod config_sync;
/// SSH 远程 `zhuye serve` 建连/重连与缺失自动安装协调流。
pub mod connect_flow;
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

pub use bootstrap_relay::RemoteConnectStage;
pub use connect_flow::connect_or_resume_with_progress;
#[cfg(test)]
use sessions::RemoteConnState;
pub use sessions::{RemoteSessionHandle, RemoteSessionRecord};
pub use transport::{
    REMOTE_PATH_PRELUDE, SshCommandOpts, prepare_ssh_command_with_opts, sh_quote,
    spawn_error_message, validate_ssh_target, validate_ssh_user,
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
    /// 远端 `zhuye` 版本与桌面 submodule 不一致时是否自动经 `gh-proxy` 升级。
    #[serde(default = "default_true")]
    pub auto_upgrade_cli: bool,
    /// 远端缺失或升级 `zhuye` 时的引导策略（Auto / DesktopRelayFirst / RemoteOnly）。
    #[serde(default)]
    pub bootstrap_strategy: crate::domain::submodule_cli::BootstrapStrategy,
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
            auto_upgrade_cli: true,
            bootstrap_strategy: crate::domain::submodule_cli::BootstrapStrategy::default(),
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
    /// Tailscale P2P 跨桌面节点连接与会话状态。
    pub(crate) tailscale: super::tailscale_remote::TailscaleRemoteManager,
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
    if super::tailscale_remote::bind_foreground(agent, sid).await {
        return;
    }
    let ws = {
        let manager = agent.inner.remote_manager.lock().await;
        manager
            .sessions
            .get(sid)
            .map(|h| (h.host.clone(), h.current_cwd()))
    };
    if let Some((ref host, ref cwd)) = ws {
        agent
            .inner
            .host_workspace
            .record_remote_workspace_used(host, cwd, false);
    }
    agent.sessions().set_foreground_remote_target_ws(ws);
    agent
        .sessions()
        .set_foreground_remote(Some(sid.to_string()));
}

/// 读取当前前景远程目标，统一区分 SSH 远程主机与 Tailscale P2P 对端节点。
pub async fn foreground_remote_target_kind(
    agent: &MinimalAgent,
) -> Option<super::remote_target::RemoteTarget> {
    if let Some((endpoint, cwd)) = super::tailscale_remote::foreground_target(agent).await {
        return Some(super::remote_target::RemoteTarget::TailscalePeer { endpoint, cwd });
    }
    let (host, pw, cwd) = foreground_remote_target(agent).await?;
    Some(super::remote_target::RemoteTarget::Ssh {
        host: Box::new(host),
        password: pw,
        cwd,
    })
}

/// 读取当前前景 SSH 远程会话目标 `(RemoteHost, Option<password>, remote_cwd)` 供文件/Git 双模代理使用。
///
/// 若当前仅激活未绑定 SSH 远端工作区，则从已保存主机注册表中按主机名解析配置。
pub async fn foreground_remote_target(
    agent: &MinimalAgent,
) -> Option<(RemoteHost, Option<String>, String)> {
    let (host_cfg, cwd) = if let Some(sid) = foreground_remote(agent) {
        let manager = agent.inner.remote_manager.lock().await;
        let h = manager.sessions.get(&sid)?;
        (h.host_config.clone(), h.current_cwd())
    } else if let Some((host_name, remote_cwd)) = agent.foreground_remote_workspace() {
        if super::remote_target::parse_tailscale_peer_key(&host_name).is_some() {
            return None;
        }
        let host_cfg = load_hosts().into_iter().find(|h| h.name == host_name)?;
        (host_cfg, remote_cwd)
    } else {
        return None;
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
    let probe_script = format!("{REMOTE_PATH_PRELUDE}; exec zhuye --version");
    let (mut command, bin, guard) =
        prepare_ssh_command_with_opts(host, &probe_script, password, opts)?;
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

fn set_foreground_remote_if(agent: &MinimalAgent, sid: &str, value: Option<String>) {
    agent.sessions().set_foreground_remote_if(sid, value);
}

/// 断开并销毁远程会话记录（同时覆盖 Tailscale P2P 与 SSH）。
pub async fn disconnect(agent: &MinimalAgent, sid: &str) -> Result<(), String> {
    if let Some(res) = super::tailscale_remote::disconnect(agent, sid).await {
        return res;
    }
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
    agent.sessions().remove_remote_session_meta(sid);
    set_foreground_remote_if(agent, sid, None);
    Ok(())
}

/// 读取远端会话已缓存或现场拉取的 Rollout 回放记录。
pub async fn take_or_fetch_remote_records(agent: &MinimalAgent, sid: &str) -> Vec<RolloutRecord> {
    if let Some(records) = super::tailscale_remote::take_or_fetch_records(agent, sid).await {
        return records;
    }
    let (cached, host_and_cwd) = {
        let mut manager = agent.inner.remote_manager.lock().await;
        let cached = manager.rollout_cache.remove(sid);
        let meta = manager
            .sessions
            .get(sid)
            .map(|h| (h.host_config.clone(), h.current_cwd()));
        (cached, meta)
    };
    let records = if let Some(cached) = cached {
        cached
    } else {
        let Some((ref host, _)) = host_and_cwd else {
            return Vec::new();
        };
        let pw = if host.has_password {
            askpass::load_ssh_password(&host.name)
        } else {
            None
        };
        let Ok(kh) = known_hosts::ensure_host_trusted_for_cli(host).await else {
            return Vec::new();
        };
        sessions::fetch_remote_rollout_records(host, pw.as_deref(), kh, sid)
            .await
            .unwrap_or_default()
    };
    if !records.is_empty()
        && let Some((host, cwd)) = host_and_cwd
    {
        let meta = super::session_coordinator::remote_meta::summary_from_rollout(&records);
        let ws = if !cwd.trim().is_empty() {
            Some(crate::workspace::normalize_remote_path(&cwd))
        } else {
            meta.workspace
                .map(|w| crate::workspace::normalize_remote_path(&w))
        };
        agent
            .sessions()
            .upsert_remote_session_meta(super::RemoteSessionSummary {
                session_id: sid.to_string(),
                model: meta.model.unwrap_or_default(),
                started_at: meta.started_at.unwrap_or_else(chrono::Utc::now),
                message_count: meta.message_count,
                title: meta.title,
                workspace: ws,
                host: host.name,
            });
    }
    records
}

/// 切换活跃远程会话记录的工作目录（供远端 Worktree / 目录切换与下次重连沿用）。
pub async fn update_session_cwd(agent: &MinimalAgent, sid: &str, new_cwd: String) -> bool {
    if super::tailscale_remote::update_session_cwd(agent, sid, &new_cwd).await {
        return true;
    }
    let norm = crate::workspace::normalize_remote_path(&new_cwd);
    let host_opt = {
        let manager = agent.inner.remote_manager.lock().await;
        if let Some(handle) = manager.sessions.get(sid) {
            *handle.cwd.lock() = norm.clone();
            Some(handle.host.clone())
        } else {
            None
        }
    };
    let Some(host_name) = host_opt else {
        return false;
    };
    agent
        .inner
        .host_workspace
        .record_remote_workspace_used(&host_name, &norm, false);
    agent
        .sessions()
        .update_remote_session_meta_cwd(sid, norm.clone());
    if foreground_remote(agent).as_deref() == Some(sid) {
        agent
            .sessions()
            .set_foreground_remote_target_ws(Some((host_name, norm)));
    }
    true
}

/// 列出进程内全部已知远程会话（含 Tailscale P2P 与 SSH）。
pub async fn active_sessions(agent: &MinimalAgent) -> Vec<RemoteSessionRecord> {
    let mut list = super::tailscale_remote::active_sessions(agent).await;
    let manager = agent.inner.remote_manager.lock().await;
    list.extend(manager.sessions.iter().map(|(sid, h)| RemoteSessionRecord {
        sid: sid.clone(),
        host: h.host.clone(),
        cwd: h.current_cwd(),
        connected: h.is_connected(),
        disconnect_reason: h.disconnect_reason(),
    }));
    list
}

/// sid 是否为已知远程会话（含已断开但未手动销毁的会话，防止提交误落本地）。
pub async fn is_remote_session(agent: &MinimalAgent, sid: &str) -> bool {
    if super::tailscale_remote::is_session(agent, sid).await {
        return true;
    }
    let manager = agent.inner.remote_manager.lock().await;
    manager.sessions.contains_key(sid)
}

/// 把 Submission 写入远程目标（Tailscale WebSocket 或 SSH stdin；断开态拒绝回落本地）。
pub async fn submit_to_session(
    agent: &MinimalAgent,
    sid: &str,
    submission: zhuye_protocol::Submission,
) -> anyhow::Result<()> {
    if let Some(res) =
        super::tailscale_remote::submit_to_session(agent, sid, submission.clone()).await
    {
        return res;
    }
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
    if matches!(submission.op, zhuye_protocol::Op::UserInput { .. }) {
        let preview =
            super::session_coordinator::remote_meta::preview_title_from_op(&submission.op);
        agent
            .sessions()
            .touch_remote_session_input(sid, preview.as_deref());
    }
    Ok(())
}
