//! 纯 Rust GPUI 前端核心状态机与偏好管理模块集合。

pub mod agent;
pub mod aux_types;
mod background_sessions;
pub mod browser_store;
pub mod diff_hunks;
pub mod editor_store;
mod event_gap;
pub mod notify;
mod pending_gates;
pub mod policy;
pub mod preferences;
pub mod queue;
pub mod reducer;
pub mod replay;
mod session_state;
#[cfg(test)]
mod session_switch_tests;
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
pub use preferences::{NotifyOptions, PreferencesStore};
use replay::replay_reconcile;
pub use shell_ui::{DockTabKind, InspectorTab, ShellUiHandle, ShellUiStore};
pub use state_accessors::PendingTakeover;
pub use turns::{turns_question, turns_summary};
pub use types::{AgentState, Turn, TurnItem, TurnRunStatus};
