//! 骨架扫光占位块（Shimmer Loader）与增删比例条（灵感源自 affectUI Diff Timeline）。

use std::time::Duration;

use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled, div, linear_color_stop, linear_gradient,
    pulsating_between, px,
};

use crate::theme::tokens::{RADIUS_XS, ZhuyeTheme};

const SHIMMER_PERIOD: Duration = Duration::from_millis(2000);

/// 渲染单块低饱和度扫光骨架占位条（同步时钟脉动，限帧 24 FPS）。
pub fn skeleton_block(
    id: impl Into<SharedString>,
    width: Option<f32>,
    height: f32,
    radius: f32,
    t: &ZhuyeTheme,
) -> AnyElement {
    let base_id: SharedString = id.into();
    let mut block = div()
        .id(base_id.clone())
        .h(px(height))
        .rounded(px(radius))
        .bg(linear_gradient(
            90.0,
            linear_color_stop(t.surface_2, 0.0),
            linear_color_stop(t.fill, 1.0),
        ));
    block = match width {
        Some(w) => block.w(px(w)).flex_shrink_0(),
        None => block.w_full(),
    };
    block
        .with_animation(
            base_id,
            Animation::new(SHIMMER_PERIOD)
                .repeat_synced()
                .with_easing(pulsating_between(0.42, 0.96))
                .with_max_fps(24.0),
            |el, alpha| el.opacity(alpha),
        )
        .into_any_element()
}

/// 渲染紧凑红绿增删比例条（`added` / `removed` 为行数），无改动时返回空占位。
pub fn diff_ratio_bar(
    added: usize,
    removed: usize,
    bar_width: f32,
    bar_height: f32,
    add_color: Hsla,
    del_color: Hsla,
    track_color: Hsla,
) -> AnyElement {
    let total = added.saturating_add(removed);
    if total == 0 || !bar_width.is_finite() || bar_width <= 0.0 {
        return div().into_any_element();
    }
    let min_add = if added > 0 {
        2.0_f32.min(bar_width)
    } else {
        0.0
    };
    let min_del = if removed > 0 {
        2.0_f32.min(bar_width)
    } else {
        0.0
    };
    let max_add = (bar_width - min_del).max(min_add);
    let add_w = ((added as f32 / total as f32) * bar_width).clamp(min_add, max_add);
    let del_w = (bar_width - add_w).max(0.0);
    div()
        .w(px(bar_width))
        .h(px(bar_height))
        .rounded(px(RADIUS_XS))
        .bg(track_color)
        .overflow_hidden()
        .flex()
        .flex_shrink_0()
        .child(div().h_full().w(px(add_w)).bg(add_color))
        .child(div().h_full().w(px(del_w)).bg(del_color))
        .into_any_element()
}
