//! 纯 Rust 宿主服务层。
//!
//! 从 `src-tauri/src/commands/` 中抽离出的 UI 无关与 Tauri 无关业务逻辑，
//! 供 `zhuye-gpui`（直连调用）与 `src-tauri`（薄 IPC 适配层）共同消费。

pub mod agent;
pub mod agents;
pub mod config;
pub mod connect;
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
pub mod memory;
pub mod models;
pub mod notes;
pub mod orchestration;
pub mod permissions;
pub mod plugins;
pub mod preview;
pub mod prompts;
pub mod pty;
pub mod runtime_status;
pub mod search;
pub mod sessions;
pub mod shell;
pub mod skills;
pub mod telemetry;
pub mod workspaces;
