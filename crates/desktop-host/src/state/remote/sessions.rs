//! SSH 远程会话状态、历史会话发现（`$ZHUYE_HOME/sessions/`）与远端 Rollout 回放记录拉取。

use std::process::Stdio;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use parking_lot::Mutex as ParkingMutex;
use serde::{Deserialize, Serialize};
use tokio::process::{Child, ChildStdin};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use zhuye_protocol::{RolloutRecord, ThreadId};

use super::RemoteHost;
use super::transport::{
    SshCommandOpts, prepare_ssh_command_with_opts, sh_quote, spawn_error_message,
};

/// 远程会话连接运行态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum RemoteConnState {
    Connected,
    Disconnected {
        reason: Option<String>,
        exit_code: Option<i32>,
    },
}

/// 活跃子进程句柄（仅在 `Connected` 期持有；断线或销毁时释放）。
pub struct RemoteProcess {
    pub child: Mutex<Child>,
    pub stdin: Mutex<ChildStdin>,
    pub cancel: CancellationToken,
}

/// 一个远程会话记录（支持断线后保留上下文与 `--resume` 原路恢复）。
pub struct RemoteSessionHandle {
    /// 所属远程主机完整配置快照（重连 / 代理文件与 Git 操作复用）。
    pub host_config: RemoteHost,
    /// 主机显示名。
    pub host: String,
    /// 远端工作目录。
    pub cwd: ParkingMutex<String>,
    /// 连接状态。
    pub state: ParkingMutex<RemoteConnState>,
    /// 底层 SSH `zhuye serve` 进程句柄。
    pub process: Mutex<Option<Arc<RemoteProcess>>>,
}

impl RemoteSessionHandle {
    pub fn is_connected(&self) -> bool {
        matches!(*self.state.lock(), RemoteConnState::Connected)
    }

    pub fn disconnect_reason(&self) -> Option<String> {
        match &*self.state.lock() {
            RemoteConnState::Connected => None,
            RemoteConnState::Disconnected { reason, exit_code } => match (reason, exit_code) {
                (Some(r), _) if !r.trim().is_empty() => Some(r.clone()),
                (_, Some(code)) => Some(format!("SSH 进程已退出（退出码 {code}）")),
                _ => Some("SSH 连接已断开".to_string()),
            },
        }
    }

    pub fn current_cwd(&self) -> String {
        self.cwd.lock().clone()
    }
}

/// 进程内已知远程会话摘要（含活跃与可恢复断线会话）。
#[derive(Debug, Clone)]
pub struct RemoteSessionRecord {
    pub sid: String,
    pub host: String,
    pub cwd: String,
    pub connected: bool,
    pub disconnect_reason: Option<String>,
}

/// 远端磁盘上的历史会话摘要（来自 `$ZHUYE_HOME/sessions/**/*.jsonl`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteHistorySession {
    pub sid: String,
    pub host: String,
    pub cwd: String,
    pub model: Option<String>,
    pub title: Option<String>,
    pub started_at: Option<String>,
    pub message_count: usize,
}

/// 若未指定远端工作目录，通过登录 shell 获取远端默认目录（`$HOME`）。
pub async fn resolve_remote_cwd(
    host: &RemoteHost,
    password: Option<&str>,
    known_hosts_file: Option<String>,
    requested_cwd: &str,
) -> Result<String, String> {
    let trimmed = requested_cwd.trim();
    if !trimmed.is_empty() {
        return Ok(trimmed.to_string());
    }
    if let Some(def) = host
        .default_cwd
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Ok(def.to_string());
    }
    let opts = SshCommandOpts {
        known_hosts_file: known_hosts_file.clone(),
        strict_host_key: known_hosts_file.as_ref().map(|_| "yes"),
        ..Default::default()
    };
    let (mut cmd, bin, guard) = prepare_ssh_command_with_opts(host, "exec pwd", password, opts)?;
    cmd.stdin(Stdio::null());
    let out = cmd
        .output()
        .await
        .map_err(|e| spawn_error_message(&bin, e))?;
    drop(guard);
    let cwd = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !out.status.success() || cwd.is_empty() {
        return Err("未能解析远端默认目录（请在连接前手动填写工作目录）".to_string());
    }
    Ok(cwd)
}

/// 从 `RolloutRecord::Message` payload 提取可读预览作会话标题兜底。
fn preview_user_message(content: &serde_json::Value) -> Option<String> {
    let raw = if let Some(s) = content.as_str() {
        s.to_string()
    } else {
        let arr = content.as_array()?;
        arr.iter()
            .filter_map(|item| item.get("text").and_then(|v| v.as_str()))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let collapsed: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(60).collect())
}

/// 解析远端 `find + grep` 流出的 `__ZHUYE_HIST__\t...` 历史行。
pub fn parse_remote_history_lines(host_name: &str, stdout: &str) -> Vec<RemoteHistorySession> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        let Some(rest) = line.strip_prefix("__ZHUYE_HIST__\t") else {
            continue;
        };
        let parts: Vec<&str> = rest.splitn(5, '\t').collect();
        if parts.len() < 4 {
            continue;
        }
        let sid_file = parts[0].trim();
        let count: usize = parts[1].trim().parse().unwrap_or(0);
        let custom_title = parts[2].trim();
        let meta_raw = parts[3].trim();
        let first_u_raw = parts.get(4).map(|s| s.trim()).unwrap_or("");
        if meta_raw.is_empty() {
            continue;
        }
        let Ok(RolloutRecord::SessionMeta {
            session_id,
            model,
            started_at,
            workspace,
            parent_session_id,
        }) = serde_json::from_str::<RolloutRecord>(meta_raw)
        else {
            continue;
        };
        if parent_session_id.is_some() {
            continue;
        }
        let title = if !custom_title.is_empty() {
            Some(custom_title.to_string())
        } else if let Ok(RolloutRecord::Message { content, .. }) =
            serde_json::from_str::<RolloutRecord>(first_u_raw)
        {
            preview_user_message(&content)
        } else {
            None
        };
        let sid_str = if sid_file.is_empty() {
            session_id.to_string()
        } else {
            sid_file.to_string()
        };
        let ts: DateTime<Utc> = started_at;
        out.push(RemoteHistorySession {
            sid: sid_str,
            host: host_name.to_string(),
            cwd: workspace.unwrap_or_default(),
            model: (!model.is_empty()).then_some(model),
            title,
            started_at: Some(ts.to_rfc3339()),
            message_count: count.saturating_sub(1),
        });
    }
    out
}

/// 列举远端主机 `$ZHUYE_HOME/sessions/` 下的历史主会话（最近活跃优先）。
pub async fn fetch_remote_history_sessions(
    host: &RemoteHost,
    password: Option<&str>,
    known_hosts_file: Option<String>,
    limit: usize,
) -> Result<Vec<RemoteHistorySession>, String> {
    let cap = limit.clamp(1, 50);
    let script = format!(
        "sdir=\"${{ZHUYE_HOME:-$HOME/.zhuye}}/sessions\"; \
         [ -d \"$sdir\" ] || exit 0; \
         find \"$sdir\" -name '*.jsonl' -type f -exec ls -1t {{}} + 2>/dev/null | head -n {cap} | while IFS= read -r f; do \
           sid=$(basename \"$f\" .jsonl); \
           meta=$(grep -m1 '\"session_meta\"' \"$f\" 2>/dev/null || true); \
           first_u=$(grep -m1 '\"role\":\"user\"' \"$f\" 2>/dev/null || true); \
           cnt=$(wc -l < \"$f\" 2>/dev/null | tr -d ' '); \
           namef=\"$sdir/_names/${{sid}}.name\"; \
           title=\"\"; \
           [ -f \"$namef\" ] && title=$(head -n1 \"$namef\" | tr '\\t\\r\\n' '   '); \
           printf '__ZHUYE_HIST__\\t%s\\t%s\\t%s\\t%s\\t%s\\n' \"$sid\" \"${{cnt:-0}}\" \"$title\" \"$meta\" \"$first_u\"; \
         done"
    );
    let opts = SshCommandOpts {
        known_hosts_file: known_hosts_file.clone(),
        strict_host_key: known_hosts_file.as_ref().map(|_| "yes"),
        control_path: super::transport::unix_control_path(),
        ..Default::default()
    };
    let (mut cmd, bin, guard) = prepare_ssh_command_with_opts(host, &script, password, opts)?;
    cmd.stdin(Stdio::null());
    let out = tokio::time::timeout(std::time::Duration::from_secs(15), cmd.output())
        .await
        .map_err(|_| "获取远端历史会话列表超时".to_string())?
        .map_err(|e| spawn_error_message(&bin, e))?;
    drop(guard);
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "读取远端历史会话失败(退出码 {:?}): {}",
            out.status.code(),
            stderr.trim()
        ));
    }
    Ok(parse_remote_history_lines(
        &host.name,
        &String::from_utf8_lossy(&out.stdout),
    ))
}

/// 读取远端指定 UUID 会话的 `.jsonl` 全量记录，用于桌面本地复原消息气泡。
pub async fn fetch_remote_rollout_records(
    host: &RemoteHost,
    password: Option<&str>,
    known_hosts_file: Option<String>,
    sid: &str,
) -> Result<Vec<RolloutRecord>, String> {
    let tid = ThreadId::parse_str(sid.trim()).map_err(|_| format!("无效的远端会话 UUID: {sid}"))?;
    let clean_sid = tid.to_string();
    let script = format!(
        "sdir=\"${{ZHUYE_HOME:-$HOME/.zhuye}}/sessions\"; \
         [ -d \"$sdir\" ] || exit 0; \
         f=$(find \"$sdir\" -name {}.jsonl -type f | head -n1); \
         [ -n \"$f\" ] && cat \"$f\" || true",
        sh_quote(&clean_sid)
    );
    let opts = SshCommandOpts {
        known_hosts_file: known_hosts_file.clone(),
        strict_host_key: known_hosts_file.as_ref().map(|_| "yes"),
        control_path: super::transport::unix_control_path(),
        ..Default::default()
    };
    let (mut cmd, bin, guard) = prepare_ssh_command_with_opts(host, &script, password, opts)?;
    cmd.stdin(Stdio::null());
    let out = tokio::time::timeout(std::time::Duration::from_secs(20), cmd.output())
        .await
        .map_err(|_| format!("拉取远端会话历史超时({clean_sid})"))?
        .map_err(|e| spawn_error_message(&bin, e))?;
    drop(guard);
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "读取远端会话记录失败(退出码 {:?}): {}",
            out.status.code(),
            stderr.trim()
        ));
    }
    let mut records = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if let Ok(rec) = serde_json::from_str::<RolloutRecord>(t) {
            records.push(rec);
        }
    }
    Ok(records)
}
