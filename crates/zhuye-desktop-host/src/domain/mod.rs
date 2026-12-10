//! 桌面侧 UI 无关领域服务层（原 `zhuye-app-core` 并入）。
//!
//! 每个子模块承载与 GUI 框架（`gpui` / `gpui-kit`）及宿主机并发状态无关的
//! 纯领域服务、类型抽象与上游 `zhuye-*` 桌面胶水。
//!
//! 关键约束：
//! - 禁止引入 `gpui` / `gpui-kit` / `ratatui` / `crossterm` / `tauri` / `iced`
//! - 仅依赖 UI 无关的 `zhuye-*` crate（`protocol` / `task` / `discussion` 等）
//!
//! 重叠收敛（v0.2）：上游把 `actor` / `squad` / `autopilot` / `activity` /
//! `side-channel` / `pricing` / `kms` / `paths` / `sandbox` 解析 / `rollout` 导出
//! 并入框架本体后，本层对应实现已删除，直接消费 submodule crate（`zhuye_task` /
//! `zhuye_stream` / `zhuye_telemetry` / `zhuye_core` / `zhuye_llm` / `zhuye_kms` /
//! `zhuye_config::paths` / `zhuye_sandbox`）。此处保留桌面侧装配与查询领域实现。

#![deny(missing_docs)]

pub mod activity;
pub mod browser;
pub mod codec;
pub mod config_health;
pub mod discussion;
pub(crate) mod discussion_events;
pub mod download_mirrors;
pub mod git_branch;
pub mod leaderboards;
#[cfg(test)]
mod leaderboards_tests;
pub mod media;
pub mod pipeline;
pub mod prompt_env;
pub mod recall_hook;
pub mod sandbox;
pub mod session_import;
pub mod session_title;
#[cfg(test)]
mod session_title_tests;
pub mod stats;
pub mod tailscale;
pub mod traces;
pub mod worktree;
