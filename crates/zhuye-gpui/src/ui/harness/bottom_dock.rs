//! 底部可折叠终端 / 浏览器 / 文件预览面板（对齐 `BottomTabs.tsx`）。

use gpui_kit::component::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled, Window, div, px,
};
use zhuye_desktop_host::services;

use crate::app::HostRuntime;
use crate::i18n::I18nState;
use crate::stores::{ShellUiHandle, ShellUiStore};
use crate::theme::tokens::{RADIUS_XS, ZhuyeTheme};
use crate::ui::nav::ShellActions;
use crate::ui::primitives::{icon_btn, theme, tr};
use crate::ui::workbench::BrowserPanelView;
use crate::widgets::code_diff::CodeViewerView;
use crate::widgets::terminal::TerminalView;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BottomTab {
    Term,
    Browser,
    Preview,
}

/// 底部可折叠终端 / 浏览器 / 文件预览工作区。
pub struct BottomTerminalDock {
    tab: BottomTab,
    terminal: Option<Entity<TerminalView>>,
    browser: Entity<BrowserPanelView>,
    preview_input: Entity<InputState>,
    preview_code: Option<Entity<CodeViewerView>>,
    preview_err: Option<String>,
}

impl BottomTerminalDock {
    pub fn new(
        browser: Entity<BrowserPanelView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let preview_ph = tr("bottom.previewPlaceholder", cx);
        let preview_input = cx.new(|cx| InputState::new(window, cx).placeholder(preview_ph));
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let ph = tr("bottom.previewPlaceholder", cx);
            this.preview_input
                .update(cx, |st, cx| st.set_placeholder(ph, window, cx));
            cx.notify();
        })
        .detach();
        cx.subscribe_in(
            &preview_input,
            window,
            |this, ent, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    let path = ent.read(cx).value().to_string();
                    this.load_preview(path, window, cx);
                }
            },
        )
        .detach();
        Self {
            tab: BottomTab::Term,
            terminal: None,
            browser,
            preview_input,
            preview_code: None,
            preview_err: None,
        }
    }

    fn ensure_terminal(&mut self, cx: &mut Context<Self>) {
        if self.terminal.is_some() {
            return;
        }
        let ws = cx
            .try_global::<HostRuntime>()
            .map(|rt| rt.agent.workspace())
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let term = cx.new(|cx| TerminalView::new_pty(ws, cx));
        self.terminal = Some(term);
    }

    fn load_preview(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let trimmed = path.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        match services::files::read_file(&host.agent, &trimmed) {
            Ok(res) => {
                let text = if res.binary {
                    tr("files.binary", cx)
                } else {
                    res.content
                };
                self.preview_err = None;
                match &self.preview_code {
                    Some(ent) => ent.update(cx, |v, cx| {
                        v.set_document(trimmed.clone(), &text, window, cx)
                    }),
                    None => {
                        let ent =
                            cx.new(|cx| CodeViewerView::new(trimmed, &text, true, window, cx));
                        self.preview_code = Some(ent);
                    }
                }
            }
            Err(e) => {
                self.preview_err = Some(e.msg);
            }
        }
        cx.notify();
    }
}

impl Render for BottomTerminalDock {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let shell = cx
            .try_global::<ShellUiHandle>()
            .map(|h| h.0.read(cx).clone())
            .unwrap_or_else(|| ShellUiStore::from_persisted(&Default::default()));
        if !shell.term_open {
            return div().into_any_element();
        }
        if self.tab == BottomTab::Term {
            self.ensure_terminal(cx);
        }

        let height = shell.term_height.clamp(140, 480) as f32;
        div()
            .id("zhuye-bottom-dock")
            .h(px(height))
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(t.bg_2)
            .border_t_1()
            .border_color(t.line)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(10.0))
                    .py(px(4.0))
                    .border_b_1()
                    .border_color(t.line)
                    .bg(t.surface)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                bottom_tab_btn(
                                    "bottom-tab-term",
                                    tr("bottom.terminal", cx),
                                    self.tab == BottomTab::Term,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.tab = BottomTab::Term;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                bottom_tab_btn(
                                    "bottom-tab-browser",
                                    tr("bottom.browser", cx),
                                    self.tab == BottomTab::Browser,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.tab = BottomTab::Browser;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                bottom_tab_btn(
                                    "bottom-tab-preview",
                                    tr("bottom.preview", cx),
                                    self.tab == BottomTab::Preview,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.tab = BottomTab::Preview;
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .child(
                        icon_btn("bottom-close", IconName::Close, false, &t)
                            .on_click(|_, _, cx| ShellActions::toggle_term(cx)),
                    ),
            )
            .child(
                div().flex_1().overflow_hidden().child(match self.tab {
                    BottomTab::Term => match &self.terminal {
                        Some(term) => term.clone().into_any_element(),
                        None => div().into_any_element(),
                    },
                    BottomTab::Browser => self.browser.clone().into_any_element(),
                    BottomTab::Preview => div()
                        .flex()
                        .flex_col()
                        .size_full()
                        .child(
                            div()
                                .px(px(8.0))
                                .py(px(4.0))
                                .border_b_1()
                                .border_color(t.line)
                                .child(Input::new(&self.preview_input)),
                        )
                        .child(div().flex_1().overflow_hidden().child(
                            if let Some(err) = &self.preview_err {
                                div()
                                    .p(px(10.0))
                                    .text_color(t.danger)
                                    .child(err.clone())
                                    .into_any_element()
                            } else if let Some(code) = &self.preview_code {
                                code.clone().into_any_element()
                            } else {
                                div()
                                    .p(px(16.0))
                                    .text_size(px(t.fs_sm))
                                    .text_color(t.fg_4)
                                    .child(tr("bottom.previewEmpty", cx))
                                    .into_any_element()
                            },
                        ))
                        .into_any_element(),
                }),
            )
            .into_any_element()
    }
}

fn bottom_tab_btn(
    id: &'static str,
    label: String,
    active: bool,
    t: &ZhuyeTheme,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let hover = t.fill;
    div()
        .id(id)
        .px(px(8.0))
        .py(px(2.0))
        .rounded(px(RADIUS_XS))
        .bg(if active {
            t.accent_soft
        } else {
            t.bg.opacity(0.0)
        })
        .text_color(if active { t.accent } else { t.fg_3 })
        .text_size(px(t.fs_xs))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(label)
}
