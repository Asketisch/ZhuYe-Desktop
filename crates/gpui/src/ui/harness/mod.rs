//! Wave 1 核心工作台外壳视图模块集合（TitleBar / Sidebar / Dock / Inspector / StatusBar / Palette）。

pub mod about_dialog;
pub mod bottom_dock;
#[cfg(all(test, feature = "test-support"))]
mod context_ring_tests;
pub mod dock;
mod dock_header;
pub mod dock_launcher;
pub mod dock_launcher_items;
#[cfg(all(test, feature = "test-support"))]
mod dock_launcher_tests;
pub mod dock_tabs;
#[cfg(all(test, feature = "test-support"))]
mod dock_ux_tests;
pub mod import_dialog;
#[cfg(all(test, feature = "test-support"))]
mod import_dialog_fixtures;
mod import_dialog_parts;
mod import_dialog_state;
#[cfg(all(test, feature = "test-support"))]
mod import_dialog_tests;
pub mod inbox_overlay;
pub mod inspector;
pub mod inspector_ctx;
pub mod inspector_ctx_contents;
pub mod inspector_ctx_data;
pub mod inspector_ctx_die;
pub mod inspector_ctx_die_data;
mod inspector_ctx_die_hud;
pub mod inspector_ctx_die_math;
mod inspector_ctx_die_paint;
#[cfg(all(test, feature = "test-support"))]
mod inspector_ctx_die_tests;
pub mod inspector_ctx_extract;
pub mod inspector_ctx_kpis;
pub mod inspector_ctx_layout;
pub mod inspector_ctx_legend;
pub mod inspector_ctx_map;
#[cfg(all(test, feature = "test-support"))]
mod inspector_ctx_tests;
pub mod inspector_ctx_turns;
pub mod inspector_ctx_waffle;
pub mod inspector_git;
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
#[cfg(all(test, feature = "test-support"))]
mod sidebar_live_sync_tests;
pub mod sidebar_ops;
pub mod sidebar_row;
pub mod sidebar_sections;
pub mod sidebar_ws;
#[cfg(all(test, feature = "test-support"))]
mod sidebar_ws_fold_tests;
pub mod sidebar_ws_ops;
#[cfg(all(test, feature = "test-support"))]
mod sidebar_ws_tests;
mod ssh_workspace_async;
pub mod ssh_workspace_dialog;
mod ssh_workspace_dir;
mod ssh_workspace_state;
#[cfg(all(test, feature = "test-support"))]
mod ssh_workspace_tests;
pub mod status_bar;
pub mod titlebar;
pub mod todo_capsule;
#[cfg(all(test, feature = "test-support"))]
mod todo_capsule_tests;
#[cfg(all(test, feature = "test-support"))]
mod ux_polish_tests;

pub use about_dialog::AboutDialog;
pub use bottom_dock::BottomTerminalDock;
pub use dock::DockPanelView;
pub use inspector::InspectorView;
pub use palette::{CommandPaletteView, InboxOverlay};
pub use plan_dock::PlanDockView;
pub use sidebar::SidebarView;
pub use status_bar::StatusBarView;
pub use titlebar::TitleBarView;
