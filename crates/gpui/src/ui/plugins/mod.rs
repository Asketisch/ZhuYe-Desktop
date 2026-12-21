//! 桌面端 WASM 插件原生 UI 承载层（SDUI 渲染器、动态视图宿主、权限同意框与 DevTools）。

pub mod consent_dialog;
pub mod devtools_panel;
pub mod plugin_page_host;
mod sdui_controls;
pub mod sdui_renderer;

use gpui_kit::component::IconName;

/// 将插件清单声明的图标短名映射为 `gpui_kit::component::IconName`（未知名称安全回退 `Star`）。
pub fn icon_from_name(raw: Option<&str>) -> IconName {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("settings" | "gear") => IconName::Settings,
        Some("palette" | "theme") => IconName::Palette,
        Some("file" | "doc" | "note" | "notes") => IconName::FileText,
        Some("folder") => IconName::Folder,
        Some("terminal" | "shell") => IconName::SquareTerminal,
        Some("globe" | "web" | "link") => IconName::Globe,
        Some("bot" | "agent") => IconName::Bot,
        Some("cpu" | "chip" | "wasm") => IconName::Cpu,
        Some("search") => IconName::Search,
        Some("play" | "run") => IconName::Play,
        Some("code") => IconName::FileText,
        Some("bell" | "notify") => IconName::Bell,
        Some("check") => IconName::CircleCheck,
        Some("alert" | "warn") => IconName::CircleAlert,
        Some("book" | "wiki") => IconName::BookOpen,
        Some("network" | "api") => IconName::Network,
        Some("plus" | "add") => IconName::Plus,
        Some("refresh") => IconName::RefreshCw,
        _ => IconName::Star,
    }
}
