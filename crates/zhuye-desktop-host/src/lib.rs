//! 烛夜桌面（ZhuYe Desktop）纯 Rust 宿主运行时与领域协调层。
//!
//! 本 crate 承载 `MinimalAgent` 宿主状态机、会话切换与后台线程管理、
//! MCP / LSP 运行时接入、受控浏览器 CDP 后端、计算机操作与媒体后端、
//! 记忆 / Hook 持久化与远端 status HTTP 服务，供纯 Rust GPUI 前端与
//! 过渡期 Tauri 壳共同复用。

pub mod agent_state;
pub mod browser_backend;
pub mod domain;
pub mod error;
pub mod hook_store;
pub mod lsp_runtime;
pub mod mcp;
pub mod mcp_tools;
pub mod media_backend;
pub mod memory_store;
pub mod persistence;
pub mod runtime;
pub mod services;
pub mod session_replay;
pub mod shell_env;
pub mod shell_sessions;
pub mod state;
pub mod status_server;
pub mod workspace_state;

pub use error::{HostError, HostResult};
pub use runtime::{BoxFuture, HostPlatformSink};
pub use state::{AgentStatus, MinimalAgent, RemoteConfig, RemoteStatus};
