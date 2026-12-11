//! 3D 硅晶核心体块沙盘控制栏、视口 HUD 遥测角标与悬停详情浮窗。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled, div, prelude::FluentBuilder as _, px,
};

use super::inspector_ctx_data::{CtxCountState, fmt_k};
use super::inspector_ctx_die::{EXPLODE_STEPS, SiliconDieView};
use super::inspector_ctx_die_data::{CtxDieGranularity, DieMonolith, DieSceneModel};
use super::inspector_ctx_map::part_color;
use crate::theme::ctx_palette::CtxPalette;
use crate::theme::tokens::{RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::primitives::{tr, tr_vars, with_tooltip};

/// 渲染紧凑单行三维视口控制台（粒度切换 · 爆炸间距 · 视差开关 · 复位镜头）。
pub(super) fn render_die_toolbar(
    granularity: CtxDieGranularity,
    explode_step_idx: usize,
    parallax_enabled: bool,
    cam_modified: bool,
    t: &ZhuyeTheme,
    cx: &mut Context<SiliconDieView>,
) -> gpui_kit::Div {
    let explode_pct = (EXPLODE_STEPS[explode_step_idx] * 100.0).round() as u32;
    div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .child(
                    div()
                        .flex()
                        .gap(px(2.0))
                        .p(px(2.0))
                        .rounded(px(RADIUS_SM))
                        .bg(t.fill)
                        .child(
                            tool_pill(
                                "ctx-die-gran-items",
                                tr("contextWindow.die.items", cx),
                                granularity == CtxDieGranularity::Items,
                                t,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_granularity(CtxDieGranularity::Items, cx);
                            })),
                        )
                        .child(
                            tool_pill(
                                "ctx-die-gran-cats",
                                tr("contextWindow.die.categories", cx),
                                granularity == CtxDieGranularity::Categories,
                                t,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_granularity(CtxDieGranularity::Categories, cx);
                            })),
                        ),
                )
                .child(
                    tool_pill(
                        "ctx-die-explode",
                        tr_vars(
                            "contextWindow.die.explode",
                            &[("pct", explode_pct.to_string())],
                            cx,
                        ),
                        explode_step_idx != 0,
                        t,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.cycle_explode(cx);
                    })),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .child(
                    tool_pill(
                        "ctx-die-parallax",
                        tr("contextWindow.die.parallax", cx),
                        parallax_enabled,
                        t,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_parallax(cx);
                    })),
                )
                .child(with_tooltip(
                    div()
                        .id("ctx-die-reset")
                        .debug_selector(|| "ctx-die-reset".into())
                        .h(px(22.0))
                        .px(px(6.0))
                        .rounded(px(RADIUS_XS))
                        .bg(t.fill)
                        .border_1()
                        .border_color(if cam_modified { t.line_2 } else { t.line })
                        .flex()
                        .items_center()
                        .gap(px(3.0))
                        .cursor_pointer()
                        .text_size(px(10.5))
                        .text_color(if cam_modified { t.fg } else { t.fg_3 })
                        .child(Icon::new(IconName::Undo2).size(px(11.0)))
                        .child(tr("contextWindow.die.reset", cx))
                        .on_click(cx.listener(|this, _, _, cx| this.reset_camera(cx))),
                    tr("contextWindow.die.reset", cx),
                )),
        )
}

fn tool_pill(
    id: &'static str,
    label: String,
    active: bool,
    t: &ZhuyeTheme,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(SharedString::from(id))
        .debug_selector(move || id.into())
        .h(px(20.0))
        .px(px(7.0))
        .rounded(px(RADIUS_XS))
        .cursor_pointer()
        .flex()
        .items_center()
        .text_size(px(10.5))
        .whitespace_nowrap()
        .text_color(if active { t.fg } else { t.fg_3 })
        .when(active, |b| {
            b.bg(t.surface_2).border_1().border_color(t.line)
        })
        .child(label)
}

/// 渲染视口左上角硅晶遥测徽标。
pub(super) fn render_stage_badge(
    scene: &DieSceneModel,
    count_state: CtxCountState,
    t: &ZhuyeTheme,
    pal: &CtxPalette,
    cx: &App,
) -> gpui_kit::Div {
    let badge_txt = if scene.window_tokens > 0 {
        format!(
            "{} · {} / {}",
            tr("contextWindow.die.badge", cx),
            fmt_k(scene.used_tokens),
            fmt_k(scene.window_tokens)
        )
    } else {
        tr("contextWindow.die.badge", cx)
    };
    let badge_dot = match count_state {
        CtxCountState::Live => pal.ok,
        CtxCountState::Counted => pal.die_gauge_fill,
        CtxCountState::Estimated => t.fg_4,
    };

    div()
        .absolute()
        .top(px(8.0))
        .left(px(8.0))
        .px(px(7.0))
        .py(px(3.0))
        .rounded(px(RADIUS_XS))
        .bg(t.surface.opacity(0.82))
        .border_1()
        .border_color(t.line)
        .flex()
        .items_center()
        .gap(px(5.0))
        .child(div().w(px(5.5)).h(px(5.5)).rounded(px(99.0)).bg(badge_dot))
        .child(
            div()
                .text_size(px(10.0))
                .text_color(t.fg_2)
                .whitespace_nowrap()
                .child(badge_txt),
        )
}

/// 渲染视口左下角微提示条。
pub(super) fn render_stage_hint(t: &ZhuyeTheme, cx: &App) -> gpui_kit::Div {
    div()
        .absolute()
        .bottom(px(6.0))
        .left(px(8.0))
        .px(px(6.0))
        .py(px(2.0))
        .rounded(px(RADIUS_XS))
        .bg(t.surface.opacity(0.72))
        .text_size(px(9.5))
        .text_color(t.fg_3)
        .whitespace_nowrap()
        .child(tr("contextWindow.die.hint", cx))
}

/// 渲染悬停晶柱的 3D 跟随 HUD 浮窗。
pub(super) fn render_hud_tooltip(
    m: &DieMonolith,
    scene: &DieSceneModel,
    pos: Option<[f32; 2]>,
    stage_w: f32,
    stage_h: f32,
    pal: &CtxPalette,
    cx: &App,
) -> AnyElement {
    let col = part_color(m.kind, pal);
    let denom = scene.used_tokens.max(1) as f64;
    let share = format!("{:.1}", (f64::from(m.tokens) / denom) * 100.0);
    let [px_pos, py_pos] = pos.unwrap_or([16.0, stage_h - 82.0]);
    let tip_x = (px_pos + 14.0).clamp(10.0, (stage_w - 196.0).max(10.0));
    let tip_y = (py_pos - 56.0).clamp(10.0, (stage_h - 82.0).max(10.0));

    div()
        .absolute()
        .left(px(tip_x))
        .top(px(tip_y))
        .w(px(184.0))
        .p(px(8.0))
        .rounded(px(8.0))
        .bg(pal.tip_bg)
        .border_1()
        .border_color(pal.tip_border)
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .min_w(px(0.0))
                        .flex_1()
                        .child(
                            div()
                                .w(px(8.0))
                                .h(px(8.0))
                                .rounded(px(2.5))
                                .flex_shrink_0()
                                .bg(col),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(pal.tip_fg)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(m.display_title(cx)),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(11.5))
                        .font_weight(gpui_kit::FontWeight::BOLD)
                        .text_color(pal.tip_fg)
                        .child(fmt_k(u64::from(m.tokens))),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .text_size(px(10.0))
                .text_color(pal.tip_muted)
                .child(m.display_subtitle(cx))
                .child(tr_vars(
                    "contextWindow.die.shareOfUsed",
                    &[("pct", share)],
                    cx,
                )),
        )
        .when(m.cached_tokens > 0, |this| {
            this.child(
                div()
                    .pt(px(3.0))
                    .border_t_1()
                    .border_color(pal.tip_border)
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .text_size(px(10.0))
                    .text_color(pal.ok)
                    .child(
                        Icon::new(IconName::CircleCheck)
                            .size(px(10.0))
                            .text_color(pal.ok),
                    )
                    .child(tr_vars(
                        "contextWindow.die.cachedPrefix",
                        &[("tokens", fmt_k(u64::from(m.cached_tokens)))],
                        cx,
                    )),
            )
        })
        .into_any_element()
}
