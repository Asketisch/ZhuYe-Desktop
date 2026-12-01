//! Wave 1 核心工作台外壳视图模块集合（TitleBar / Sidebar / Dock / Inspector / StatusBar / Palette）。

pub mod bottom_dock;
pub mod dock;
pub mod dock_tabs;
pub mod inbox_overlay;
pub mod inspector;
pub mod inspector_git;
pub mod palette;
pub mod palette_catalog;
pub mod plan_dock;
pub mod sidebar;
pub mod sidebar_ops;
pub mod sidebar_row;
pub mod sidebar_sections;
pub mod status_bar;
pub mod titlebar;

pub use bottom_dock::BottomTerminalDock;
pub use dock::DockPanelView;
pub use inspector::InspectorView;
pub use palette::{CommandPaletteView, InboxOverlay};
pub use plan_dock::PlanDockView;
pub use sidebar::SidebarView;
pub use status_bar::StatusBarView;
pub use titlebar::TitleBarView;
