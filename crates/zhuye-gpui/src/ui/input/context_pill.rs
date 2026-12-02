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

/// 渲染模型选择胶囊左侧的上下文窗口剩余数据微指示器（点击可打开检查器概览）。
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
    let used_pct = ((f64::from(used) / f64::from(win)) * 100.0).clamp(0.0, 100.0) as f32;
    let rem_pct = ((f64::from(remaining) / f64::from(win)) * 100.0)
        .round()
        .clamp(0.0, 100.0) as u32;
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
            ProgressCircle::new("comp-ctx-ring")
                .value(rem_pct as f32)
                .color(color)
                .w(px(14.0))
                .h(px(14.0)),
        );
    Some(gpui_kit::IntoElement::into_any_element(with_tooltip(
        pill, tip,
    )))
}
