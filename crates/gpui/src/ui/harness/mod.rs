//! Wave 1 核心工作台外壳视图模块集合（TitleBar / Sidebar / Dock / Inspector / StatusBar / Palette）。

pub mod bottom_dock;
pub mod dialogs;
pub mod dock;
mod dock_header;
pub mod dock_launcher;
pub mod dock_launcher_items;
#[cfg(all(test, feature = "test-support"))]
mod dock_launcher_tests;
pub mod dock_tabs;
#[cfg(all(test, feature = "test-support"))]
mod dock_ux_tests;
pub mod inbox_overlay;
pub mod inspector;
pub mod leaderboards;
mod leaderboards_chart;
mod leaderboards_chart_paint;
mod leaderboards_derive;
mod leaderboards_detail;
mod leaderboards_list;
#[cfg(all(test, feature = "test-support"))]
mod leaderboards_tests;
#[cfg(all(test, feature = "test-support"))]
mod menu_actions_tests;
pub mod palette;
pub mod palette_catalog;
pub mod plan_dock;
pub mod sidebar;
pub mod status_bar;
pub mod titlebar;
pub mod todo_capsule;
#[cfg(all(test, feature = "test-support"))]
mod todo_capsule_tests;
#[cfg(all(test, feature = "test-support"))]
mod ux_polish_tests;

pub use inspector::{inspector_git, inspector_ctx, inspector_ctx_contents, inspector_ctx_data, inspector_ctx_die, inspector_ctx_die_data, inspector_ctx_die_math, inspector_ctx_extract, inspector_ctx_kpis, inspector_ctx_layout, inspector_ctx_legend, inspector_ctx_map, inspector_ctx_turns, inspector_ctx_waffle};
pub use dialogs::{about_dialog, import_dialog, ssh_workspace_dialog};
use dialogs::{import_dialog_parts, import_dialog_state, ssh_workspace_dir, ssh_workspace_state};
pub use sidebar::{sidebar_ops, sidebar_row, sidebar_sections, sidebar_ws, sidebar_ws_ops};
pub use about_dialog::AboutDialog;
pub use bottom_dock::BottomTerminalDock;
pub use dock::DockPanelView;
pub use inspector::InspectorView;
pub use palette::{CommandPaletteView, InboxOverlay};
pub use plan_dock::PlanDockView;
pub use sidebar::SidebarView;
pub use status_bar::StatusBarView;
pub use titlebar::TitleBarView;
