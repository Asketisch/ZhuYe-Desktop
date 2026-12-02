//! 运行状态灯与呼吸动画原语（基于 `gpui_kit::Animation` 全局同步时钟脉动）。

use std::time::Duration;

use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled, div, pulsating_between, px,
};

const BREATH_PERIOD: Duration = Duration::from_millis(1600);

/// 渲染统一槽位的圆形状态灯；当 `breathing == true` 时附加柔光外环并平滑呼吸脉动。
/// 外环与核心圆点固定居中在 `(size + 4)px` 方槽内，避免运行态与空闲态切换时造成同行文本抖动。
pub fn status_dot(
    id: impl Into<SharedString>,
    size: f32,
    color: Hsla,
    breathing: bool,
) -> AnyElement {
    let base_id: SharedString = id.into();
    let slot = size + 4.0;
    let dbg_id = base_id.clone();

    let core = div().w(px(size)).h(px(size)).rounded(px(99.0)).bg(color);

    if !breathing {
        return div()
            .id(base_id)
            .debug_selector(move || dbg_id.to_string())
            .w(px(slot))
            .h(px(slot))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(core)
            .into_any_element();
    }

    let anim_id = SharedString::from(format!("{base_id}-pulse"));
    let pulse_dbg = anim_id.clone();
    let halo = div()
        .id(anim_id.clone())
        .debug_selector(move || pulse_dbg.to_string())
        .w(px(slot))
        .h(px(slot))
        .rounded(px(99.0))
        .bg(color.opacity(0.32))
        .flex()
        .items_center()
        .justify_center()
        .child(core)
        .with_animation(
            anim_id,
            Animation::new(BREATH_PERIOD)
                .repeat_synced()
                .with_easing(pulsating_between(0.28, 1.0))
                .with_max_fps(24.0),
            |el, alpha| el.opacity(alpha),
        );

    div()
        .id(base_id)
        .debug_selector(move || dbg_id.to_string())
        .w(px(slot))
        .h(px(slot))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .child(halo)
        .into_any_element()
}
