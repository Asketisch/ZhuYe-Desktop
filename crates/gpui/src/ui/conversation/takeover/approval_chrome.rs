//! 审批卡片共用视觉原语与回执派发（供对话接管卡与右上角 Agent Inbox 复用）。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{AnyElement, App, Hsla, IntoElement, ParentElement as _, Styled, div, px};
use zhuye_protocol::{ReviewDecision, RiskLevel};

use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::theme::tokens::{RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::primitives::{badge_pill, tr};

/// 按风险等级解析 `(文案键, 背景色, 前景色)`，统一对话审批卡与收件箱的警示语义。
pub(crate) fn approval_risk_spec(risk: RiskLevel, t: &ZhuyeTheme) -> (&'static str, Hsla, Hsla) {
    match risk {
        RiskLevel::Low => ("approval.riskLow", t.ok_bg, t.ok),
        RiskLevel::Medium => ("approval.riskMedium", t.warn_bg, t.warn),
        RiskLevel::High => ("approval.riskHigh", t.danger_bg, t.danger),
    }
}

/// 渲染审批风险等级徽章（复刻 affectUI Pro Approval Card 顶部色标胶囊）。
pub(crate) fn approval_risk_badge(risk: RiskLevel, t: &ZhuyeTheme, cx: &App) -> AnyElement {
    let (key, bg, fg) = approval_risk_spec(risk, t);
    badge_pill(tr(key, cx), bg, fg, t)
}

/// 渲染 32px 圆角图标磁贴（用于审批卡与接管卡头部强化视觉锚点）。
pub(crate) fn takeover_icon_tile(icon: IconName, color: Hsla, bg: Hsla) -> AnyElement {
    div()
        .w(px(30.0))
        .h(px(30.0))
        .flex_shrink_0()
        .rounded(px(RADIUS_SM))
        .bg(bg)
        .border_1()
        .border_color(color.opacity(0.32))
        .flex()
        .items_center()
        .justify_center()
        .child(Icon::new(icon).size(px(15.0)).text_color(color))
        .into_any_element()
}

/// 渲染内联快捷键徽章（如 `Esc` / `⌘↵`）。
pub(crate) fn kbd_hint(label: impl Into<String>, t: &ZhuyeTheme) -> AnyElement {
    div()
        .px(px(4.5))
        .py(px(1.0))
        .rounded(px(RADIUS_XS))
        .bg(t.fill)
        .border_1()
        .border_color(t.line)
        .text_size(px(t.fs_xs - 1.5))
        .text_color(t.fg_3)
        .child(label.into())
        .into_any_element()
}

/// 统一向 `AgentStore` 提交工具或 Hook 审批决定。
pub(crate) fn respond_approval(id: String, is_hook: bool, decision: ReviewDecision, cx: &mut App) {
    let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
        return;
    };
    let Some(store_h) = cx.try_global::<AgentStoreHandle>().cloned() else {
        return;
    };
    store_h.0.update(cx, |store, cx| {
        store.respond_approval(id, is_hook, decision, host.agent.clone(), cx);
    });
}
