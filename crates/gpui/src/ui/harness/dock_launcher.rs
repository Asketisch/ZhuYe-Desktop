//! 右侧栏空白「新标签页」启动器视图（顶部搜索/URL 栏 + ZCode 风格双列 Grid）。

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    App, AppContext as _, Context, ElementId, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled, WeakEntity, Window, div, px,
};

use super::dock::DockPanelView;
use super::dock_launcher_items::{
    LauncherAction, LauncherEntry, LauncherHit, build_launcher_hits, launcher_entries,
};
use crate::i18n::I18nState;
use crate::stores::{DockTabKind, ShellUiHandle, ShellUiStore};
use crate::theme::tokens::{RADIUS_LG, RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::nav::ShellActions;
use crate::ui::primitives::{named_debug_selector, theme, tr, tr_vars};
use crate::ui::workbench::BrowserPanelView;

/// 右侧栏「新标签页」Grid 启动器视图。
pub struct DockLauncherView {
    search_input: Entity<InputState>,
    search_query: String,
    selected_idx: usize,
    was_active: bool,
    dock: WeakEntity<DockPanelView>,
    browser: Entity<BrowserPanelView>,
}

impl DockLauncherView {
    /// 构造启动器并绑定搜索框输入同步、回车提交与语言热刷新。
    pub fn new(
        dock: WeakEntity<DockPanelView>,
        browser: Entity<BrowserPanelView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let ph = tr("harness.launcher.searchPlaceholder", cx);
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder(ph));

        cx.observe(&search_input, |this, input, cx| {
            let next = input.read(cx).value().to_string();
            if next != this.search_query {
                this.search_query = next;
                this.selected_idx = 0;
                cx.notify();
            }
        })
        .detach();

        cx.subscribe_in(
            &search_input,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.activate_selected_hit(window, cx);
                }
            },
        )
        .detach();

        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let ph = tr("harness.launcher.searchPlaceholder", cx);
            this.search_input
                .update(cx, |st, cx| st.set_placeholder(ph, window, cx));
            cx.notify();
        })
        .detach();

        Self {
            search_input,
            search_query: String::new(),
            selected_idx: 0,
            was_active: false,
            dock,
            browser,
        }
    }

    /// 供无头集成测试同步设置检索词。
    #[cfg(all(test, feature = "test-support"))]
    pub(crate) fn set_search_query_for_test(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let q = query.to_string();
        self.search_input
            .update(cx, |st, cx| st.set_value(q, window, cx));
    }

    fn current_hits(&self, cx: &App) -> Vec<LauncherHit> {
        let (entries, root) = self
            .dock
            .upgrade()
            .map(|d| {
                let r = d.read(cx);
                (r.files_entries.clone(), r.files_root.clone())
            })
            .unwrap_or_default();
        build_launcher_hits(&self.search_query, &entries, &root, cx)
    }

    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_query.clear();
        self.selected_idx = 0;
        self.search_input
            .update(cx, |st, cx| st.set_value("", window, cx));
        cx.notify();
    }

    fn run_action(&mut self, action: LauncherAction, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_search(window, cx);
        match action {
            LauncherAction::OpenTab(kind) => ShellActions::open_dock_tab(kind, cx),
            LauncherAction::OpenTerminal => ShellActions::open_term(cx),
        }
    }

    fn execute_hit(&mut self, hit: LauncherHit, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_search(window, cx);
        match hit {
            LauncherHit::Url { url } => {
                ShellActions::open_dock_tab(DockTabKind::Browser, cx);
                self.browser.update(cx, |b, cx| b.open_url(url, window, cx));
            }
            LauncherHit::Tool { entry_idx, .. } => {
                if let Some(entry) = launcher_entries().get(entry_idx) {
                    match entry.action {
                        LauncherAction::OpenTab(kind) => ShellActions::open_dock_tab(kind, cx),
                        LauncherAction::OpenTerminal => ShellActions::open_term(cx),
                    }
                }
            }
            LauncherHit::File { full_path, .. } => {
                ShellActions::open_dock_tab(DockTabKind::Files, cx);
                if let Some(dock) = self.dock.upgrade() {
                    dock.update(cx, |d, cx| d.open_file_preview(full_path, window, cx));
                }
            }
        }
    }

    fn activate_selected_hit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search_query.trim().is_empty() {
            return;
        }
        let hits = self.current_hits(cx);
        if let Some(hit) = hits.get(self.selected_idx).cloned() {
            self.execute_hit(hit, window, cx);
        }
    }

    fn render_grid(
        &self,
        effective_w: u32,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let cols: u16 = if effective_w < 380 { 1 } else { 2 };
        let open_label = tr("harness.launcher.open", cx);
        let cards: Vec<_> = launcher_entries()
            .iter()
            .map(|entry| {
                let action = entry.action;
                let title = tr(entry.label_key, cx);
                let desc = tr(entry.desc_key, cx);
                render_grid_card(entry, title, desc, open_label.clone(), t).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.run_action(action, window, cx);
                    },
                ))
            })
            .collect();

        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(px(t.fs_sm))
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(t.fg_2)
                    .child(open_label),
            )
            .child(
                div()
                    .w_full()
                    .grid()
                    .grid_cols(cols)
                    .gap(px(10.0))
                    .children(cards),
            )
    }

    fn render_hits(
        &self,
        hits: Vec<LauncherHit>,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        if hits.is_empty() {
            return div().py(px(28.0)).flex().justify_center().child(
                div()
                    .text_size(px(t.fs_sm))
                    .text_color(t.fg_4)
                    .child(tr("harness.launcher.noMatches", cx)),
            );
        }

        let open_label = tr("harness.launcher.open", cx);
        let hover_bg = t.fill;
        let rows = hits.into_iter().enumerate().map(|(idx, hit)| {
            let is_sel = idx == self.selected_idx;
            let hit_click = hit.clone();
            let (icon, title, subtitle, row_id) = match &hit {
                LauncherHit::Url { url } => (
                    IconName::Globe,
                    tr_vars("harness.launcher.openUrl", &[("url", url.as_str())], cx),
                    tr("bottom.browser", cx),
                    "launcher-hit-url".to_string(),
                ),
                LauncherHit::Tool {
                    entry_idx,
                    title,
                    desc,
                } => {
                    let entry = &launcher_entries()[*entry_idx];
                    (
                        entry.icon.clone(),
                        title.clone(),
                        desc.clone(),
                        format!("launcher-hit-tool-{}", entry.id),
                    )
                }
                LauncherHit::File { name, rel_path, .. } => (
                    IconName::FileText,
                    name.clone(),
                    rel_path.clone(),
                    format!("launcher-hit-file-{idx}"),
                ),
            };
            let dbg_id = row_id.clone();
            div()
                .id(SharedString::from(row_id))
                .debug_selector(move || dbg_id.clone())
                .w_full()
                .px(px(10.0))
                .py(px(8.0))
                .rounded(px(RADIUS_MD))
                .bg(if is_sel { t.surface_2 } else { t.surface })
                .border_1()
                .border_color(if is_sel { t.accent_line } else { t.line })
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.execute_hit(hit_click.clone(), window, cx);
                }))
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(icon_box(icon, t))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .child(
                            div()
                                .text_size(px(t.fs_sm))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(t.fg)
                                .truncate()
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_3)
                                .truncate()
                                .child(subtitle),
                        ),
                )
                .child(open_pill(open_label.clone(), t))
        });

        div().flex().flex_col().gap(px(6.0)).children(rows)
    }
}

impl Render for DockLauncherView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let shell = cx
            .try_global::<ShellUiHandle>()
            .map(|h| h.0.read(cx).clone())
            .unwrap_or_else(|| ShellUiStore::from_persisted(&Default::default()));
        let is_active_new_tab = shell.dock_open
            && shell
                .open_tabs
                .iter()
                .any(|tab| tab.id == shell.active_tab_id && tab.kind == DockTabKind::NewTab);
        if is_active_new_tab && !self.was_active {
            self.was_active = true;
            self.selected_idx = 0;
            self.search_input.update(cx, |st, cx| st.focus(window, cx));
        } else if !is_active_new_tab {
            self.was_active = false;
        }

        let effective_w = if shell.dock_wide {
            (shell.dock_width + 180).min(crate::stores::shell_ui::DOCK_WIDTH_MAX)
        } else {
            shell.dock_width
        };
        let is_focused = self
            .search_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let query = self.search_query.trim().to_string();
        let hits = if query.is_empty() {
            Vec::new()
        } else {
            self.current_hits(cx)
        };
        if !hits.is_empty() && self.selected_idx >= hits.len() {
            self.selected_idx = hits.len() - 1;
        }
        let hit_count = hits.len();

        div()
            .id("dock-launcher-scroll")
            .debug_selector(|| "dock-launcher".into())
            .size_full()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .p(px(16.0))
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                match ev.keystroke.key.as_str() {
                    "escape" if !this.search_query.is_empty() => this.clear_search(window, cx),
                    "up" if hit_count > 0 => {
                        this.selected_idx = this.selected_idx.saturating_sub(1);
                        cx.notify();
                    }
                    "down" if hit_count > 0 => {
                        if this.selected_idx + 1 < hit_count {
                            this.selected_idx += 1;
                            cx.notify();
                        }
                    }
                    "enter" if hit_count > 0 => this.activate_selected_hit(window, cx),
                    _ => {}
                }
            }))
            .child(
                div()
                    .id("dock-launcher-search")
                    .debug_selector(|| "dock-launcher-search".into())
                    .w_full()
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded(px(RADIUS_LG))
                    .bg(t.surface)
                    .border_1()
                    .border_color(if is_focused { t.accent_line } else { t.line })
                    .child(
                        Input::new(&self.search_input)
                            .appearance(false)
                            .cleanable(true)
                            .prefix(
                                Icon::new(IconName::Search)
                                    .size(px(14.0))
                                    .text_color(t.fg_4),
                            ),
                    ),
            )
            .child(if query.is_empty() {
                self.render_grid(effective_w, &t, cx)
            } else {
                self.render_hits(hits, &t, cx)
            })
    }
}

fn render_grid_card(
    entry: &LauncherEntry,
    title: String,
    desc: String,
    open_label: String,
    t: &ZhuyeTheme,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let elem_id = ElementId::Name(format!("launcher-{}", entry.id).into());
    let hover_bg = t.surface_2;
    let hover_border = t.line_2;
    let card = div()
        .id(elem_id.clone())
        .w_full()
        .min_w(px(0.0))
        .p(px(10.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg).border_color(hover_border))
        .flex()
        .items_start()
        .gap(px(10.0))
        .child(icon_box(entry.icon.clone(), t))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .text_size(px(t.fs_sm))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(t.fg)
                                .truncate()
                                .child(title),
                        )
                        .child(open_pill(open_label, t)),
                )
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_3)
                        .line_height(px(15.0))
                        .child(desc),
                ),
        );
    named_debug_selector(card, &elem_id)
}

fn icon_box(icon: IconName, t: &ZhuyeTheme) -> gpui_kit::Div {
    div()
        .w(px(30.0))
        .h(px(30.0))
        .flex_shrink_0()
        .rounded(px(RADIUS_SM))
        .bg(t.surface_2)
        .border_1()
        .border_color(t.line)
        .flex()
        .items_center()
        .justify_center()
        .child(Icon::new(icon).size(px(15.0)).text_color(t.fg_2))
}

fn open_pill(label: String, t: &ZhuyeTheme) -> gpui_kit::Div {
    div()
        .flex_shrink_0()
        .px(px(7.0))
        .py(px(1.5))
        .rounded(px(999.0))
        .bg(t.surface_2)
        .border_1()
        .border_color(t.line)
        .text_size(px(t.fs_xs))
        .text_color(t.fg_3)
        .child(label)
}
