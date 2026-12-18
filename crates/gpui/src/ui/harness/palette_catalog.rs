//! 全局命令面板目录定义与命令分发执行逻辑。

use gpui_kit::component::IconName;
use gpui_kit::{App, Window};
use zhuye_desktop_host::services;

use crate::app::HostRuntime;
use crate::stores::{AgentStoreHandle, DockTabKind, PreferencesStore};
use crate::theme::{ThemePreference, ThemeState};
use crate::ui::nav::{NavController, NavRoute, ShellActions};

/// 全局命令面板可执行的动作枚举。
#[derive(Clone, Copy)]
pub(crate) enum PaletteAction {
    Navigate(NavRoute),
    NewChat,
    OpenImportDialog,
    Compact,
    Interrupt,
    ToggleRail,
    ToggleDock,
    ToggleTerminal,
    OpenDockTab(DockTabKind),
    SetTheme(ThemePreference),
    ToggleSemantic,
}

/// 命令面板条目元数据（用于模糊搜索与展示）。
#[derive(Clone)]
pub(crate) struct PaletteItem {
    pub(crate) id: &'static str,
    pub(crate) label_key: &'static str,
    pub(crate) keywords: &'static [&'static str],
    pub(crate) icon: IconName,
    pub(crate) category: &'static str,
    pub(crate) action: PaletteAction,
}

impl PaletteItem {
    /// 若该命令隶属可选插件，返回所依赖的插件裸名；核心内建命令返回 `None`。
    pub(crate) const fn required_plugin(&self) -> Option<&'static str> {
        match self.action {
            PaletteAction::Navigate(NavRoute::Remote) => Some("remote-connect"),
            _ => None,
        }
    }
}

/// 按当前活跃插件过滤命令面板目录（未安装或未启用插件不显现对应导航入口）。
pub(crate) fn visible_palette_catalog(cx: &App) -> Vec<PaletteItem> {
    palette_catalog()
        .into_iter()
        .filter(|item| {
            item.required_plugin()
                .is_none_or(|req| ShellActions::is_plugin_visible(req, cx))
        })
        .collect()
}

/// 返回全局命令面板全量命令目录。
pub(crate) fn palette_catalog() -> Vec<PaletteItem> {
    vec![
        PaletteItem {
            id: "ses.new",
            label_key: "nav.newChat",
            keywords: &["new", "chat", "home"],
            icon: IconName::Plus,
            category: "palette.cat.session",
            action: PaletteAction::NewChat,
        },
        PaletteItem {
            id: "ses.import",
            label_key: "palette.item.goImport",
            keywords: &["import", "claude", "codex", "session", "external", "jsonl"],
            icon: IconName::FileText,
            category: "palette.cat.session",
            action: PaletteAction::OpenImportDialog,
        },
        PaletteItem {
            id: "nav.home",
            label_key: "palette.item.goHome",
            keywords: &["home"],
            icon: IconName::Frame,
            category: "palette.cat.nav",
            action: PaletteAction::Navigate(NavRoute::Home),
        },
        PaletteItem {
            id: "nav.settings",
            label_key: "nav.settings",
            keywords: &["settings", "config", "preferences"],
            icon: IconName::Settings,
            category: "palette.cat.nav",
            action: PaletteAction::Navigate(NavRoute::Settings),
        },
        PaletteItem {
            id: "nav.auto",
            label_key: "nav.automation",
            keywords: &["automation", "workflow", "cron"],
            icon: IconName::Play,
            category: "palette.cat.nav",
            action: PaletteAction::Navigate(NavRoute::Automation),
        },
        PaletteItem {
            id: "nav.market",
            label_key: "nav.marketplace",
            keywords: &["plugins", "marketplace", "skills"],
            icon: IconName::Star,
            category: "palette.cat.nav",
            action: PaletteAction::Navigate(NavRoute::Marketplace),
        },
        PaletteItem {
            id: "nav.files",
            label_key: "nav.files",
            keywords: &["files", "tree", "editor"],
            icon: IconName::Folder,
            category: "palette.cat.nav",
            action: PaletteAction::Navigate(NavRoute::Files),
        },
        PaletteItem {
            id: "nav.git",
            label_key: "nav.git",
            keywords: &["git", "diff", "commit", "branch"],
            icon: IconName::FileText,
            category: "palette.cat.nav",
            action: PaletteAction::Navigate(NavRoute::Git),
        },
        PaletteItem {
            id: "nav.memory",
            label_key: "palette.item.goMemory",
            keywords: &["memory", "notes"],
            icon: IconName::BookOpen,
            category: "palette.cat.nav",
            action: PaletteAction::Navigate(NavRoute::Memory),
        },
        PaletteItem {
            id: "nav.mcp",
            label_key: "nav.mcp",
            keywords: &["mcp", "lsp", "tools"],
            icon: IconName::Network,
            category: "palette.cat.nav",
            action: PaletteAction::Navigate(NavRoute::Mcp),
        },
        PaletteItem {
            id: "nav.perms",
            label_key: "nav.permissions",
            keywords: &["permissions", "rules", "sandbox"],
            icon: IconName::Settings2,
            category: "palette.cat.nav",
            action: PaletteAction::Navigate(NavRoute::Permissions),
        },
        PaletteItem {
            id: "nav.usage",
            label_key: "nav.usage",
            keywords: &["usage", "cost", "tokens"],
            icon: IconName::ChartPie,
            category: "palette.cat.nav",
            action: PaletteAction::Navigate(NavRoute::Usage),
        },
        PaletteItem {
            id: "nav.trace",
            label_key: "traces.title",
            keywords: &["trace", "spans", "llm", "activity", "observability"],
            icon: IconName::Cpu,
            category: "palette.cat.nav",
            action: PaletteAction::Navigate(NavRoute::Trace),
        },
        PaletteItem {
            id: "nav.sandbox",
            label_key: "nav.sandbox",
            keywords: &["sandbox", "seatbelt", "security", "network"],
            icon: IconName::CircleCheck,
            category: "palette.cat.nav",
            action: PaletteAction::Navigate(NavRoute::Sandbox),
        },
        PaletteItem {
            id: "nav.remote",
            label_key: "nav.remote",
            keywords: &["remote", "ssh", "daemon", "tailscale"],
            icon: IconName::Globe,
            category: "palette.cat.nav",
            action: PaletteAction::Navigate(NavRoute::Remote),
        },
        PaletteItem {
            id: "nav.goals",
            label_key: "nav.goals",
            keywords: &["goals", "autonomy", "budget"],
            icon: IconName::Play,
            category: "palette.cat.nav",
            action: PaletteAction::Navigate(NavRoute::Goals),
        },
        PaletteItem {
            id: "nav.models",
            label_key: "models.title",
            keywords: &["models", "providers", "groups", "effort"],
            icon: IconName::Cpu,
            category: "palette.cat.nav",
            action: PaletteAction::Navigate(NavRoute::Models),
        },
        PaletteItem {
            id: "nav.prompts",
            label_key: "nav.prompts",
            keywords: &["prompts", "presets", "system"],
            icon: IconName::FileText,
            category: "palette.cat.nav",
            action: PaletteAction::Navigate(NavRoute::Prompts),
        },
        PaletteItem {
            id: "dock.insp",
            label_key: "inspector.title",
            keywords: &["inspector", "overview"],
            icon: IconName::Inspector,
            category: "palette.cat.shell",
            action: PaletteAction::OpenDockTab(DockTabKind::Inspector),
        },
        PaletteItem {
            id: "dock.browser",
            label_key: "bottom.browser",
            keywords: &["browser", "web"],
            icon: IconName::Globe,
            category: "palette.cat.shell",
            action: PaletteAction::OpenDockTab(DockTabKind::Browser),
        },
        PaletteItem {
            id: "dock.plan",
            label_key: "plan.title",
            keywords: &["plan"],
            icon: IconName::Menu,
            category: "palette.cat.shell",
            action: PaletteAction::OpenDockTab(DockTabKind::Plan),
        },
        PaletteItem {
            id: "dock.leaderboards",
            label_key: "leaderboards.tabTitle",
            keywords: &[
                "leaderboard",
                "models",
                "ranking",
                "cost",
                "benchmark",
                "price",
            ],
            icon: IconName::ChartPie,
            category: "palette.cat.shell",
            action: PaletteAction::OpenDockTab(DockTabKind::Leaderboards),
        },
        PaletteItem {
            id: "shell.rail",
            label_key: "shell.toggleSidebar",
            keywords: &["sidebar", "rail"],
            icon: IconName::PanelLeft,
            category: "palette.cat.shell",
            action: PaletteAction::ToggleRail,
        },
        PaletteItem {
            id: "shell.dock",
            label_key: "shell.toggleInspector",
            keywords: &["dock", "right"],
            icon: IconName::PanelRight,
            category: "palette.cat.shell",
            action: PaletteAction::ToggleDock,
        },
        PaletteItem {
            id: "shell.term",
            label_key: "head.terminal",
            keywords: &["terminal", "pty", "shell"],
            icon: IconName::SquareTerminal,
            category: "palette.cat.shell",
            action: PaletteAction::ToggleTerminal,
        },
        PaletteItem {
            id: "ses.compact",
            label_key: "slash.compact.desc",
            keywords: &["compact", "summarize"],
            icon: IconName::RefreshCw,
            category: "palette.cat.agent",
            action: PaletteAction::Compact,
        },
        PaletteItem {
            id: "ses.stop",
            label_key: "slash.interrupt.desc",
            keywords: &["stop", "interrupt", "cancel"],
            icon: IconName::Square,
            category: "palette.cat.agent",
            action: PaletteAction::Interrupt,
        },
        PaletteItem {
            id: "theme.dark",
            label_key: "palette.item.setThemeDark",
            keywords: &["dark", "theme"],
            icon: IconName::Moon,
            category: "palette.cat.theme",
            action: PaletteAction::SetTheme(ThemePreference::Dark),
        },
        PaletteItem {
            id: "theme.light",
            label_key: "palette.item.setThemeLight",
            keywords: &["light", "theme"],
            icon: IconName::Sun,
            category: "palette.cat.theme",
            action: PaletteAction::SetTheme(ThemePreference::Light),
        },
        PaletteItem {
            id: "theme.sys",
            label_key: "palette.item.setThemeSystem",
            keywords: &["system", "theme"],
            icon: IconName::Frame,
            category: "palette.cat.theme",
            action: PaletteAction::SetTheme(ThemePreference::System),
        },
        PaletteItem {
            id: "theme.mono",
            label_key: "settings.display.monochrome",
            keywords: &["monochrome", "semantic"],
            icon: IconName::Palette,
            category: "palette.cat.theme",
            action: PaletteAction::ToggleSemantic,
        },
    ]
}

/// 关闭命令面板并执行选定动作。
pub(crate) fn execute_palette_action(action: PaletteAction, window: &mut Window, cx: &mut App) {
    ShellActions::toggle_palette(Some(false), cx);
    match action {
        PaletteAction::Navigate(route) => NavController::navigate(route, cx),
        PaletteAction::NewChat => {
            NavController::start_new_chat(cx);
        }
        PaletteAction::OpenImportDialog => {
            crate::ui::harness::import_dialog::open_import_sessions_dialog(window, cx);
        }
        PaletteAction::Compact => {
            if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
                cx.spawn(async move |_| {
                    let _ = host
                        .spawn_agent(
                            |agent| async move { services::agent::compact(&agent, None).await },
                        )
                        .await;
                })
                .detach();
            }
        }
        PaletteAction::Interrupt => {
            if let (Some(host), Some(h)) = (
                cx.try_global::<HostRuntime>().cloned(),
                cx.try_global::<AgentStoreHandle>().cloned(),
            ) {
                h.0.update(cx, |s, _| s.interrupt(None, host.agent.clone()));
            }
        }
        PaletteAction::ToggleRail => ShellActions::toggle_rail(cx),
        PaletteAction::ToggleDock => ShellActions::toggle_dock(cx),
        PaletteAction::ToggleTerminal => ShellActions::toggle_term(cx),
        PaletteAction::OpenDockTab(kind) => ShellActions::open_dock_tab(kind, cx),
        PaletteAction::SetTheme(pref) => {
            let semantic = cx
                .try_global::<ThemeState>()
                .map(|s| s.semantic)
                .unwrap_or(true);
            ThemeState::set_appearance(pref, semantic, Some(window), cx);
            if let Some(p) = cx.try_global::<PreferencesStore>() {
                p.update(|d| d.theme = pref);
            }
        }
        PaletteAction::ToggleSemantic => {
            let semantic = ShellActions::toggle_semantic(cx);
            let pref = cx
                .try_global::<ThemeState>()
                .map(|s| s.preference)
                .unwrap_or(ThemePreference::System);
            ThemeState::set_appearance(pref, semantic, Some(window), cx);
        }
    }
}
