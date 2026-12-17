//! 纯 Rust 宿主服务层。
//!
//! 承载与 GUI 框架解耦的桌面宿主服务与协调逻辑，
//! 供 `gpui`（直连调用）与 `examples/desktop_ipc_bridge`（无头桥接）共同消费。

pub mod agent;
pub mod agents;
pub mod auth;
pub mod browser;
pub mod config;
pub mod connect;
pub mod download;
pub mod effort;
pub mod export;
pub mod files;
pub mod git;
pub mod health;
pub mod leaderboards;
#[cfg(test)]
mod leaderboards_tests;
pub mod lsp;
pub mod maintenance;
pub mod mcp;
pub mod mcp_oauth;
pub mod memory;
pub mod models;
pub mod notes;
pub mod orchestration;
pub mod permissions;
pub mod plugins;
pub mod preference;
pub mod preview;
pub mod prompts;
pub mod pty;
pub mod runtime_status;
pub(crate) mod tailscale_pty;
pub mod search;
pub mod sessions;
pub mod shell;
pub mod skills;
pub mod skills_accel;
pub mod telemetry;
pub mod workspaces;

use prompts::prompts_unbound;
