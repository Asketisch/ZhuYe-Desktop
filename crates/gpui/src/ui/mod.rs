//! 纯 Rust GPUI Harness 主应用外壳、全局快捷键与 Wave 1/Wave 2 视图调度根。

pub mod boot_error;
pub mod connect;
pub mod conversation;
#[cfg(test)]
pub mod fullstack;
pub mod fuzzy;
pub mod harness;
pub mod input;
pub mod knowledge;
pub mod motion;
pub mod nav;
pub mod orchestration;
pub mod plugins;
pub mod primitives;
pub mod settings;
pub mod status_dot;
pub mod telemetry;
#[cfg(test)]
pub mod tests;
pub mod toast_stack;
#[cfg(test)]
pub mod wave2_tests;
#[cfg(test)]
pub mod wave3_tests;
pub mod workbench;
pub(crate) mod workspace_tokens;

use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Render, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use crate::app::HostRuntime;
use crate::os::actions::{MenuActionDispatcher, MenuCommand};
use crate::stores::{AgentStoreHandle, ShellUiHandle, ShellUiStore};
use crate::theme::tokens::ZhuyeTheme;
use crate::ui::connect::{HooksPageView, RemotePageView, SandboxPageView};
use crate::ui::conversation::ChatView;
use crate::ui::harness::{
    AboutDialog, BottomTerminalDock, CommandPaletteView, DockPanelView, InboxOverlay, SidebarView,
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
use crate::ui::primitives::{dismiss_toast, sync_toast_auto_dismiss, theme, toast_overlay};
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
    about_dialog: Entity<AboutDialog>,
    files_page: Option<Entity<FilesPageView>>,
    git_page: Option<Entity<GitPageView>>,
    pub(crate) memory_page: Option<Entity<MemoryPageView>>,
    models_page: Option<Entity<ModelsPageView>>,
    prompts_page: Option<Entity<PromptsPageView>>,
    mcp_page: Option<Entity<McpPageView>>,
    pub(crate) marketplace_page: Option<Entity<MarketplacePageView>>,
    permissions_page: Option<Entity<PermissionsPageView>>,
    pub(crate) automation_page: Option<Entity<AutomationPageView>>,
    hooks_page: Option<Entity<HooksPageView>>,
    pub(crate) remote_page: Option<Entity<RemotePageView>>,
    pub(crate) goals_page: Option<Entity<GoalsPageView>>,
    pub(crate) trace_page: Option<Entity<TracePageView>>,
    usage_page: Option<Entity<UsagePageView>>,
    pub(crate) sandbox_page: Option<Entity<SandboxPageView>>,
    pub(crate) settings_view: Option<Entity<SettingsView>>,
    plan_surfacing: PlanSurfacingTracker,
    toast_timers: std::collections::BTreeMap<String, gpui_kit::Task<()>>,
    last_width: f32,
    last_plan_snap: PlanSurfaceSnapshot,
    last_toast_sig: (usize, Option<String>, Option<String>),
}

impl HarnessAppShell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let nav = NavController::entity(cx);
        let browser = cx.new(BrowserCanvasView::new);
        let browser_panel = cx.new(|cx| BrowserPanelView::new(browser, window, cx));
        let lightbox = cx.new(ImageLightbox::new);

        let titlebar = cx.new(|cx| TitleBarView::new(window, cx));
        let sidebar = cx.new(|cx| SidebarView::new(window, cx));
        let chat = cx.new(|cx| ChatView::new(lightbox.clone(), window, cx));
        let dock = cx.new(|cx| DockPanelView::new(browser_panel, lightbox, window, cx));
        let bottom_dock = cx.new(BottomTerminalDock::new);
        let status_bar = cx.new(StatusBarView::new);
        let palette = cx.new(|cx| CommandPaletteView::new(window, cx));
        let inbox = cx.new(InboxOverlay::new);
        let about_dialog = cx.new(|_| AboutDialog::new());

        cx.observe_global::<crate::i18n::I18nState>(|_, cx| cx.notify())
            .detach();
        cx.observe(&nav, |_, _, cx| cx.notify()).detach();
        if let Some(shell) = cx.try_global::<ShellUiHandle>().map(|h| h.0.clone()) {
            cx.observe(&shell, |_, _, cx| cx.notify()).detach();
        }
        let mut toast_timers = std::collections::BTreeMap::new();
        let mut initial_plan_snap = PlanSurfaceSnapshot::default();
        let mut initial_toast_sig = (0usize, None, None);
        if let Some(agent_store) = cx.try_global::<AgentStoreHandle>().map(|h| h.0.clone()) {
            let st = agent_store.read(cx).state();
            initial_plan_snap = PlanSurfaceSnapshot::from_state(st);
            let initial_toasts = st.toasts().to_vec();
            initial_toast_sig = (
                initial_toasts.len(),
                initial_toasts.first().map(|t| t.id.clone()),
                initial_toasts.last().map(|t| t.id.clone()),
            );
            sync_toast_auto_dismiss(
                &mut toast_timers,
                &initial_toasts,
                cx,
                |v: &mut Self, id| {
                    v.toast_timers.remove(id);
                },
            );
            cx.observe(&agent_store, |this, store, cx| {
                let (snap, toast_sig, toasts_opt) = {
                    let st = store.read(cx).state();
                    let snap = PlanSurfaceSnapshot::from_state(st);
                    let sig = crate::ui::nav::toast_sig(st.toasts());
                    let toasts_opt = (sig != this.last_toast_sig).then(|| st.toasts().to_vec());
                    (snap, sig, toasts_opt)
                };
                let plan_changed = snap != this.last_plan_snap;
                let toast_changed = toasts_opt.is_some();
                if !plan_changed && !toast_changed {
                    return;
                }
                if plan_changed {
                    this.last_plan_snap = snap.clone();
                    sync_plan_surfacing(&mut this.plan_surfacing, snap, cx);
                }
                if let Some(toasts) = toasts_opt {
                    this.last_toast_sig = toast_sig;
                    sync_toast_auto_dismiss(&mut this.toast_timers, &toasts, cx, |v, id| {
                        v.toast_timers.remove(id);
                    });
                    cx.notify();
                }
            })
            .detach();
        }

        // 将原生菜单栏导航与视图切换命令同步到 UI 导航根。
        MenuActionDispatcher::on_command(cx, |cmd, cx| match cmd {
            MenuCommand::NewAgent => {
                NavController::start_new_chat(cx);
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
            about_dialog,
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
            last_plan_snap: initial_plan_snap,
            last_toast_sig: initial_toast_sig,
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
            NavRoute::Hooks => self
                .hooks_page
                .get_or_insert_with(|| cx.new(|cx| HooksPageView::new(false, cx)))
                .clone()
                .into_any_element(),
            NavRoute::Remote => self
                .remote_page
                .get_or_insert_with(|| cx.new(|cx| RemotePageView::new(false, window, cx)))
                .clone()
                .into_any_element(),
            NavRoute::Goals => self
                .goals_page
                .get_or_insert_with(|| cx.new(|cx| GoalsPageView::new(window, cx)))
                .clone()
                .into_any_element(),
            NavRoute::Trace => self
                .trace_page
                .get_or_insert_with(|| cx.new(|cx| TracePageView::new(false, window, cx)))
                .clone()
                .into_any_element(),
            NavRoute::Usage => self
                .usage_page
                .get_or_insert_with(|| cx.new(|cx| UsagePageView::new(false, cx)))
                .clone()
                .into_any_element(),
            NavRoute::Sandbox => self
                .sandbox_page
                .get_or_insert_with(|| cx.new(|cx| SandboxPageView::new(false, window, cx)))
                .clone()
                .into_any_element(),
            NavRoute::Settings => self
                .settings_view
                .get_or_insert_with(|| cx.new(|cx| SettingsView::new(window, cx)))
                .clone()
                .into_any_element(),
            NavRoute::Plugin => {
                let target = NavController::entity(cx)
                    .read(cx)
                    .active_plugin_view
                    .clone();
                match target {
                    Some((pid, vid)) => {
                        plugins::plugin_page_host::render_plugin_view_host(&pid, &vid, t, cx)
                    }
                    None => crate::ui::nav::render_secondary_route_stub_panel(route, t, cx),
                }
            }
            other => crate::ui::nav::render_secondary_route_stub_panel(other, t, cx),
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
            .map(|h| {
                let s = h.0.read(cx).state().toasts();
                if s.is_empty() { Vec::new() } else { s.to_vec() }
            })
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
                // 修复原因/依据：主工作台为横向 Flex，次级路由需显式占满剩余宽度并允许收缩（min_w(0)），
                // 避免侧栏展开时子页内容（如 RemotePageView）撑破窗口右边界导致按钮坐标越界。
                other => div()
                    .flex_1()
                    .min_w(px(0.0))
                    .h_full()
                    .overflow_hidden()
                    .child(self.render_secondary_route(other, &t, window, cx))
                    .into_any_element(),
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
                    let (about_open, palette_open, inbox_open) = cx
                        .try_global::<ShellUiHandle>()
                        .map(|h| {
                            let s = h.0.read(cx);
                            (s.about_open, s.palette_open, s.inbox_open)
                        })
                        .unwrap_or((false, false, false));
                    let consent_open = crate::stores::PluginUiStore::handle(cx)
                        .is_some_and(|h| h.read(cx).peek_consent().is_some());
                    if about_open {
                        if let Some(h) = cx.try_global::<ShellUiHandle>().cloned() {
                            h.0.update(cx, |s, cx| {
                                s.about_open = false;
                                cx.notify();
                            });
                        }
                    } else if palette_open {
                        ShellActions::toggle_palette(Some(false), cx);
                    } else if inbox_open {
                        ShellActions::toggle_inbox(cx);
                    } else if consent_open {
                        // 权限同意弹窗开启期间不得借 Esc 静默中断底层回合。
                    } else if let Some(host) = cx.try_global::<HostRuntime>().cloned()
                        && let Some(h) = cx.try_global::<AgentStoreHandle>().cloned()
                        && crate::stores::queue::select_is_turn_running(h.0.read(cx).state())
                    {
                        h.0.update(cx, |s, _| s.interrupt(None, host.agent.clone()));
                    }
                }
            })
            .child(self.titlebar.clone())
            .child(main_area)
            .child(self.status_bar.clone())
            .child(self.inbox.clone())
            .child(self.palette.clone())
            .child(self.about_dialog.clone())
            .child(plugins::consent_dialog::consent_overlay(&t, cx))
            .child(toast_overlay(&toasts, dismiss_toast, &t))
    }
}
