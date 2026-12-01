//! 右侧多标签 Dock 工作区外壳（标签条 / 宽度拖拽缩放 / 视图保活宿主）。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, MouseButton,
    MouseMoveEvent, MouseUpEvent, ParentElement as _, Render, StatefulInteractiveElement as _,
    Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::files::DirEntry;

use crate::app::HostRuntime;
use crate::stores::{DockTabKind, ShellUiHandle, ShellUiStore};
use crate::theme::tokens::{RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::harness::dock_tabs::{
    render_agents_tab, render_dock_launcher, render_files_list, render_usage_tab,
};
use crate::ui::harness::inspector::InspectorView;
use crate::ui::harness::plan_dock::PlanDockView;
use crate::ui::nav::ShellActions;
use crate::ui::primitives::{icon_btn, pill_btn, theme, tr, tr_vars};
use crate::ui::workbench::BrowserPanelView;
use crate::widgets::code_diff::{CodeViewerView, DiffViewerView};
use crate::widgets::markdown::ImageLightbox;

/// 右侧多标签页停靠工作台。
pub struct DockPanelView {
    inspector: Entity<InspectorView>,
    plan_dock: Entity<PlanDockView>,
    browser: Entity<BrowserPanelView>,
    review_diff: Option<Entity<DiffViewerView>>,
    files_entries: Vec<DirEntry>,
    files_loading: bool,
    code_preview: Option<Entity<CodeViewerView>>,
    resizing: Option<(f32, u32)>,
}

impl DockPanelView {
    pub fn new(
        browser: Entity<BrowserPanelView>,
        lightbox: Entity<ImageLightbox>,
        cx: &mut Context<Self>,
    ) -> Self {
        let inspector = cx.new(InspectorView::new);
        let plan_dock = cx.new(|_| PlanDockView::new(lightbox));
        let mut this = Self {
            inspector,
            plan_dock,
            browser,
            review_diff: None,
            files_entries: Vec::new(),
            files_loading: false,
            code_preview: None,
            resizing: None,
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
                let ent = cx.new(|cx| CodeViewerView::new(path, &content, true, window, cx));
                self.code_preview = Some(ent);
            }
        }
        cx.notify();
    }

    fn tab_title(kind: DockTabKind, custom: &str, cx: &App) -> String {
        if !custom.is_empty() && kind == DockTabKind::Files {
            return custom.to_string();
        }
        match kind {
            DockTabKind::Inspector => tr("inspector.title", cx),
            DockTabKind::Review => tr("inspector.tab.diff", cx),
            DockTabKind::Files => tr("nav.files", cx),
            DockTabKind::Browser => tr("bottom.browser", cx),
            DockTabKind::Agents => tr("harness.corner.subagents.title", cx),
            DockTabKind::Usage => tr("nav.usage", cx),
            DockTabKind::Plan => tr("plan.title", cx),
            DockTabKind::NewTab => "+".to_string(),
        }
    }

    fn render_files_body(&mut self, t: &ZhuyeTheme, cx: &mut Context<Self>) -> gpui_kit::Div {
        let weak = cx.entity().downgrade();
        div()
            .flex()
            .flex_col()
            .size_full()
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
                    .child(
                        pill_btn(
                            "dock-files-refresh",
                            if self.files_loading { "..." } else { "↻" },
                            false,
                            t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.refresh_files(cx))),
                    ),
            )
            .child(render_files_list(
                &self.files_entries,
                self.code_preview.clone(),
                t,
                move |path, window, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.open_file_preview(path, window, cx);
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
            (shell.dock_width + 180).min(860)
        } else {
            shell.dock_width
        };

        let body = match active_kind {
            DockTabKind::Inspector => self.inspector.clone().into_any_element(),
            DockTabKind::Plan => self.plan_dock.clone().into_any_element(),
            DockTabKind::Browser => self.browser.clone().into_any_element(),
            DockTabKind::Agents => render_agents_tab(&t, cx),
            DockTabKind::Usage => render_usage_tab(&t, cx),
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

        div()
            .id("zhuye-right-dock")
            .relative()
            .h_full()
            .w(px(effective_w as f32))
            .flex_shrink_0()
            .flex()
            .bg(t.bg_2)
            .border_l_1()
            .border_color(t.line)
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                let Some((start_x, start_w)) = this.resizing else {
                    return;
                };
                let dx = start_x - ev.position.x.as_f32();
                let next_w = (start_w as f32 + dx).round().max(280.0) as u32;
                if let Some(h) = cx.try_global::<ShellUiHandle>().cloned() {
                    h.0.update(cx, |s, cx| s.set_dock_width_transient(next_w, cx));
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    if this.resizing.take().is_some() {
                        ShellActions::update_with_prefs(cx, |s, prefs, cx| {
                            if let Some(p) = prefs {
                                s.commit_dock_width(p, cx);
                            }
                        });
                    }
                }),
            )
            .child(
                div()
                    .id("dock-resizer")
                    .w(px(4.0))
                    .h_full()
                    .cursor_col_resize()
                    .hover(|s| s.bg(t.accent_soft))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &gpui_kit::MouseDownEvent, _, cx| {
                            this.resizing = Some((ev.position.x.as_f32(), shell.dock_width));
                            cx.notify();
                        }),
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
                                            .when(tab.kind != DockTabKind::Inspector, |el| {
                                                el.child(
                                                    div()
                                                        .id(gpui_kit::SharedString::from(format!(
                                                            "dock-tab-close-{}",
                                                            tab.id
                                                        )))
                                                        .p(px(1.0))
                                                        .rounded(px(RADIUS_XS))
                                                        .hover(move |s| s.bg(hover))
                                                        .on_click(move |_, _, cx| {
                                                            ShellActions::close_dock_tab(
                                                                &close_id, cx,
                                                            );
                                                        })
                                                        .child(
                                                            Icon::new(IconName::Close)
                                                                .size(px(10.0))
                                                                .text_color(t.fg_4),
                                                        ),
                                                )
                                            })
                                    }))
                                    .child(
                                        icon_btn("dock-new-tab", IconName::Plus, false, &t)
                                            .on_click(|_, _, cx| {
                                                ShellActions::open_dock_tab(
                                                    DockTabKind::NewTab,
                                                    cx,
                                                );
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(2.0))
                                    .when(!shell.closed_tabs.is_empty(), |el| {
                                        el.child(
                                            icon_btn("dock-reopen", IconName::Undo2, false, &t)
                                                .on_click(|_, _, cx| {
                                                    ShellActions::reopen_closed_tab(cx);
                                                }),
                                        )
                                    })
                                    .child(
                                        icon_btn(
                                            "dock-wide",
                                            IconName::ChevronsUpDown,
                                            shell.dock_wide,
                                            &t,
                                        )
                                        .on_click(|_, _, cx| ShellActions::toggle_wide(cx)),
                                    )
                                    .child(
                                        icon_btn(
                                            "dock-full",
                                            IconName::Maximize,
                                            shell.full_view_tab_id.is_some(),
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
                    .child(div().flex_1().overflow_hidden().child(body)),
            )
    }
}
