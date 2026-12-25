//! Thinking Loader 与 3×3 像素 Twinkle 徽记（复刻 affectUI 开源/Pro 思考态质感）。

use std::f32::consts::TAU;
use std::time::Duration;

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, PathBuilder, SharedString, Styled, div, point, pulsating_between, px,
};

use super::twinkle_cell_alpha;
use crate::theme::tokens::ZhuyeTheme;

const SPIN_PERIOD: Duration = Duration::from_millis(1200);
const TWINKLE_PERIOD: Duration = Duration::from_millis(1500);
const SHIMMER_TEXT_PERIOD: Duration = Duration::from_millis(1800);

/// 8 射线旋转指示器；完成态（`running == false`）切换为静态对勾图标，零后台耗电。
pub fn thinking_loader_spinner(
    id: impl Into<SharedString>,
    size: f32,
    color: Hsla,
    done_color: Hsla,
    running: bool,
    has_error: bool,
) -> AnyElement {
    let base_id: SharedString = id.into();
    let dbg_id = base_id.clone();
    if !running {
        let icon = if has_error {
            IconName::CircleX
        } else {
            IconName::CircleCheck
        };
        let fg = if has_error { color } else { done_color };
        return div()
            .id(base_id)
            .debug_selector(move || dbg_id.to_string())
            .w(px(size))
            .h(px(size))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::new(icon).size(px(size)).text_color(fg))
            .into_any_element();
    }

    let anim_id = SharedString::from(format!("{base_id}-pulse"));
    let pulse_dbg = anim_id.clone();
    let phase_color = color;
    let pulse_layer = div()
        .id(anim_id.clone())
        .debug_selector(move || pulse_dbg.to_string())
        .size_full()
        .child(
            gpui_kit::canvas(
                move |_bounds, _window, _cx| (),
                move |bounds, (), window, _cx| {
                    let cx_pt = bounds.origin.x + bounds.size.width * 0.5;
                    let cy_pt = bounds.origin.y + bounds.size.height * 0.5;
                    let r_out = bounds.size.width.as_f32().min(bounds.size.height.as_f32()) * 0.44;
                    let r_in = r_out * 0.44;
                    let stroke_w = (r_out * 0.24).clamp(1.1, 2.0);
                    for i in 0..8 {
                        let angle = (i as f32 / 8.0) * TAU;
                        let x1 = cx_pt + px(angle.cos() * r_in);
                        let y1 = cy_pt + px(angle.sin() * r_in);
                        let x2 = cx_pt + px(angle.cos() * r_out);
                        let y2 = cy_pt + px(angle.sin() * r_out);
                        let mut pb = PathBuilder::stroke(px(stroke_w));
                        pb.move_to(point(x1, y1));
                        pb.line_to(point(x2, y2));
                        if let Ok(path) = pb.build() {
                            let alpha = 0.20 + 0.80 * ((i as f32 + 1.0) / 8.0);
                            window.paint_path(path, phase_color.opacity(alpha));
                        }
                    }
                },
            )
            .size_full(),
        )
        .with_animation(
            anim_id,
            Animation::new(SPIN_PERIOD)
                .repeat_synced()
                .with_easing(pulsating_between(0.45, 1.0))
                .with_max_fps(24.0),
            |el, pulse| el.opacity(pulse),
        );
    div()
        .id(base_id)
        .debug_selector(move || dbg_id.to_string())
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .child(pulse_layer)
        .into_any_element()
}

/// 3×3 像素矩阵对角闪烁徽记（复刻 affectUI Agent 工作态标记，仅 9 个小方块、零位图分配）。
pub fn pixel_twinkle_mark(
    id: impl Into<SharedString>,
    cell_size: f32,
    gap: f32,
    color: Hsla,
    active: bool,
) -> AnyElement {
    let base_id: SharedString = id.into();
    let total = cell_size * 3.0 + gap * 2.0;
    let mut grid = div()
        .id(base_id.clone())
        .w(px(total))
        .h(px(total))
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(gap));

    for row in 0..3 {
        let mut line = div().flex().gap(px(gap));
        for col in 0..3 {
            let static_a = twinkle_cell_alpha(row, col, 0.25);
            let cell = div()
                .w(px(cell_size))
                .h(px(cell_size))
                .rounded(px(0.8))
                .bg(color.opacity(if active { static_a } else { 0.45 }));
            let node = if active {
                let offset = ((row + col) as u64) * 140;
                let cid = SharedString::from(format!("{base_id}-{row}-{col}"));
                cell.with_animation(
                    cid,
                    Animation::new(Duration::from_millis(
                        TWINKLE_PERIOD.as_millis() as u64 + offset,
                    ))
                    .repeat_synced()
                    .with_easing(pulsating_between(0.18, 1.0))
                    .with_max_fps(18.0),
                    |el, alpha| el.opacity(alpha),
                )
                .into_any_element()
            } else {
                cell.into_any_element()
            };
            line = line.child(node);
        }
        grid = grid.child(line);
    }
    grid.into_any_element()
}

/// 带柔和微光呼吸的运行态阶段文本标签（静止时退化为普通只读文本）。
pub fn thinking_phase_label(
    id: impl Into<SharedString>,
    label: String,
    running: bool,
    t: &ZhuyeTheme,
) -> AnyElement {
    let base_id: SharedString = id.into();
    let text = div()
        .id(base_id.clone())
        .flex_1()
        .min_w(px(0.0))
        .truncate()
        .text_size(px(t.fs_xs))
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .text_color(if running { t.fg } else { t.fg_2 })
        .child(label);
    if !running {
        return text.into_any_element();
    }
    text.with_animation(
        base_id,
        Animation::new(SHIMMER_TEXT_PERIOD)
            .repeat_synced()
            .with_easing(pulsating_between(0.62, 1.0))
            .with_max_fps(20.0),
        |el, alpha| el.opacity(alpha),
    )
    .into_any_element()
}
