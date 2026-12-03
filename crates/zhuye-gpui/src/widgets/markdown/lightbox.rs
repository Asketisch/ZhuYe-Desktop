//! 图片放大灯箱浮层（1:1 映射 `src/components/Lightbox.tsx`）。
//!
//! 点击 Markdown 内嵌图片或聊天附件缩略图后弹出全屏暗色半透明遮罩，按 `ObjectFit::Contain`
//! 居中适配放大图像，支持 Esc 键、点击遮罩空白处或右上角关闭按钮退出。

use std::sync::Arc;

use gpui_kit::{
    App, Context, FocusHandle, Focusable, InteractiveElement as _, IntoElement, KeyDownEvent,
    MouseButton, ObjectFit, ParentElement as _, Render, RenderImage, SharedString,
    StatefulInteractiveElement as _, Styled, StyledImage, Window, div, img, px,
};

use crate::theme::{RADIUS_MD, RADIUS_SM, ThemeState, rgba_u8};

/// 当前放大预览图片载荷。
#[derive(Clone)]
pub struct LightboxImage {
    pub alt: SharedString,
    pub image: Arc<RenderImage>,
    pub width: u32,
    pub height: u32,
}

/// 挂载在根视图或 Markdown 宿主中的灯箱控制器实体。
pub struct ImageLightbox {
    focus: FocusHandle,
    active: Option<LightboxImage>,
}

impl Focusable for ImageLightbox {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ImageLightbox {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            active: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.active.is_some()
    }

    pub fn active(&self) -> Option<&LightboxImage> {
        self.active.as_ref()
    }

    /// 打开指定图片放大预览，并将键盘焦点转移至灯箱以便响应 Esc 关闭。
    pub fn open(
        &mut self,
        image: LightboxImage,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.active = Some(image);
        if let Some(w) = window {
            w.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// 关闭灯箱预览。
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.active.take().is_some() {
            cx.notify();
        }
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "escape" {
            self.close(cx);
            cx.stop_propagation();
        }
    }
}

impl Render for ImageLightbox {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(item) = self.active.as_ref() else {
            return div().id("zhuye-lightbox-closed").into_any_element();
        };
        let theme = ThemeState::current(cx);
        let backdrop = rgba_u8(0, 0, 0, 0.78);
        let dim_label = if item.alt.is_empty() {
            format!("{} × {}", item.width, item.height)
        } else {
            format!("{}  ({} × {})", item.alt, item.width, item.height)
        };

        div()
            .id("zhuye-lightbox-overlay")
            .track_focus(&self.focus)
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(backdrop)
            .p_6()
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.close(cx);
                }),
            )
            .child(
                div()
                    .id("zhuye-lightbox-frame")
                    .relative()
                    .max_w_full()
                    .max_h_full()
                    .p_3()
                    .rounded(px(RADIUS_MD))
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.line_2)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_4()
                            .child(
                                div()
                                    .text_size(px(theme.fs_xs))
                                    .text_color(theme.fg_2)
                                    .child(dim_label),
                            )
                            .child(
                                div()
                                    .id("zhuye-lightbox-close")
                                    .cursor_pointer()
                                    .px_2()
                                    .py_0p5()
                                    .rounded(px(RADIUS_SM))
                                    .bg(theme.fill)
                                    .text_size(px(theme.fs_xs))
                                    .text_color(theme.fg)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.close(cx);
                                    }))
                                    .child("×"),
                            ),
                    )
                    .child(
                        img(item.image.clone())
                            .max_w(px(920.0))
                            .max_h(px(640.0))
                            .object_fit(ObjectFit::Contain),
                    ),
            )
            .into_any_element()
    }
}
