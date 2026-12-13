//! 原生「关于 烛夜 ZhuYe」弹窗浮层（响应 `MenuCommand::About` 与 `ShellUiState::about_open`）。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    App, Context, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled, Window, div, px,
};

use crate::app::HostRuntime;
use crate::stores::{AgentStoreHandle, ShellUiHandle};
use crate::theme::tokens::{RADIUS_LG, RADIUS_MD, RADIUS_SM};
use crate::ui::primitives::{badge_pill, pill_btn, theme, tr};

/// 全局「关于」模态弹窗实体；由 `ShellUiState::about_open` 控制显隐。
pub struct AboutDialog;

impl AboutDialog {
    /// 构造「关于」弹窗实例。
    pub fn new() -> Self {
        Self
    }
}

impl Default for AboutDialog {
    fn default() -> Self {
        Self::new()
    }
}

fn close_about(cx: &mut App) {
    if let Some(shell) = cx.try_global::<ShellUiHandle>().cloned() {
        shell.0.update(cx, |s, cx| {
            if s.about_open {
                s.about_open = false;
                cx.notify();
            }
        });
    }
}

impl Render for AboutDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let open = cx
            .try_global::<ShellUiHandle>()
            .is_some_and(|h| h.0.read(cx).about_open);
        if !open {
            return div().into_any_element();
        }
        let t = theme(cx);
        let version = format!("v{}", env!("CARGO_PKG_VERSION"));
        let model = cx
            .try_global::<AgentStoreHandle>()
            .and_then(|h| {
                h.0.read(cx)
                    .state()
                    .session()
                    .map(|s| s.model.clone())
                    .filter(|m| !m.is_empty())
            })
            .unwrap_or_else(|| "—".to_string());
        let workspace = cx
            .try_global::<HostRuntime>()
            .map(|rt| rt.agent.workspace().display().to_string())
            .unwrap_or_else(|| "—".to_string());

        div()
            .id("about-dialog-backdrop")
            .absolute()
            .inset_0()
            .bg(t.bg.opacity(0.65))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, |_, _, cx| close_about(cx))
            .child(
                div()
                    .id("about-dialog-card")
                    .debug_selector(|| "about-dialog-card".into())
                    .w(px(420.0))
                    .p(px(20.0))
                    .rounded(px(RADIUS_LG))
                    .bg(t.surface_2)
                    .border_1()
                    .border_color(t.line_2)
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        Icon::new(IconName::Info)
                                            .size(px(18.0))
                                            .text_color(t.accent),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(t.fs_lg))
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(t.fg)
                                            .child(tr("about.agent", cx)),
                                    )
                                    .child(badge_pill(&version, t.accent_soft, t.accent, &t)),
                            )
                            .child(
                                pill_btn("about-dialog-close", tr("common.close", cx), false, &t)
                                    .on_click(|_, _, cx| close_about(cx)),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(t.fs_sm))
                            .text_color(t.fg_2)
                            .child(tr("about.agentDesc", cx)),
                    )
                    .child(
                        div()
                            .p(px(12.0))
                            .rounded(px(RADIUS_MD))
                            .bg(t.surface)
                            .border_1()
                            .border_color(t.line)
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(info_row(tr("about.version", cx), &version, &t))
                            .child(info_row(tr("about.model", cx), &model, &t))
                            .child(info_row(tr("about.workspace", cx), &workspace, &t))
                            .child(
                                div()
                                    .pt(px(4.0))
                                    .border_t_1()
                                    .border_color(t.line)
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(t.fs_xs))
                                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                                            .text_color(t.fg_3)
                                            .child(tr("about.builtWith", cx)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(t.fs_xs))
                                            .text_color(t.fg_2)
                                            .child(tr("about.builtWithDesc", cx)),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(RADIUS_SM))
                            .bg(t.fill)
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_3)
                            .child(tr("about.tagline", cx)),
                    ),
            )
            .into_any_element()
    }
}

fn info_row(
    label: impl Into<String>,
    value: &str,
    t: &crate::theme::tokens::ZhuyeTheme,
) -> gpui_kit::Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .text_size(px(t.fs_xs))
                .text_color(t.fg_3)
                .child(label.into()),
        )
        .child(
            div()
                .text_size(px(t.fs_xs))
                .text_color(t.fg)
                .child(value.to_string()),
        )
}
