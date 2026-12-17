//! 统一远程传输目标模型：SSH 远程主机与 Tailscale 同账号 P2P 对端节点的共享标识与路由契约。

use serde::{Deserialize, Serialize};

use crate::state::remote::RemoteHost;

/// 远程工作区所属的底层传输协议。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RemoteTransportKind {
    /// 传统 OpenSSH 子进程 + 远端 `zhuye serve`。
    #[default]
    Ssh,
    /// 同 Tailscale 账号跨桌面端 P2P HTTP / WebSocket 服务。
    TailscalePeer,
}

/// Tailscale P2P 对端节点访问端点快照。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TailscalePeerEndpoint {
    /// 对端 Tailscale 节点 ID（持久化主键部分）。
    pub node_id: String,
    /// UI 展示名称（MagicDNS 或主机短名）。
    pub display_name: String,
    /// 可达基准 HTTP URL（如 `http://100.64.0.12:4732`）。
    pub base_url: String,
    /// MagicDNS 完整主机名（可选）。
    #[serde(default)]
    pub dns_name: String,
    /// 对端归属 Tailscale 登录名（如 `alice@github`）。
    #[serde(default)]
    pub owner_login: String,
    /// 可选 Bearer Token（用于 `SameUserPlusToken` / `TokenOnly` 鉴权模式）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_token: Option<String>,
}

/// 统一的远程目标定位枚举，供文件、搜索、Git、PTY 与对话提交路由共消费。
#[derive(Debug, Clone)]
pub enum RemoteTarget {
    Ssh {
        host: Box<RemoteHost>,
        password: Option<String>,
        cwd: String,
    },
    TailscalePeer {
        endpoint: TailscalePeerEndpoint,
        cwd: String,
    },
}

impl RemoteTarget {
    pub fn cwd(&self) -> &str {
        match self {
            Self::Ssh { cwd, .. } | Self::TailscalePeer { cwd, .. } => cwd,
        }
    }

    pub fn kind(&self) -> RemoteTransportKind {
        match self {
            Self::Ssh { .. } => RemoteTransportKind::Ssh,
            Self::TailscalePeer { .. } => RemoteTransportKind::TailscalePeer,
        }
    }
}

/// 构造 `WorkspaceInfo.remote_host` 与前景槽使用的规范 Tailscale 节点键名（`ts:<node_id>`）。
pub fn tailscale_peer_key(node_id: &str) -> String {
    let clean = node_id.trim().strip_prefix("ts:").unwrap_or(node_id.trim());
    format!("ts:{clean}")
}

/// 从 `remote_host` 标识解析是否为 Tailscale P2P 对端键名。
pub fn parse_tailscale_peer_key(remote_host: &str) -> Option<&str> {
    remote_host
        .trim()
        .strip_prefix("ts:")
        .filter(|id| !id.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peer_key_roundtrip_is_idempotent() {
        assert_eq!(tailscale_peer_key("n123"), "ts:n123");
        assert_eq!(tailscale_peer_key("ts:n123"), "ts:n123");
        assert_eq!(parse_tailscale_peer_key("ts:n123"), Some("n123"));
        assert_eq!(parse_tailscale_peer_key("prod-box"), None);
    }
}
