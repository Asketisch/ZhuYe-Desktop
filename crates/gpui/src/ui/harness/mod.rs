//! Wave 1 核心工作台外壳视图模块集合（TitleBar / Sidebar / Dock / Inspector / StatusBar / Palette）。

pub mod dialogs;
pub mod dock;
pub mod inbox_overlay;
pub mod inspector;
pub mod leaderboards;
#[cfg(all(test, feature = "test-support"))]
mod menu_actions_tests;
pub mod palette;
pub mod palette_catalog;
pub mod sidebar;
pub mod status_bar;
pub mod titlebar;
#[cfg(all(test, feature = "test-support"))]
mod titlebar_tests;
pub mod todo_capsule;
#[cfg(all(test, feature = "test-support"))]
mod ux_polish_tests;
pub mod window_controls;

use leaderboards::{
    leaderboards_chart, leaderboards_chart_paint, leaderboards_derive, leaderboards_detail,
    leaderboards_list,
};

pub use about_dialog::AboutDialog;
pub use bottom_dock::BottomTerminalDock;
pub use dialogs::{
    about_dialog, import_dialog, ssh_workspace_dialog, tailscale_workspace_dialog,
};
use dialogs::{import_dialog_parts, import_dialog_state, ssh_workspace_dir, ssh_workspace_state};
pub use dock::DockPanelView;
use dock::dock_header;
pub use dock::{bottom_dock, dock_launcher, dock_launcher_items, dock_tabs, plan_dock};
pub use inspector::InspectorView;
pub use inspector::{
    inspector_ctx, inspector_ctx_contents, inspector_ctx_data, inspector_ctx_die,
    inspector_ctx_die_data, inspector_ctx_die_math, inspector_ctx_extract, inspector_ctx_kpis,
    inspector_ctx_layout, inspector_ctx_legend, inspector_ctx_map, inspector_ctx_turns,
    inspector_ctx_waffle, inspector_git,
};
pub use palette::{CommandPaletteView, InboxOverlay};
pub use plan_dock::PlanDockView;
pub use sidebar::SidebarView;
pub use sidebar::{sidebar_ops, sidebar_row, sidebar_sections, sidebar_ws, sidebar_ws_ops};
pub use status_bar::StatusBarView;
pub use titlebar::TitleBarView;
