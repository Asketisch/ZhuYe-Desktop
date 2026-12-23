//! 纯 Rust GPUI 前端核心状态机与偏好管理模块集合。

pub mod agent;
pub mod aux_types;
pub mod browser_store;
pub mod diff_hunks;
pub mod editor_store;
mod event_gap;
pub mod failover;
pub mod failover_verdict;
pub mod notify;
mod pending_gates;
pub mod plugin_ui;
pub mod policy;
pub mod preferences;
pub mod queue;
pub mod reducer;
#[cfg(test)]
mod reducer_mobile_tests;
pub mod replay;
pub mod session;
pub mod shell_ui;
pub mod state_accessors;
pub mod turns;
pub mod types;

use agent::agent_effects;
pub use agent::{agent_store, session_effects};
pub use agent_store::{AgentStore, AgentStoreHandle};
pub use background_sessions::BackgroundSessionsStore;
pub use browser_store::{BrowserGpuFrame, BrowserStore, BrowserStoreHandle, browser_store};
pub use editor_store::{EditorStore, EditorStoreHandle};
pub use plugin_ui::{PluginUiHandle, PluginUiStore};
pub use preferences::{NotifyOptions, PreferencesStore};
use replay::replay_reconcile;
use session::{background_sessions, session_state};
pub use shell_ui::{DockTabKind, InspectorTab, ShellUiHandle, ShellUiStore};
pub use state_accessors::PendingTakeover;
pub use turns::{turns_question, turns_summary};
pub use types::{AgentState, Turn, TurnItem, TurnRunStatus};
