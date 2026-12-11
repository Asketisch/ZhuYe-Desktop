//! 纯 Rust GPUI Harness 主应用外壳、全局快捷键与 Wave 1/Wave 2 视图调度根。

pub mod connect;
pub mod conversation;
pub mod fuzzy;
pub mod harness;
pub mod input;
pub mod knowledge;
pub mod nav;
pub mod orchestration;
pub mod primitives;
pub mod settings;
pub mod status_dot;
pub mod telemetry;
#[cfg(test)]
pub mod tests;
#[cfg(test)]
pub mod wave2_tests;
#[cfg(test)]
pub mod wave3_tests;
pub mod workbench;
pub(crate) mod workspace_tokens;

use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;

use crate::app::HostRuntime;
use crate::os::actions::{MenuActionDispatcher, MenuCommand};
use crate::stores::{AgentStoreHandle, ShellUiHandle, ShellUiStore};
use crate::theme::tokens::{RADIUS_MD, ZhuyeTheme};
use crate::ui::connect::{HooksPageView, RemotePageView, SandboxPageView};
use crate::ui::conversation::ChatView;
use crate::ui::harness::{
    BottomTerminalDock, CommandPaletteView, DockPanelView, InboxOverlay, SidebarView,
    StatusBarView, TitleBarView,
};
use crate::ui::knowledge::{
    MarketplacePageView, MarketplaceTab, McpPageView, MemoryPageView, ModelsPageView,
    PermissionsPageView, PromptsPageView,
};
use crate::ui::nav::{NavController, NavRoute, ShellActions};
use crate::ui::orchestration::{AutomationPageView, GoalsPageView};
use gpui_kit::{MouseButton, MouseMoveEvent};

use crate::stores::PreferencesStore;
use crate::ui::harness::plan_dock::{
    PlanSurfaceSnapshot, PlanSurfacingTracker, sync_plan_surfacing,
};
use crate::ui::primitives::{
    badge_pill, dismiss_toast, pill_btn, sync_toast_auto_dismiss, theme, toast_overlay, tr,
};
use crate::ui::settings::SettingsView;
use crate::ui::telemetry::{TracePageView, UsagePageView};
use crate::ui::workbench::{BrowserPanelView, FilesPageView, GitPageView};
use crate::widgets::browser::BrowserCanvasView;
use crate::widgets::markdown::ImageLightbox;

/// 桌面工作台外壳根视图（取代 Phase 2 的 `BootstrapShellView`）。
pub struct HarnessAppShell {
    titlebar: Entity<TitleBarView>,
    pub(crate) sidebar: Entity<SidebarView>,
    pub chat: Entity<ChatView>,
    pub dock: Entity<DockPanelView>,
    pub(crate) bottom_dock: Entity<BottomTerminalDock>,
    status_bar: Entity<StatusBarView>,
    palette: Entity<CommandPaletteView>,
    inbox: Entity<InboxOverlay>,
    files_page: Option<Entity<FilesPageView>>,
    git_page: Option<Entity<GitPageView>>,
    pub(crate) memory_page: Option<Entity<MemoryPageView>>,
    models_page: Option<Entity<ModelsPageView>>,
    prompts_page: Option<Entity<PromptsPageView>>,
    mcp_page: Option<Entity<McpPageView>>,
    pub(crate) marketplace_page: Option<Entity<MarketplacePageView>>,
    permissions_page: Option<Entity<PermissionsPageView>>,
    automation_page: Option<Entity<AutomationPageView>>,
    hooks_page: Option<Entity<HooksPageView>>,
    remote_page: Option<Entity<RemotePageView>>,
    goals_page: Option<Entity<GoalsPageView>>,
    trace_page: Option<Entity<TracePageView>>,
    usage_page: Option<Entity<UsagePageView>>,
    pub(crate) sandbox_page: Option<Entity<SandboxPageView>>,
    pub(crate) settings_view: Option<Entity<SettingsView>>,
    plan_surfacing: PlanSurfacingTracker,
    toast_timers: std::collections::BTreeMap<String, gpui_kit::Task<()>>,
    last_width: f32,
}

impl HarnessAppShell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let nav = NavController::entity(cx);
        let browser = cx.new(BrowserCanvasView::new);
        let browser_panel = cx.new(|cx| BrowserPanelView::new(browser, window, cx));
        let lightbox = cx.new(ImageLightbox::new);

        let titlebar = cx.new(TitleBarView::new);
        let sidebar = cx.new(|cx| SidebarView::new(window, cx));
        let chat = cx.new(|cx| ChatView::new(lightbox.clone(), window, cx));
        let dock = cx.new(|cx| DockPanelView::new(browser_panel, lightbox, window, cx));
        let bottom_dock = cx.new(BottomTerminalDock::new);
        let status_bar = cx.new(StatusBarView::new);
        let palette = cx.new(|cx| CommandPaletteView::new(window, cx));
        let inbox = cx.new(|_| InboxOverlay::new());

        cx.observe_global::<crate::i18n::I18nState>(|_, cx| cx.notify())
            .detach();
        cx.observe(&nav, |_, _, cx| cx.notify()).detach();
        if let Some(shell) = cx.try_global::<ShellUiHandle>().map(|h| h.0.clone()) {
            cx.observe(&shell, |_, _, cx| cx.notify()).detach();
        }
        let mut toast_timers = std::collections::BTreeMap::new();
        if let Some(agent_store) = cx.try_global::<AgentStoreHandle>().map(|h| h.0.clone()) {
            let initial_toasts = agent_store.read(cx).state().toasts().to_vec();
            sync_toast_auto_dismiss(
                &mut toast_timers,
                &initial_toasts,
                cx,
                |v: &mut Self, id| {
                    v.toast_timers.remove(id);
                },
            );
            cx.observe(&agent_store, |this, store, cx| {
                let st = store.read(cx).state();
                let snap = PlanSurfaceSnapshot::from_state(st);
                let toasts = st.toasts().to_vec();
                sync_plan_surfacing(&mut this.plan_surfacing, snap, cx);
                sync_toast_auto_dismiss(&mut this.toast_timers, &toasts, cx, |v, id| {
                    v.toast_timers.remove(id);
                });
                cx.notify();
            })
            .detach();
        }

        // 将原生菜单栏导航与视图切换命令同步到 UI 导航根。
        MenuActionDispatcher::on_command(cx, |cmd, cx| match cmd {
            MenuCommand::NewAgent => {
                if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                    h.0.update(cx, |s, cx| s.clear_to_home(cx));
                }
                NavController::go_home(cx);
            }
            MenuCommand::Interrupt => {
                if let (Some(host), Some(h)) = (
                    cx.try_global::<HostRuntime>().cloned(),
                    cx.try_global::<AgentStoreHandle>().cloned(),
                ) {
                    h.0.update(cx, |s, _| s.interrupt(None, host.agent.clone()));
                }
            }
            MenuCommand::OpenSettings => NavController::navigate(NavRoute::Settings, cx),
            MenuCommand::ToggleSidebar => ShellActions::toggle_rail(cx),
            MenuCommand::ToggleTerminal => ShellActions::toggle_term(cx),
            _ => {}
        });

        Self {
            titlebar,
            sidebar,
            chat,
            dock,
            bottom_dock,
            status_bar,
            palette,
            inbox,
            files_page: None,
            git_page: None,
            memory_page: None,
            models_page: None,
            prompts_page: None,
            mcp_page: None,
            marketplace_page: None,
            permissions_page: None,
            automation_page: None,
            hooks_page: None,
            remote_page: None,
            goals_page: None,
            trace_page: None,
            usage_page: None,
            sandbox_page: None,
            settings_view: None,
            plan_surfacing: PlanSurfacingTracker::default(),
            toast_timers,
            last_width: 0.0,
        }
    }

    fn render_secondary_route(
        &mut self,
        route: NavRoute,
        t: &ZhuyeTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        match route {
            NavRoute::Files => {
                let v = self
                    .files_page
                    .get_or_insert_with(|| cx.new(|cx| FilesPageView::new(window, cx)))
                    .clone();
                v.into_any_element()
            }
            NavRoute::Git => {
                let v = self
                    .git_page
                    .get_or_insert_with(|| cx.new(|cx| GitPageView::new(window, cx)))
                    .clone();
                v.into_any_element()
            }
            NavRoute::Memory => {
                let v = self
                    .memory_page
                    .get_or_insert_with(|| cx.new(|cx| MemoryPageView::new(false, window, cx)))
                    .clone();
                v.into_any_element()
            }
            NavRoute::Models => {
                let v = self
                    .models_page
                    .get_or_insert_with(|| cx.new(ModelsPageView::new))
                    .clone();
                v.into_any_element()
            }
            NavRoute::Prompts => {
                let v = self
                    .prompts_page
                    .get_or_insert_with(|| cx.new(PromptsPageView::new))
                    .clone();
                v.into_any_element()
            }
            NavRoute::Mcp => {
                let v = self
                    .mcp_page
                    .get_or_insert_with(|| cx.new(|cx| McpPageView::new(false, window, cx)))
                    .clone();
                v.into_any_element()
            }
            NavRoute::Marketplace => {
                let v = self
                    .marketplace_page
                    .get_or_insert_with(|| {
                        cx.new(|cx| {
                            MarketplacePageView::new(false, MarketplaceTab::Skills, window, cx)
                        })
                    })
                    .clone();
                v.into_any_element()
            }
            NavRoute::Permissions => {
                let v = self
                    .permissions_page
                    .get_or_insert_with(|| cx.new(|cx| PermissionsPageView::new(false, window, cx)))
                    .clone();
                v.into_any_element()
            }
            NavRoute::Automation => {
                let v = self
                    .automation_page
                    .get_or_insert_with(|| cx.new(|cx| AutomationPageView::new(false, window, cx)))
                    .clone();
                v.into_any_element()
            }
            NavRoute::Hooks => {
                let v = self
                    .hooks_page
                    .get_or_insert_with(|| cx.new(|cx| HooksPageView::new(false, cx)))
                    .clone();
                v.into_any_element()
            }
            NavRoute::Remote => {
                let v = self
                    .remote_page
                    .get_or_insert_with(|| cx.new(|cx| RemotePageView::new(false, window, cx)))
                    .clone();
                v.into_any_element()
            }
            NavRoute::Goals => {
                let v = self
                    .goals_page
                    .get_or_insert_with(|| cx.new(|cx| GoalsPageView::new(window, cx)))
                    .clone();
                v.into_any_element()
            }
            NavRoute::Trace => {
                let v = self
                    .trace_page
                    .get_or_insert_with(|| cx.new(|cx| TracePageView::new(window, cx)))
                    .clone();
                v.into_any_element()
            }
            NavRoute::Usage => {
                let v = self
                    .usage_page
                    .get_or_insert_with(|| cx.new(|cx| UsagePageView::new(false, cx)))
                    .clone();
                v.into_any_element()
            }
            NavRoute::Sandbox => {
                let v = self
                    .sandbox_page
                    .get_or_insert_with(|| cx.new(|cx| SandboxPageView::new(window, cx)))
                    .clone();
                v.into_any_element()
            }
            NavRoute::Settings => {
                let v = self
                    .settings_view
                    .get_or_insert_with(|| cx.new(|cx| SettingsView::new(window, cx)))
                    .clone();
                v.into_any_element()
            }
            other => Self::render_secondary_route_stub(other, t, cx),
        }
    }

    fn sync_responsive_width(&mut self, window: &Window, cx: &mut Context<Self>) {
        let width = window.bounds().size.width.as_f32();
        if (width - self.last_width).abs() < 2.0 {
            return;
        }
        self.last_width = width;
        if let Some(h) = cx.try_global::<ShellUiHandle>().cloned() {
            h.0.update(cx, |s: &mut ShellUiStore, cx| {
                s.apply_responsive_width(width, cx);
            });
        }
    }

    fn render_secondary_route_stub(
        route: NavRoute,
        t: &ZhuyeTheme,
        cx: &App,
    ) -> gpui_kit::AnyElement {
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.0))
            .p(px(24.0))
            .child(
                div()
                    .p(px(20.0))
                    .rounded(px(RADIUS_MD))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.line)
                    .max_w(px(460.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(badge_pill(route.path(), t.accent_bg, t.accent, t))
                    .child(
                        div()
                            .text_size(px(t.fs_base))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(t.fg)
                            .child(format!("Route: {}", route.path())),
                    )
                    .child(
                        div()
                            .text_size(px(t.fs_sm))
                            .text_color(t.fg_3)
                            .child(tr("view.chat", cx)),
                    )
                    .child(
                        div().pt(px(4.0)).child(
                            pill_btn("route-back-chat", tr("view.chat", cx), true, t)
                                .on_click(|_, _, cx| NavController::navigate(NavRoute::Chat, cx)),
                        ),
                    ),
            )
            .into_any_element()
    }
}

impl Render for HarnessAppShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_responsive_width(window, cx);

        let t = theme(cx);
        let shell = cx
            .try_global::<ShellUiHandle>()
            .map(|h| h.0.read(cx).clone())
            .unwrap_or_else(|| ShellUiStore::from_persisted(&Default::default()));
        let nav = NavController::entity(cx).read(cx).clone();
        let toasts = cx
            .try_global::<AgentStoreHandle>()
            .map(|h| h.0.read(cx).state().toasts().to_vec())
            .unwrap_or_default();

        let main_area = if shell.settings_open || nav.route == NavRoute::Settings {
            self.render_secondary_route(NavRoute::Settings, &t, window, cx)
        } else if shell.full_view_tab_id.is_some() && shell.dock_open {
            div()
                .flex_1()
                .h_full()
                .flex()
                .child(self.dock.clone())
                .into_any_element()
        } else {
            let center_view = match nav.route {
                NavRoute::Home | NavRoute::Chat => div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(div().flex_1().overflow_hidden().child(self.chat.clone()))
                    .child(self.bottom_dock.clone())
                    .into_any_element(),
                other => self.render_secondary_route(other, &t, window, cx),
            };
            div()
                .flex_1()
                .w_full()
                .flex()
                .overflow_hidden()
                .when(shell.rail_open, |row| row.child(self.sidebar.clone()))
                .child(center_view)
                .when(shell.dock_open, |row| row.child(self.dock.clone()))
                .into_any_element()
        };

        div()
            .id("zhuye-harness-root")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg)
            .text_color(t.fg)
            .on_mouse_move(|ev: &MouseMoveEvent, window, cx| {
                if let Some(sh) = cx.try_global::<ShellUiHandle>().cloned()
                    && sh.0.read(cx).dock_resizing.is_some()
                {
                    if ev.pressed_button == Some(MouseButton::Left) {
                        let win_w = f32::from(window.bounds().size.width);
                        let max_w = (win_w - 420.0)
                            .max(crate::stores::shell_ui::DOCK_WIDTH_MIN as f32)
                            as u32;
                        sh.0.update(cx, |s, cx| {
                            s.update_dock_resize(ev.position.x.as_f32(), max_w, cx);
                        });
                    } else if let Some(prefs) = cx.try_global::<PreferencesStore>().cloned() {
                        sh.0.update(cx, |s, cx| s.end_dock_resize(&prefs, cx));
                    }
                }
            })
            .on_mouse_up(MouseButton::Left, |_, _, cx| {
                if let Some(sh) = cx.try_global::<ShellUiHandle>().cloned()
                    && sh.0.read(cx).dock_resizing.is_some()
                    && let Some(prefs) = cx.try_global::<PreferencesStore>().cloned()
                {
                    sh.0.update(cx, |s, cx| s.end_dock_resize(&prefs, cx));
                }
            })
            .on_key_down(|ev: &KeyDownEvent, _, cx| {
                let cmd = ev.keystroke.modifiers.platform || ev.keystroke.modifiers.control;
                let key = ev.keystroke.key.as_str();
                if cmd && key.eq_ignore_ascii_case("k") {
                    ShellActions::toggle_palette(None, cx);
                } else if cmd && key == "/" {
                    ShellActions::toggle_rail(cx);
                } else if cmd && key == "`" {
                    ShellActions::toggle_term(cx);
                } else if key == "escape" {
                    let palette_open = cx
                        .try_global::<ShellUiHandle>()
                        .is_some_and(|h| h.0.read(cx).palette_open);
                    let inbox_open = cx
                        .try_global::<ShellUiHandle>()
                        .is_some_and(|h| h.0.read(cx).inbox_open);
                    if palette_open {
                        ShellActions::toggle_palette(Some(false), cx);
                    } else if inbox_open {
                        ShellActions::toggle_inbox(cx);
                    } else if let Some(host) = cx.try_global::<HostRuntime>().cloned()
                        && let Some(h) = cx.try_global::<AgentStoreHandle>().cloned()
                        && crate::stores::queue::select_is_turn_running(h.0.read(cx).state())
                    {
                        h.0.update(cx, |s, _| s.interrupt(None, host.agent.clone()));
                    } else if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
                        let _ = services::config::agent_status(&host.agent);
                    }
                }
            })
            .child(self.titlebar.clone())
            .child(main_area)
            .child(self.status_bar.clone())
            .child(self.inbox.clone())
            .child(self.palette.clone())
            .child(toast_overlay(&toasts, dismiss_toast, &t))
    }
}
