//! 右侧多标签 Dock 工作区外壳（标签条 / 宽度拖拽缩放 / 视图保活宿主）。

pub mod bottom_dock;
pub(super) mod dock_header;
pub mod dock_launcher;
pub mod dock_launcher_items;
#[cfg(all(test, feature = "test-support"))]
mod dock_launcher_tests;
mod dock_ops;
pub mod dock_tabs;
#[cfg(all(test, feature = "test-support"))]
mod dock_ux_tests;
pub mod plan_dock;

use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::files::DirEntry;

use crate::stores::{
    AgentStoreHandle, BrowserStoreHandle, DockTabKind, ShellUiHandle, ShellUiStore,
};
use crate::theme::tokens::ZhuyeTheme;
use crate::ui::harness::dock_header::render_dock_header;
use crate::ui::harness::dock_launcher::DockLauncherView;
use crate::ui::harness::dock_tabs::{render_agents_tab, render_files_split};
use crate::ui::harness::inspector::InspectorView;
use crate::ui::harness::leaderboards::LeaderboardsView;
use crate::ui::harness::plan_dock::PlanDockView;
use crate::ui::nav::{NavController, ShellActions};
use crate::ui::primitives::{pill_btn, theme, tr, tr_vars, with_tooltip};
use crate::ui::workbench::BrowserPanelView;
use crate::widgets::code_diff::{CodeViewerView, DiffViewerView};
use crate::widgets::markdown::ImageLightbox;

/// 右侧多标签页停靠工作台。
pub struct DockPanelView {
    inspector: Entity<InspectorView>,
    plan_dock: Entity<PlanDockView>,
    browser: Entity<BrowserPanelView>,
    pub(crate) leaderboards: Entity<LeaderboardsView>,
    pub(crate) launcher: Entity<DockLauncherView>,
    pub(super) review_diff: Option<Entity<DiffViewerView>>,
    pub(crate) files_root: String,
    pub(crate) files_entries: Vec<DirEntry>,
    pub(super) files_loading: bool,
    pub(super) preview_path: Option<String>,
    pub(super) code_preview: Option<Entity<CodeViewerView>>,
    last_workspace_rev: u64,
    files_dirty: bool,
    review_dirty: bool,
    last_agent_key: (usize, bool, usize, usize),
    last_browser_key: (usize, usize),
}

fn read_dock_agent_key(store: &crate::stores::AgentStore) -> (usize, bool, usize, usize) {
    let st = store.state();
    let sub_count = st.subagents().last_status.as_ref().map_or(0, |s| s.len());
    (
        st.pending_approvals().len(),
        st.pending_plan().is_some(),
        sub_count,
        store.background_running_ids().len(),
    )
}

fn dock_is_visible_tab(cx: &gpui_kit::App, kind: DockTabKind) -> bool {
    cx.try_global::<ShellUiHandle>().is_none_or(|h| {
        let sh = h.0.read(cx);
        sh.dock_open
            && sh
                .open_tabs
                .iter()
                .find(|t| t.id == sh.active_tab_id)
                .is_some_and(|t| t.kind == kind)
    })
}

impl DockPanelView {
    pub fn new(
        browser: Entity<BrowserPanelView>,
        lightbox: Entity<ImageLightbox>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_agent_key =
            if let Some(agent_store) = cx.try_global::<AgentStoreHandle>().map(|h| h.0.clone()) {
                let init = read_dock_agent_key(agent_store.read(cx));
                cx.observe(&agent_store, |this, store, cx| {
                    let next = read_dock_agent_key(store.read(cx));
                    if next != this.last_agent_key {
                        this.last_agent_key = next;
                        cx.notify();
                    }
                })
                .detach();
                init
            } else {
                (0, false, 0, 0)
            };
        let initial_browser_key = if let Some(browser_store) =
            cx.try_global::<BrowserStoreHandle>().map(|h| h.0.clone())
        {
            let bs = browser_store.read(cx);
            let init = (
                bs.workbench().tabs.len(),
                usize::from(bs.active_agent_lease().is_some()),
            );
            cx.observe(&browser_store, |this, store, cx| {
                let bs = store.read(cx);
                let next = (
                    bs.workbench().tabs.len(),
                    usize::from(bs.active_agent_lease().is_some()),
                );
                if next != this.last_browser_key {
                    this.last_browser_key = next;
                    cx.notify();
                }
            })
            .detach();
            init
        } else {
            (0, 0)
        };
        let nav = NavController::entity(cx);
        let initial_ws_rev = nav.read(cx).workspace_rev;
        cx.observe(&nav, |this, nav, cx| {
            let rev = nav.read(cx).workspace_rev;
            if rev != this.last_workspace_rev {
                this.last_workspace_rev = rev;
                this.files_dirty = true;
                this.review_dirty = true;
                // 工作区切换或清空（空白无归属会话）时立即淘汰旧文件与预览缓存，
                // 防止 `DockLauncherView` 检索或文件树残留上一个目录条目。
                this.files_root.clear();
                this.files_entries.clear();
                this.preview_path = None;
                this.code_preview = None;
                if dock_is_visible_tab(cx, DockTabKind::Files) {
                    this.files_dirty = false;
                    this.refresh_files(cx);
                }
                if dock_is_visible_tab(cx, DockTabKind::Review) {
                    this.review_dirty = false;
                    this.refresh_review_diff(cx);
                }
            }
        })
        .detach();
        if let Some(shell) = cx.try_global::<ShellUiHandle>().map(|h| h.0.clone()) {
            cx.observe(&shell, |this, _, cx| {
                if this.files_dirty && dock_is_visible_tab(cx, DockTabKind::Files) {
                    this.files_dirty = false;
                    this.refresh_files(cx);
                }
                if this.review_dirty && dock_is_visible_tab(cx, DockTabKind::Review) {
                    this.review_dirty = false;
                    this.refresh_review_diff(cx);
                }
            })
            .detach();
        }
        let inspector = cx.new(InspectorView::new);
        let plan_dock = cx.new(|cx| PlanDockView::new(lightbox, cx));
        let leaderboards = cx.new(|cx| LeaderboardsView::new(window, cx));
        let weak_self = cx.entity().downgrade();
        let launcher_browser = browser.clone();
        let launcher = cx.new(|cx| DockLauncherView::new(weak_self, launcher_browser, window, cx));
        let files_visible = dock_is_visible_tab(cx, DockTabKind::Files);
        let review_visible = dock_is_visible_tab(cx, DockTabKind::Review);
        let mut this = Self {
            inspector,
            plan_dock,
            browser,
            leaderboards,
            launcher,
            review_diff: None,
            files_root: String::new(),
            files_entries: Vec::new(),
            files_loading: false,
            preview_path: None,
            code_preview: None,
            last_workspace_rev: initial_ws_rev,
            files_dirty: !files_visible,
            review_dirty: !review_visible,
            last_agent_key: initial_agent_key,
            last_browser_key: initial_browser_key,
        };
        if files_visible {
            this.refresh_files(cx);
        }
        if review_visible {
            this.refresh_review_diff(cx);
        }
        this
    }

    pub(crate) fn tab_title(kind: DockTabKind, custom: &str, cx: &App) -> String {
        if !custom.is_empty() && custom != kind.as_wire() && kind == DockTabKind::Files {
            return custom.to_string();
        }
        match kind {
            DockTabKind::Inspector => tr("inspector.title", cx),
            DockTabKind::Review => tr("inspector.tab.diff", cx),
            DockTabKind::Files => tr("nav.files", cx),
            DockTabKind::Browser => tr("bottom.browser", cx),
            DockTabKind::Agents => tr("harness.corner.subagents.title", cx),
            DockTabKind::Usage => tr("inspector.title", cx),
            DockTabKind::Plan => tr("plan.title", cx),
            DockTabKind::Leaderboards => tr("leaderboards.tabTitle", cx),
            DockTabKind::NewTab => tr("harness.dock.newTab", cx),
            DockTabKind::Plugin => {
                if !custom.is_empty() && custom != kind.as_wire() {
                    custom.to_string()
                } else {
                    "Plugin".to_string()
                }
            }
        }
    }

    fn render_files_body(&mut self, t: &ZhuyeTheme, cx: &mut Context<Self>) -> gpui_kit::Div {
        let weak_pick = cx.entity().downgrade();
        let weak_close = cx.entity().downgrade();
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h(px(0.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(12.0))
                    .py(px(6.0))
                    .border_b_1()
                    .border_color(t.line)
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_3)
                            .child(tr_vars(
                                "dock.files.items",
                                &[("count", self.files_entries.len().to_string())],
                                cx,
                            )),
                    )
                    .child(with_tooltip(
                        pill_btn(
                            "dock-files-refresh",
                            if self.files_loading { "..." } else { "↻" },
                            false,
                            t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.refresh_files(cx))),
                        tr("common.refresh", cx),
                    )),
            )
            .child(render_files_split(
                &self.files_entries,
                self.preview_path.as_deref(),
                self.code_preview.clone(),
                t,
                cx,
                move |path, window, cx| {
                    let _ = weak_pick.update(cx, |this, cx| {
                        this.open_file_preview(path, window, cx);
                    });
                },
                move |_, cx| {
                    let _ = weak_close.update(cx, |this, cx| {
                        this.code_preview = None;
                        this.preview_path = None;
                        cx.notify();
                    });
                },
            ))
    }
}

impl Render for DockPanelView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let shell = cx
            .try_global::<ShellUiHandle>()
            .map(|h| h.0.read(cx).clone())
            .unwrap_or_else(|| ShellUiStore::from_persisted(&Default::default()));

        let active_tab = shell
            .open_tabs
            .iter()
            .find(|tab| tab.id == shell.active_tab_id)
            .cloned();
        let active_kind = active_tab
            .as_ref()
            .map(|tab| tab.kind)
            .unwrap_or(DockTabKind::NewTab);
        let active_id = active_tab
            .as_ref()
            .map(|tab| tab.id.clone())
            .unwrap_or_default();

        let effective_w = if shell.dock_wide {
            (shell.dock_width + 180).min(crate::stores::shell_ui::DOCK_WIDTH_MAX)
        } else {
            shell.dock_width
        };

        let body = match active_kind {
            DockTabKind::Inspector | DockTabKind::Usage => {
                self.inspector.clone().into_any_element()
            }
            DockTabKind::Plan => self.plan_dock.clone().into_any_element(),
            DockTabKind::Browser => self.browser.clone().into_any_element(),
            DockTabKind::Leaderboards => self.leaderboards.clone().into_any_element(),
            DockTabKind::Agents => render_agents_tab(&t, cx),
            DockTabKind::Files => self.render_files_body(&t, cx).into_any_element(),
            DockTabKind::Review => match &self.review_diff {
                Some(diff) => diff.clone().into_any_element(),
                None => div()
                    .p(px(12.0))
                    .text_color(t.fg_4)
                    .child(tr("common.loading", cx))
                    .into_any_element(),
            },
            DockTabKind::NewTab => self.launcher.clone().into_any_element(),
            DockTabKind::Plugin => {
                let meta = active_tab.as_ref().and_then(|tab| tab.meta.clone());
                match meta.and_then(|m| {
                    m.split_once(':')
                        .map(|(pid, vid)| (pid.to_string(), vid.to_string()))
                }) {
                    Some((pid, vid)) => {
                        crate::ui::plugins::plugin_page_host::render_plugin_view_host(
                            &pid, &vid, &t, cx,
                        )
                    }
                    None => self.launcher.clone().into_any_element(),
                }
            }
        };

        let is_resizing = shell.dock_resizing.is_some();
        div()
            .id("zhuye-right-dock")
            .debug_selector(|| "zhuye-right-dock".into())
            .relative()
            .h_full()
            .w(px(effective_w as f32))
            .flex_shrink_0()
            .flex()
            .bg(t.bg_2)
            .border_l_1()
            .border_color(t.line)
            .child(
                div()
                    .id("dock-resizer")
                    .debug_selector(|| "dock-resizer".into())
                    .w(px(6.0))
                    .h_full()
                    .cursor_col_resize()
                    .when(is_resizing, |s| s.bg(t.accent_soft))
                    .hover(|s| s.bg(t.accent_soft))
                    .on_mouse_down(
                        MouseButton::Left,
                        move |ev: &gpui_kit::MouseDownEvent, _, cx| {
                            if ev.click_count == 2 {
                                ShellActions::update_with_prefs(cx, |s, prefs, cx| {
                                    if let Some(p) = prefs {
                                        s.reset_dock_width(p, cx);
                                    }
                                });
                            } else if let Some(h) = cx.try_global::<ShellUiHandle>().cloned() {
                                h.0.update(cx, |s, cx| {
                                    s.begin_dock_resize(ev.position.x.as_f32(), effective_w, cx);
                                });
                            }
                        },
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(render_dock_header(&shell, active_kind, active_id, &t, cx))
                    .child(div().flex_1().min_h(px(0.0)).overflow_hidden().child(body)),
            )
    }
}
