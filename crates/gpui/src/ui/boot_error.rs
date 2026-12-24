//! 宿主机启动失败时的原生降级错误视图（严守设计系统：仅消费 `ZhuyeTheme` token，零硬编码颜色）。

use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled, Window, div, px,
};

use crate::theme::ThemeState;
use crate::theme::tokens::{RADIUS_LG, RADIUS_MD};

/// 当配置解析失败或宿主运行时初始化失败时展示的中文降级页面（不 panic 退出）。
pub struct BootErrorView {
    error: String,
    config_path: Option<String>,
}

impl BootErrorView {
    pub fn new(error: String, config_path: Option<String>) -> Self {
        Self { error, config_path }
    }
}

impl Render for BootErrorView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = ThemeState::current(cx);
        let config_hint = self
            .config_path
            .as_deref()
            .unwrap_or("~/.zhuye/config.toml");

        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.bg)
            .text_color(theme.fg)
            .p(px(24.0))
            .child(
                div()
                    .w(px(560.0))
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .p(px(24.0))
                    .rounded(px(RADIUS_LG))
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.line)
                    .child(
                        div()
                            .text_size(px(18.0))
                            .text_color(theme.danger)
                            .child("烛夜启动失败（已进入安全降级模式）"),
                    )
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(theme.fg)
                            .child("检测到配置文件解析失败或宿主运行时初始化异常，已阻止静默回退默认值。请修复后重启应用。"),
                    )
                    .child(
                        div()
                            .p(px(12.0))
                            .rounded(px(RADIUS_MD))
                            .bg(theme.danger_bg)
                            .border_1()
                            .border_color(theme.line)
                            .text_size(px(12.0))
                            .text_color(theme.fg)
                            .child(self.error.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(theme.fg)
                            .child(format!("配置路径：{config_hint}")),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .pt(px(4.0))
                            .child(
                                div()
                                    .id("boot-error-quit")
                                    .px(px(14.0))
                                    .py(px(7.0))
                                    .rounded(px(RADIUS_MD))
                                    .bg(theme.accent)
                                    .text_color(theme.on_white)
                                    .text_size(px(13.0))
                                    .cursor_pointer()
                                    .on_click(|_, _, cx| cx.quit())
                                    .child("退出应用"),
                            ),
                    ),
            )
    }
}
