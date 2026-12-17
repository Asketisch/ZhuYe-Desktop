//! 烛夜桌面（ZhuYe Desktop）纯 Rust 宿主运行时与领域协调层。
//!
//! 本 crate 承载 `MinimalAgent` 宿主状态机、会话切换与后台线程管理、
//! MCP / LSP 运行时接入、受控浏览器 CDP 后端、计算机操作与媒体后端、
//! 记忆 / Hook 持久化与远端 status HTTP 服务，供纯 Rust GPUI 前端与
//! 过渡期 Tauri 壳共同复用。

pub(crate) mod browser_backend;
pub mod domain;
pub mod error;
pub(crate) mod hook_store;
pub(crate) mod http_client;
pub(crate) mod lsp_runtime;
pub(crate) mod mcp;
pub(crate) mod mcp_tools;
pub(crate) mod media_backend;
pub(crate) mod memory_store;
pub(crate) mod persistence;
pub mod runtime;
pub mod services;
pub(crate) mod session_replay;
pub(crate) mod shell_env;
pub(crate) mod shell_sessions;
pub mod state;
pub(crate) mod status_server;
pub(crate) mod tailscale_server;
pub(crate) mod win_process;
pub(crate) mod workspace;

pub use error::{HostError, HostResult};
pub use persistence::write_atomic;
pub use runtime::{BoxFuture, HostPlatformSink};
pub use shell_env::fix_process_path;
pub use state::{
    AgentStatus, MinimalAgent, RemoteConfig, RemoteStatus, RemoteTransportKind, ScopedSessionEvent,
    TailscalePeerEndpoint, TailscaleTrustMode, parse_tailscale_peer_key, tailscale_peer_key,
};
