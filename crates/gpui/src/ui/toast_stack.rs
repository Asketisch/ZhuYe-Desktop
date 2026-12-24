//! 右下角层叠 Toaster 浮层（复刻 affectUI Pro Toaster 视觉层次：扇形堆叠、图标磁贴、细倒计时条）。

use std::time::Duration;

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, BoxShadow, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled, Window, div, point,
    px,
};

use crate::stores::types::{Toast, ToastKind};
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::primitives::toast_auto_dismiss_delay;

/// 渲染右下角层叠通知栈：超过 1 条时带柔和阴影层级，每条附语义图标磁贴与自动关闭进度细条。
pub fn toast_overlay<F>(toasts: &[Toast], on_dismiss: F, t: &ZhuyeTheme) -> AnyElement
where
    F: Fn(&str, &mut Window, &mut gpui_kit::App) + Clone + 'static,
{
    if toasts.is_empty() {
        return div().into_any_element();
    }
    let start = toasts.len().saturating_sub(4);
    let slice = &toasts[start..];
    let total = slice.len();
    div()
        .id("zhuye-toast-stack")
        .debug_selector(|| "zhuye-toast-stack".into())
        .absolute()
        .bottom(px(36.0))
        .right(px(16.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .w(px(332.0))
        .children(slice.iter().enumerate().map(|(idx, toast)| {
            let depth_from_front = total.saturating_sub(idx + 1);
            render_toast_card(toast, depth_from_front, on_dismiss.clone(), t)
        }))
        .into_any_element()
}

fn render_toast_card<F>(
    toast: &Toast,
    depth_from_front: usize,
    on_dismiss: F,
    t: &ZhuyeTheme,
) -> AnyElement
where
    F: Fn(&str, &mut Window, &mut gpui_kit::App) + Clone + 'static,
{
    let (icon, accent, bg) = match toast.kind {
        ToastKind::Success => (IconName::CircleCheck, t.ok, t.ok_bg),
        ToastKind::Warn => (IconName::TriangleAlert, t.warn, t.warn_bg),
        ToastKind::Error => (IconName::CircleX, t.danger, t.danger_bg),
        ToastKind::Info => (IconName::Info, t.accent, t.accent_bg),
    };
    let id = toast.id.clone();
    let card_id = SharedString::from(format!("toast-card-{}", toast.id));
    let card_dbg = card_id.clone();
    let fill = t.fill;
    let fg_3 = t.fg_3;
    let delay = toast_auto_dismiss_delay(toast.kind);
    // 越靠后的旧通知视觉上略微内敛，形成层叠景深
    let card_alpha = (1.0 - depth_from_front as f32 * 0.08).clamp(0.76, 1.0);
    let shadow_alpha = if depth_from_front == 0 { 0.24 } else { 0.14 };

    let card = div()
        .id(card_id.clone())
        .debug_selector(move || card_dbg.to_string())
        .relative()
        .overflow_hidden()
        .rounded(px(RADIUS_MD))
        .bg(t.surface_2)
        .border_1()
        .border_color(accent.opacity(if depth_from_front == 0 { 0.45 } else { 0.28 }))
        .opacity(card_alpha)
        .shadow(vec![
            BoxShadow {
                color: t.fg.opacity(0.06),
                offset: point(px(0.0), px(0.0)),
                blur_radius: px(0.0),
                spread_radius: px(0.5),
                inset: false,
            },
            BoxShadow {
                color: t.bg.opacity(shadow_alpha),
                offset: point(px(0.0), px(6.0)),
                blur_radius: px(18.0),
                spread_radius: px(0.0),
                inset: false,
            },
        ])
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_start()
                .gap(px(9.0))
                .px(px(12.0))
                .py(px(10.0))
                .child(
                    div()
                        .w(px(22.0))
                        .h(px(22.0))
                        .flex_shrink_0()
                        .rounded(px(RADIUS_SM))
                        .bg(bg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Icon::new(icon).size(px(13.0)).text_color(accent)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .pt(px(2.0))
                        .text_size(px(t.fs_sm))
                        .text_color(t.fg)
                        .child(toast.message.clone()),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("toast-close-{}", toast.id)))
                        .cursor_pointer()
                        .p(px(2.0))
                        .rounded(px(RADIUS_XS))
                        .hover(move |s| s.bg(fill))
                        .on_click(move |_, window, cx| on_dismiss(&id, window, cx))
                        .child(Icon::new(IconName::Close).size(px(12.0)).text_color(fg_3)),
                ),
        )
        .child(
            div().h(px(2.0)).w_full().bg(t.line.opacity(0.45)).child(
                div()
                    .id(SharedString::from(format!("toast-prog-{}", toast.id)))
                    .h_full()
                    .bg(accent.opacity(0.82))
                    .with_animation(
                        SharedString::from(format!("toast-bar-{}", toast.id)),
                        Animation::new(delay).with_max_fps(24.0),
                        |el, progress| el.w(gpui_kit::relative(1.0 - progress)),
                    ),
            ),
        );

    card.with_animation(
        SharedString::from(format!("toast-enter-{}", toast.id)),
        Animation::new(Duration::from_millis(180)).with_max_fps(30.0),
        move |el, p| el.opacity((0.25 + 0.75 * p) * card_alpha),
    )
    .into_any_element()
}
