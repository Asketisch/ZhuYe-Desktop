//! Composer 底栏模型左侧的上下文窗口剩余容量指示器。

use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _,
    Styled, div, px,
};

use crate::stores::policy::resolve_app_context_window;
use crate::stores::{AgentState, DockTabKind, InspectorTab};
use crate::theme::tokens::{RADIUS_SM, ZhuyeTheme};
use crate::ui::nav::ShellActions;
use crate::ui::primitives::{format_compact_tokens, tr_vars, with_tooltip};

/// 计算上下文微指示器的已用百分比（供环形进度弧使用）与剩余百分比（供悬浮提示使用）。
pub(crate) fn context_ring_percentages(used: u32, window: u32) -> (f32, u32) {
    if window == 0 {
        return (0.0, 0);
    }
    let remaining = window.saturating_sub(used);
    let used_pct = ((f64::from(used) / f64::from(window)) * 100.0).clamp(0.0, 100.0) as f32;
    let rem_pct = ((f64::from(remaining) / f64::from(window)) * 100.0)
        .round()
        .clamp(0.0, 100.0) as u32;
    (used_pct, rem_pct)
}

/// 渲染模型选择胶囊左侧的上下文窗口容量微指示器（点击可打开检查器概览）。
pub(crate) fn render_context_remaining_pill(
    agent_state: &AgentState,
    current_model_spec: &str,
    t: &ZhuyeTheme,
    cx: &App,
) -> Option<AnyElement> {
    let win = resolve_app_context_window(agent_state, current_model_spec, cx)?;
    if win == 0 {
        return None;
    }
    let used = agent_state
        .tokens
        .as_ref()
        .map(|tk| {
            if tk.last_call_input > 0 {
                tk.last_call_input
            } else {
                tk.turn.input.saturating_add(tk.turn.output)
            }
        })
        .unwrap_or(0);
    let remaining = win.saturating_sub(used);
    let (used_pct, rem_pct) = context_ring_percentages(used, win);
    let color = if used_pct >= 85.0 {
        t.danger
    } else if used_pct >= 70.0 {
        t.warn
    } else {
        t.accent
    };
    let rem_str = format_compact_tokens(u64::from(remaining));
    let tip = tr_vars(
        "composer.contextRemainingTip",
        &[
            ("remaining", rem_str),
            ("pct", rem_pct.to_string()),
            ("used", format_compact_tokens(u64::from(used))),
            ("window", format_compact_tokens(u64::from(win))),
        ],
        cx,
    );
    let hover = t.fill;
    let pill = div()
        .id("comp-context-remaining")
        .debug_selector(|| "comp-context-remaining".into())
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .w(px(22.0))
        .h(px(22.0))
        .rounded(px(RADIUS_SM))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(|_, _, cx| {
            ShellActions::open_dock_tab(DockTabKind::Inspector, cx);
            ShellActions::set_inspector_tab(InspectorTab::Overview, cx);
        })
        .child(
            // 与检查器「已用上下文」环形图同向：按已用比例（used_pct）正向前进。
            ProgressCircle::new("comp-ctx-ring")
                .value(used_pct)
                .color(color)
                .w(px(14.0))
                .h(px(14.0)),
        );
    Some(gpui_kit::IntoElement::into_any_element(with_tooltip(
        pill, tip,
    )))
}

#[cfg(test)]
mod tests {
    use super::context_ring_percentages;

    #[test]
    fn context_ring_uses_forward_used_ratio_while_tip_keeps_remaining_pct() {
        // 25.4K / 1M：环形进度应按已用 ~2.54% 正向绘制，而不是反过来填满 97%。
        let (used_pct, rem_pct) = context_ring_percentages(25_400, 1_000_000);
        assert!(
            (used_pct - 2.54).abs() < 0.05,
            "已用百分比应为 ~2.54%，实际={used_pct}"
        );
        assert_eq!(rem_pct, 97, "tooltip 剩余百分比应为 97%");

        let (zero_used, full_rem) = context_ring_percentages(0, 1_000_000);
        assert_eq!(zero_used, 0.0);
        assert_eq!(full_rem, 100);
    }
}
