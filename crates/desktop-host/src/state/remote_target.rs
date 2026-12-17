//! 统一远程传输目标模型：复用 `zhuye_remote_ipc` 并定义宿主内部路由引用。

pub use zhuye_remote_ipc::{
    RemoteTransportKind, TailscalePeerEndpoint, parse_tailscale_peer_key, tailscale_peer_key,
};

/// 宿主侧无凭据的轻量前景远程目标路由引用（供 files / search / git / pty 透明委派 Sidecar）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteTargetRef {
    /// 主机键（SSH 主机名或 `"ts:<node_id>"`）。
    pub host_key: String,
    /// 远端工作区绝对目录。
    pub cwd: String,
    /// 是否走 Tailscale P2P HTTP/WS 协议。
    pub is_tailscale: bool,
}

impl RemoteTargetRef {
    pub fn from_host_and_cwd(host_key: String, cwd: String) -> Self {
        let is_tailscale = parse_tailscale_peer_key(&host_key).is_some();
        Self {
            host_key,
            cwd,
            is_tailscale,
        }
    }
}
