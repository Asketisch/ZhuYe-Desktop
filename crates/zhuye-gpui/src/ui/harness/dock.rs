//! 右侧多标签 Dock 工作区外壳（标签条 / 宽度拖拽缩放 / 视图保活宿主）。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::files::DirEntry;

use crate::app::HostRuntime;
use crate::stores::{AgentStoreHandle, DockTabKind, ShellUiHandle, ShellUiStore};
use crate::theme::tokens::{RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::harness::dock_tabs::{render_agents_tab, render_dock_launcher, render_files_split};
use crate::ui::harness::inspector::InspectorView;
use crate::ui::harness::plan_dock::PlanDockView;
use crate::ui::nav::ShellActions;
use crate::ui::primitives::{icon_btn_tip, pill_btn, theme, tr, tr_vars, with_tooltip};
use crate::ui::workbench::BrowserPanelView;
use crate::widgets::code_diff::{CodeViewerView, DiffViewerView};
use crate::widgets::markdown::ImageLightbox;

/// 右侧多标签页停靠工作台。
pub struct DockPanelView {
    inspector: Entity<InspectorView>,
    plan_dock: Entity<PlanDockView>,
    browser: Entity<BrowserPanelView>,
    review_diff: Option<Entity<DiffViewerView>>,
    pub(crate) files_entries: Vec<DirEntry>,
    files_loading: bool,
    preview_path: Option<String>,
    code_preview: Option<Entity<CodeViewerView>>,
}

impl DockPanelView {
    pub fn new(
        browser: Entity<BrowserPanelView>,
        lightbox: Entity<ImageLightbox>,
        cx: &mut Context<Self>,
    ) -> Self {
        if let Some(agent_store) = cx.try_global::<AgentStoreHandle>().map(|h| h.0.clone()) {
            cx.observe(&agent_store, |_, _, cx| cx.notify()).detach();
        }
        let inspector = cx.new(InspectorView::new);
        let plan_dock = cx.new(|cx| PlanDockView::new(lightbox, cx));
        let mut this = Self {
            inspector,
            plan_dock,
            browser,
            review_diff: None,
            files_entries: Vec::new(),
            files_loading: false,
            preview_path: None,
            code_preview: None,
        };
        this.refresh_files(cx);
        this.refresh_review_diff(cx);
        this
    }

    pub fn refresh_review_diff(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let diff = host
                .tokio
                .spawn(async move { services::git::git_diff(Some(false)).unwrap_or_default() })
                .await
                .unwrap_or_default();
            let _ = weak.update(cx, |this, cx| {
                let empty_msg = tr("git.clean", cx);
                match &this.review_diff {
                    Some(ent) => ent.update(cx, |v, cx| v.set_patch(&diff, None, cx)),
                    None => {
                        let ent =
                            cx.new(|cx| DiffViewerView::new(&diff, None, false, empty_msg, cx));
                        this.review_diff = Some(ent);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn refresh_files(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.files_loading = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let listing = host
                .tokio
                .spawn(async move {
                    services::files::list_dir(&host.agent, None, Some(2)).map(|l| l.entries)
                })
                .await
                .ok()
                .and_then(|r| r.ok())
                .unwrap_or_default();
            let _ = weak.update(cx, |this, cx| {
                this.files_entries = listing;
                this.files_loading = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn open_file_preview(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let Ok(file_res) = services::files::read_file(&host.agent, &path) else {
            return;
        };
        let content = if file_res.binary {
            tr("files.binary", cx)
        } else {
            file_res.content
        };
        match &self.code_preview {
            Some(ent) => ent.update(cx, |v, cx| {
                v.set_document(path.clone(), &content, window, cx);
            }),
            None => {
                let ent =
                    cx.new(|cx| CodeViewerView::new(path.clone(), &content, true, window, cx));
                self.code_preview = Some(ent);
            }
        }
        self.preview_path = Some(path);
        // 若右侧 Dock 当前较窄，自动拓宽以给文件树右侧的预览分栏留出舒适空间。
        ShellActions::update_with_prefs(cx, |s, prefs, cx| {
            if s.dock_width < 600 {
                s.dock_width = 620;
                if let Some(p) = prefs {
                    p.update(|d| d.shell_ui.dock_width = s.dock_width);
                }
                cx.notify();
            }
        });
        cx.notify();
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
            DockTabKind::NewTab => "+".to_string(),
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
            .unwrap_or(DockTabKind::Inspector);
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
            DockTabKind::NewTab => render_dock_launcher(&t, cx),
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
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(px(6.0))
                            .py(px(4.0))
                            .border_b_1()
                            .border_color(t.line)
                            .bg(t.surface)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(3.0))
                                    .overflow_hidden()
                                    .children(shell.open_tabs.iter().map(|tab| {
                                        let is_active = tab.id == shell.active_tab_id;
                                        let tid = tab.id.clone();
                                        let close_id = tab.id.clone();
                                        let title = Self::tab_title(tab.kind, &tab.title, cx);
                                        let hover = t.fill;
                                        div()
                                            .id(gpui_kit::SharedString::from(format!(
                                                "dock-tab-{}",
                                                tab.id
                                            )))
                                            .debug_selector({
                                                let wire = tab.kind.as_wire();
                                                move || format!("dock-tab-kind-{wire}")
                                            })
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .px(px(7.0))
                                            .py(px(3.0))
                                            .rounded(px(RADIUS_SM))
                                            .bg(if is_active {
                                                t.surface_2
                                            } else {
                                                t.bg.opacity(0.0)
                                            })
                                            .border_1()
                                            .border_color(if is_active {
                                                t.line
                                            } else {
                                                t.bg.opacity(0.0)
                                            })
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(hover))
                                            .on_click(move |_, _, cx| {
                                                ShellActions::activate_dock_tab(&tid, cx)
                                            })
                                            .child(
                                                div()
                                                    .text_size(px(t.fs_xs))
                                                    .text_color(if is_active {
                                                        t.fg
                                                    } else {
                                                        t.fg_3
                                                    })
                                                    .child(title),
                                            )
                                            .child(
                                                div()
                                                    .id(gpui_kit::SharedString::from(format!(
                                                        "dock-tab-close-{}",
                                                        tab.id
                                                    )))
                                                    .debug_selector({
                                                        let cid = tab.id.clone();
                                                        move || format!("dock-tab-close-{cid}")
                                                    })
                                                    .p(px(1.0))
                                                    .rounded(px(RADIUS_XS))
                                                    .hover(move |s| s.bg(hover))
                                                    .on_click(move |_, _, cx| {
                                                        cx.stop_propagation();
                                                        ShellActions::close_dock_tab(&close_id, cx);
                                                    })
                                                    .child(
                                                        Icon::new(IconName::Close)
                                                            .size(px(10.0))
                                                            .text_color(t.fg_4),
                                                    ),
                                            )
                                    }))
                                    .child(
                                        icon_btn_tip(
                                            "dock-new-tab",
                                            IconName::Plus,
                                            false,
                                            tr("harness.dock.addTab", cx),
                                            &t,
                                        )
                                        .on_click(
                                            |_, _, cx| {
                                                ShellActions::open_dock_tab(
                                                    DockTabKind::NewTab,
                                                    cx,
                                                );
                                            },
                                        ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(2.0))
                                    .when(!shell.closed_tabs.is_empty(), |el| {
                                        el.child(
                                            icon_btn_tip(
                                                "dock-reopen",
                                                IconName::Undo2,
                                                false,
                                                tr("harness.dock.recentlyClosed", cx),
                                                &t,
                                            )
                                            .on_click(
                                                |_, _, cx| {
                                                    ShellActions::reopen_closed_tab(cx);
                                                },
                                            ),
                                        )
                                    })
                                    .child(
                                        icon_btn_tip(
                                            "dock-quick-browser",
                                            IconName::Globe,
                                            active_kind == DockTabKind::Browser,
                                            tr("harness.dock.browser", cx),
                                            &t,
                                        )
                                        .on_click(
                                            |_, _, cx| {
                                                ShellActions::open_dock_tab(
                                                    DockTabKind::Browser,
                                                    cx,
                                                );
                                            },
                                        ),
                                    )
                                    .child(
                                        icon_btn_tip(
                                            "dock-wide",
                                            IconName::ChevronsUpDown,
                                            shell.dock_wide,
                                            tr("harness.dock.wide", cx),
                                            &t,
                                        )
                                        .on_click(|_, _, cx| ShellActions::toggle_wide(cx)),
                                    )
                                    .child(
                                        icon_btn_tip(
                                            "dock-full",
                                            IconName::Maximize,
                                            shell.full_view_tab_id.is_some(),
                                            tr("harness.dock.fullView", cx),
                                            &t,
                                        )
                                        .on_click(
                                            move |_, _, cx| {
                                                if !active_id.is_empty() {
                                                    ShellActions::toggle_full_view(&active_id, cx);
                                                }
                                            },
                                        ),
                                    ),
                            ),
                    )
                    .child(div().flex_1().min_h(px(0.0)).overflow_hidden().child(body)),
            )
    }
}
