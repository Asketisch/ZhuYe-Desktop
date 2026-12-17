//! Tailscale 检测、同用户身份解析、节点清单发现与远程主机建议。
//!
//! 职责：
//! - 跨平台解析 `tailscale` CLI（支持 `ZHUYE_TAILSCALE_BIN`、`$PATH`、macOS App Bundle 与 Windows 默认安装目录）；
//! - 调用 `tailscale status --json=true` 解析本机 MagicDNS / IP、`Self.UserID`、`User` 资料及同 tailnet 在线 `Peer` 设备；
//! - 发生未安装、未运行或解析失败时优雅降级返回 `TailscaleStatus`（永不阻塞启动）。

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::process::Command;

/// 桌面 daemon 绑定的默认监听端口。
pub const DEFAULT_DAEMON_PORT: u16 = 4732;

/// 测试隔离覆盖 `tailscale` CLI 路径的环境变量。
pub const TAILSCALE_BIN_ENV: &str = "ZHUYE_TAILSCALE_BIN";

/// CLI 探测允许运行的最长时间。
const PROBE_TIMEOUT: Duration = Duration::from_millis(1500);

/// 当前登录的 Tailscale 用户身份资料（来自 `Self.UserID` + `User` 映射）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TailscaleUserProfile {
    /// Tailscale 用户数字 ID（同一账号下所有设备共享）。
    pub user_id: i64,
    /// 登录名（如 `alice@github` 或邮箱）。
    pub login_name: String,
    /// 显示名。
    pub display_name: String,
    /// 可选头像 URL。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_pic_url: Option<String>,
}

/// 同一 Tailnet 中的对端设备信息（标记是否属于同一 Tailscale 用户）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TailscalePeerDevice {
    /// Tailscale 节点 ID。
    pub node_id: String,
    /// 节点短主机名。
    pub host_name: String,
    /// MagicDNS 完整主机名（已去尾随 `.`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dns_name: Option<String>,
    /// 对端操作系统（如 `macOS` / `linux` / `windows`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<String>,
    /// 节点所属用户 ID。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_id: Option<i64>,
    /// 是否与本机处于同一 Tailscale 用户下（`peer.user_id == self.user_id`）。
    pub is_same_user: bool,
    /// Tailscale IPv4 列表（`100.x.y.z`）。
    #[serde(default)]
    pub ipv4: Vec<String>,
    /// Tailscale IPv6 列表（`fd7a:115c:a1e0::...`）。
    #[serde(default)]
    pub ipv6: Vec<String>,
    /// 对端是否在线。
    pub online: bool,
    /// 近期是否活跃直连/转发。
    pub active: bool,
    /// 最近在线时间戳文本。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<String>,
    /// 节点是否通告了 Tailscale SSH host keys。
    pub has_ssh_host_keys: bool,
}

/// 本地 Tailscale daemon 的自身状态、登录用户与对端设备快照。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TailscaleStatus {
    /// 是否找到并可执行 `tailscale` CLI 二进制文件。
    pub installed: bool,
    /// daemon 是否报告自身正在运行（BackendState == "Running"）。
    pub running: bool,
    /// 可获取时的 `tailscale version` 简短字符串。
    pub version: Option<String>,
    /// 完整的 MagicDNS 名称（例如 `node.tailnet.ts.net`）。
    pub dns_name: Option<String>,
    /// 短主机名（例如 `node`）。
    pub host_name: Option<String>,
    /// Tailnet 显示名称。
    pub tailnet_name: Option<String>,
    /// daemon 报告的 IPv4 地址。
    pub ipv4: Vec<String>,
    /// daemon 报告的 IPv6 地址。
    pub ipv6: Vec<String>,
    /// 由 `dns_name`（或 `ipv4[0]`）与默认端口拼出的 `host:port`。
    pub suggested_remote_host: Option<String>,
    /// 自由格式的诊断消息（探测错误、解析错误等）。
    pub message: Option<String>,
    /// 本机节点 ID。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_node_id: Option<String>,
    /// 本机登录的 Tailscale 用户身份。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_user: Option<TailscaleUserProfile>,
    /// 同 Tailnet 对端设备列表（同用户在线设备排在最前）。
    #[serde(default)]
    pub peers: Vec<TailscalePeerDevice>,
}

/// 按跨平台标准位置解析 `tailscale` CLI 可执行文件路径。
pub fn resolve_tailscale_bin() -> PathBuf {
    if let Some(ov) = std::env::var_os(TAILSCALE_BIN_ENV).filter(|v| !v.is_empty()) {
        return PathBuf::from(ov);
    }
    let exe_name = if cfg!(target_os = "windows") {
        "tailscale.exe"
    } else {
        "tailscale"
    };
    let mut dirs_to_check: Vec<PathBuf> = Vec::new();
    if let Some(path_str) = crate::shell_env::effective_path() {
        dirs_to_check.extend(std::env::split_paths(path_str.as_str()));
    } else if let Some(path_os) = std::env::var_os("PATH") {
        dirs_to_check.extend(std::env::split_paths(&path_os));
    }
    for dir in dirs_to_check {
        let cand = dir.join(exe_name);
        if cand.is_file() {
            return cand;
        }
    }
    #[cfg(target_os = "macos")]
    {
        let mac_app_cli = PathBuf::from("/Applications/Tailscale.app/Contents/MacOS/Tailscale");
        if mac_app_cli.is_file() {
            return mac_app_cli;
        }
    }
    #[cfg(target_os = "windows")]
    {
        for env_key in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(env_key).filter(|v| !v.is_empty()) {
                let cand = PathBuf::from(base).join("Tailscale").join("tailscale.exe");
                if cand.is_file() {
                    return cand;
                }
            }
        }
    }
    PathBuf::from(exe_name)
}

/// 探测本地 Tailscale daemon。始终返回 `Ok`——失败通过降级的 `TailscaleStatus` 暴露。
pub async fn detect() -> TailscaleStatus {
    match run_probe().await {
        Ok(mut status) => {
            status.suggested_remote_host = derive_suggested_host(&status);
            status
        }
        Err(reason) => degraded(None, reason),
    }
}

/// 返回桌面端 Tailscale 服务提示文本。
pub async fn daemon_command_preview() -> String {
    format!(
        "tailscale up && listen <tailscale-ip>:{} (same-user whois verified)",
        DEFAULT_DAEMON_PORT
    )
}

/// 解析 `tailscale status --json=true` 原始字节为结构化 `TailscaleStatus`。
pub fn parse_status_json(bytes: &[u8], version: Option<String>) -> Result<TailscaleStatus, String> {
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| format!("parse tailscale json: {e}"))?;

    let running = value
        .get("BackendState")
        .and_then(|v| v.as_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("Running"));

    let self_obj = value.get("Self");
    let self_node_id = self_obj
        .and_then(|s| s.get("ID"))
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned);
    let dns_name = self_obj
        .and_then(|s| s.get("DNSName"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim_end_matches('.').to_string())
        .filter(|s| !s.is_empty());
    let host_name = self_obj
        .and_then(|s| s.get("HostName"))
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned)
        .filter(|s| !s.is_empty());
    let tailnet_name = value
        .get("MagicDNSSuffix")
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            value
                .get("CurrentTailnet")
                .and_then(|t| t.get("Name"))
                .and_then(|v| v.as_str())
                .map(ToOwned::to_owned)
        });

    let self_uid = self_obj
        .and_then(|s| s.get("UserID"))
        .and_then(|v| v.as_i64());
    let user_map = parse_user_map(value.get("User"));
    let self_user = self_uid.and_then(|uid| user_map.get(&uid).cloned());

    let (ipv4, ipv6) = extract_ip_lists(
        value
            .get("TailscaleIPs")
            .or_else(|| self_obj.and_then(|s| s.get("TailscaleIPs"))),
    );

    let mut peers = Vec::new();
    if let Some(peer_obj) = value.get("Peer").and_then(|v| v.as_object()) {
        for (key, p) in peer_obj {
            let node_id = p
                .get("ID")
                .and_then(|v| v.as_str())
                .unwrap_or(key.as_str())
                .to_string();
            let p_host = p
                .get("HostName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let p_dns = p
                .get("DNSName")
                .and_then(|v| v.as_str())
                .map(|s| s.trim_end_matches('.').to_string())
                .filter(|s| !s.is_empty());
            if p_host.is_empty() && p_dns.is_none() {
                continue;
            }
            let p_uid = p.get("UserID").and_then(|v| v.as_i64());
            let is_same_user = self_uid.is_some_and(|su| p_uid == Some(su));
            let (p_v4, p_v6) = extract_ip_lists(p.get("TailscaleIPs"));
            let has_ssh_host_keys = p
                .get("sshHostKeys")
                .and_then(|v| v.as_array())
                .is_some_and(|arr| !arr.is_empty());
            peers.push(TailscalePeerDevice {
                node_id,
                host_name: if p_host.is_empty() {
                    p_dns
                        .as_deref()
                        .and_then(|d| d.split('.').next())
                        .unwrap_or("peer")
                        .to_string()
                } else {
                    p_host
                },
                dns_name: p_dns,
                os: p.get("OS").and_then(|v| v.as_str()).map(ToOwned::to_owned),
                user_id: p_uid,
                is_same_user,
                ipv4: p_v4,
                ipv6: p_v6,
                online: p.get("Online").and_then(|v| v.as_bool()).unwrap_or(false),
                active: p.get("Active").and_then(|v| v.as_bool()).unwrap_or(false),
                last_seen: p
                    .get("LastSeen")
                    .and_then(|v| v.as_str())
                    .map(ToOwned::to_owned),
                has_ssh_host_keys,
            });
        }
    }
    peers.sort_by(|a, b| {
        b.is_same_user
            .cmp(&a.is_same_user)
            .then_with(|| b.online.cmp(&a.online))
            .then_with(|| {
                a.host_name
                    .to_ascii_lowercase()
                    .cmp(&b.host_name.to_ascii_lowercase())
            })
    });

    let mut status = TailscaleStatus {
        installed: true,
        running,
        version,
        dns_name,
        host_name,
        tailnet_name,
        ipv4,
        ipv6,
        suggested_remote_host: None,
        message: None,
        self_node_id,
        self_user,
        peers,
    };
    status.suggested_remote_host = derive_suggested_host(&status);
    Ok(status)
}

fn parse_user_map(val: Option<&serde_json::Value>) -> HashMap<i64, TailscaleUserProfile> {
    let mut map = HashMap::new();
    let Some(obj) = val.and_then(|v| v.as_object()) else {
        return map;
    };
    for (k, u) in obj {
        let uid = u
            .get("ID")
            .and_then(|v| v.as_i64())
            .or_else(|| k.parse::<i64>().ok());
        let Some(user_id) = uid else { continue };
        let login_name = u
            .get("LoginName")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let display_name = u
            .get("DisplayName")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&login_name)
            .to_string();
        let profile_pic_url = u
            .get("ProfilePicURL")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        map.insert(
            user_id,
            TailscaleUserProfile {
                user_id,
                login_name,
                display_name,
                profile_pic_url,
            },
        );
    }
    map
}

fn extract_ip_lists(val: Option<&serde_json::Value>) -> (Vec<String>, Vec<String>) {
    let mut ipv4 = Vec::new();
    let mut ipv6 = Vec::new();
    if let Some(addrs) = val.and_then(|v| v.as_array()) {
        for ip in addrs {
            if let Some(s) = ip.as_str() {
                if s.contains(':') {
                    ipv6.push(s.to_string());
                } else {
                    ipv4.push(s.to_string());
                }
            }
        }
    }
    (ipv4, ipv6)
}

async fn run_probe() -> std::result::Result<TailscaleStatus, String> {
    let bin = resolve_tailscale_bin();
    let mut ver_cmd = Command::new(&bin);
    ver_cmd
        .arg("version")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::win_process::apply_windows_no_window_tokio(&mut ver_cmd);
    let version_output = tokio::time::timeout(PROBE_TIMEOUT, ver_cmd.output())
        .await
        .map_err(|_| "tailscale version timed out".to_string())?
        .map_err(|e| format!("tailscale CLI not found: {e}"))?;
    if !version_output.status.success() {
        return Err("tailscale CLI failed (not running?)".into());
    }
    let version = String::from_utf8_lossy(&version_output.stdout)
        .split_whitespace()
        .nth(1)
        .map(|s| s.trim_start_matches('v').to_string());

    let mut st_cmd = Command::new(&bin);
    st_cmd
        .args(["status", "--json=true"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::win_process::apply_windows_no_window_tokio(&mut st_cmd);
    let status_output = tokio::time::timeout(PROBE_TIMEOUT, st_cmd.output())
        .await
        .map_err(|_| "tailscale status timed out".to_string())?
        .map_err(|e| format!("tailscale status failed: {e}"))?;

    if !status_output.status.success() {
        return Err("tailscale status exited non-zero".into());
    }
    parse_status_json(&status_output.stdout, version)
}

fn derive_suggested_host(status: &TailscaleStatus) -> Option<String> {
    if let Some(dns) = &status.dns_name {
        return Some(format!("{dns}:{}", DEFAULT_DAEMON_PORT));
    }
    if let Some(ip) = status.ipv4.first() {
        return Some(format!("{ip}:{}", DEFAULT_DAEMON_PORT));
    }
    None
}

fn degraded(version: Option<String>, message: String) -> TailscaleStatus {
    TailscaleStatus {
        installed: false,
        running: false,
        version,
        dns_name: None,
        host_name: None,
        tailnet_name: None,
        ipv4: Vec::new(),
        ipv6: Vec::new(),
        suggested_remote_host: None,
        message: Some(message),
        self_node_id: None,
        self_user: None,
        peers: Vec::new(),
    }
}

#[cfg(test)]
#[path = "tailscale_tests.rs"]
mod tests;
