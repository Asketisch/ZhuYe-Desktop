//! ⌘K 全局命令面板模态窗视图与模糊过滤渲染。

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled, Window, div, px,
};

use crate::i18n::{I18nState, Locale, t as t_static};
use crate::stores::ShellUiHandle;
use crate::theme::tokens::{RADIUS_LG, RADIUS_SM};
use crate::ui::harness::palette_catalog::{PaletteItem, execute_palette_action, palette_catalog};
use crate::ui::nav::ShellActions;
use crate::ui::primitives::{badge_pill, fuzzy_score, key_hint, theme, tr};

// 保持 `harness::palette::InboxOverlay` 对外部调用方的重导出兼容。
pub use crate::ui::harness::inbox_overlay::InboxOverlay;

/// ⌘K 全局模糊搜索命令面板视图。
pub struct CommandPaletteView {
    input: Entity<InputState>,
    active_idx: usize,
    was_open: bool,
}

impl CommandPaletteView {
    /// 构造全局命令面板并监听搜索输入变化。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ph = tr("palette.placeholder", cx);
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(ph));
        cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, _window, cx| {
            if matches!(ev, InputEvent::Change) {
                this.active_idx = 0;
                cx.notify();
            }
        })
        .detach();
        // 语言切换时更新命令面板输入框占位提示
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let ph = tr("palette.placeholder", cx);
            this.input
                .update(cx, |st, cx| st.set_placeholder(ph, window, cx));
            cx.notify();
        })
        .detach();
        Self {
            input,
            active_idx: 0,
            was_open: false,
        }
    }

    fn filtered(&self, cx: &App) -> Vec<(PaletteItem, String)> {
        let query = self.input.read(cx).value().to_string();
        let mut hits: Vec<(i32, PaletteItem, String)> = palette_catalog()
            .into_iter()
            .filter_map(|item| {
                let label = tr(item.label_key, cx);
                let en_label = t_static(item.label_key, Locale::En);
                let mut best = fuzzy_score(&query, &label);
                if let Some(s) = fuzzy_score(&query, &en_label) {
                    best = Some(best.map_or(s, |b| b.max(s)));
                }
                for kw in item.keywords {
                    if let Some(s) = fuzzy_score(&query, kw) {
                        best = Some(best.map_or(s, |b| b.max(s)));
                    }
                }
                best.map(|score| (score, item, label))
            })
            .collect();
        if !query.trim().is_empty() {
            hits.sort_by_key(|a| std::cmp::Reverse(a.0));
        }
        hits.truncate(24);
        hits.into_iter()
            .map(|(_, item, label)| (item, label))
            .collect()
    }
}

impl Render for CommandPaletteView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let open = cx
            .try_global::<ShellUiHandle>()
            .is_some_and(|h| h.0.read(cx).palette_open);
        if open && !self.was_open {
            self.was_open = true;
            self.active_idx = 0;
            self.input.update(cx, |st, cx| {
                st.set_value("", window, cx);
                st.focus(window, cx);
            });
        } else if !open {
            self.was_open = false;
            return div().into_any_element();
        }

        let t = theme(cx);
        let hits = self.filtered(cx);
        if self.active_idx >= hits.len() && !hits.is_empty() {
            self.active_idx = hits.len() - 1;
        }
        let hits_enter = hits.clone();
        let fill = t.fill;

        div()
            .id("zhuye-command-palette-scrim")
            .absolute()
            .inset_0()
            .bg(t.bg.opacity(0.65))
            .flex()
            .justify_center()
            .pt(px(88.0))
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
                ShellActions::toggle_palette(Some(false), cx);
            })
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                match ev.keystroke.key.as_str() {
                    "escape" => ShellActions::toggle_palette(Some(false), cx),
                    "up" => {
                        this.active_idx = this.active_idx.saturating_sub(1);
                        cx.notify();
                    }
                    "down" => {
                        if this.active_idx + 1 < hits_enter.len() {
                            this.active_idx += 1;
                            cx.notify();
                        }
                    }
                    "enter" => {
                        if let Some((item, _)) = hits_enter.get(this.active_idx) {
                            execute_palette_action(item.action, window, cx);
                        }
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .id("zhuye-command-palette-card")
                    .w(px(540.0))
                    .max_h(px(420.0))
                    .flex()
                    .flex_col()
                    .rounded(px(RADIUS_LG))
                    .bg(t.surface_2)
                    .border_1()
                    .border_color(t.line_2)
                    .overflow_hidden()
                    .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .px(px(14.0))
                            .py(px(10.0))
                            .border_b_1()
                            .border_color(t.line)
                            .child(
                                Icon::new(IconName::Search)
                                    .size(px(15.0))
                                    .text_color(t.fg_3),
                            )
                            .child(div().flex_1().child(Input::new(&self.input)))
                            .child(key_hint("Esc", &t)),
                    )
                    .child(
                        div()
                            .id("palette-results")
                            .flex_1()
                            .overflow_y_scrollbar()
                            .p(px(6.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .children(hits.into_iter().enumerate().map(|(idx, (item, label))| {
                                let selected = idx == self.active_idx;
                                let action = item.action;
                                div()
                                    .id(gpui_kit::SharedString::from(format!(
                                        "pal-item-{}",
                                        item.id
                                    )))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .px(px(10.0))
                                    .py(px(7.0))
                                    .rounded(px(RADIUS_SM))
                                    .bg(if selected {
                                        t.accent_soft
                                    } else {
                                        t.bg.opacity(0.0)
                                    })
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(fill))
                                    .on_click(move |_, window, cx| {
                                        execute_palette_action(action, window, cx);
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(Icon::new(item.icon).size(px(14.0)).text_color(
                                                if selected { t.accent } else { t.fg_3 },
                                            ))
                                            .child(
                                                div()
                                                    .text_size(px(t.fs_sm))
                                                    .text_color(t.fg)
                                                    .child(label),
                                            ),
                                    )
                                    .child(badge_pill(tr(item.category, cx), t.fill, t.fg_3, &t))
                            })),
                    ),
            )
            .into_any_element()
    }
}
