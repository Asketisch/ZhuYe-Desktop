//! Wave 1 设计系统原语、上下文环形仪表、模糊匹配引擎与全局 Toast 浮层。

use std::collections::BTreeMap;
use std::time::Duration;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, IconNamed};
use gpui_kit::{
    AnyElement, App, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement, Styled, Task, Window, div, px,
};

use crate::i18n::{I18nState, t, t_vars};
use crate::stores::AgentStoreHandle;
use crate::stores::types::{Toast, ToastKind};
use crate::theme::ThemeState;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, RADIUS_XS, ZhuyeTheme};

/// 无参 UI 回调类型别名（避免子模块重复声明）。
pub type UnitUiCallback = Box<dyn Fn(&mut Window, &mut App) + 'static>;
/// 携带字符串目标键的可克隆 UI 回调类型别名。
pub type TargetUiCallback = std::rc::Rc<dyn Fn(String, &mut Window, &mut App) + 'static>;

/// 前台轻提示（Toast）统一派发辅助工具。
pub struct ToastDispatch;

impl ToastDispatch {
    pub fn info(cx: &mut App, msg: impl Into<String>) {
        Self::push(crate::stores::types::ToastKind::Info, msg.into(), cx);
    }

    pub fn warn(cx: &mut App, msg: impl Into<String>) {
        Self::push(crate::stores::types::ToastKind::Warn, msg.into(), cx);
    }

    pub fn error(cx: &mut App, msg: impl Into<String>) {
        Self::push(crate::stores::types::ToastKind::Error, msg.into(), cx);
    }

    fn push(kind: crate::stores::types::ToastKind, msg: String, cx: &mut App) {
        if let Some(h) = cx.try_global::<crate::stores::AgentStoreHandle>().cloned() {
            h.0.update(cx, |s, cx| {
                crate::stores::reducer::push_toast(&mut s.state, kind, msg);
                cx.notify();
            });
        }
    }
}

pub use super::status_dot::status_dot;

/// 读取当前全局 Warm Graphite 主题令牌。
#[inline]
pub fn theme(cx: &App) -> ZhuyeTheme {
    ThemeState::current(cx)
}

/// 静态多语言文本查找快捷函数。
#[inline]
pub fn tr(key: &str, cx: &App) -> String {
    t(key, I18nState::current_locale(cx))
}

/// 带占位符插值的多语言查找快捷函数。
#[inline]
pub fn tr_vars<V: AsRef<str>>(key: &str, vars: &[(&str, V)], cx: &App) -> String {
    t_vars(key, I18nState::current_locale(cx), vars)
}

/// 紧凑语义胶囊标签。
pub fn badge_pill(label: impl Into<String>, bg: Hsla, fg: Hsla, t: &ZhuyeTheme) -> AnyElement {
    div()
        .px(px(6.0))
        .py(px(1.5))
        .rounded(px(RADIUS_XS))
        .bg(bg)
        .text_color(fg)
        .text_size(px(t.fs_xs))
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .line_height(px(14.0))
        .child(label.into())
        .into_any_element()
}

/// 键盘快捷键提示标签（如 `⌘K`、`Esc`、`↑↓`）。
pub fn key_hint(label: impl Into<String>, t: &ZhuyeTheme) -> AnyElement {
    div()
        .px(px(5.0))
        .py(px(1.0))
        .rounded(px(RADIUS_XS))
        .bg(t.fill)
        .border_1()
        .border_color(t.line)
        .text_color(t.fg_3)
        .text_size(px(t.fs_xs - 1.0))
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .child(label.into())
        .into_any_element()
}

/// 当元素标识为字符串名时附加调试选择器（仅 debug + test-support 生效，release 下为零成本空操作）。
pub(crate) fn named_debug_selector(
    el: gpui_kit::Stateful<gpui_kit::Div>,
    id: &gpui_kit::ElementId,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    if let gpui_kit::ElementId::Name(name) = id {
        let name = name.clone();
        el.debug_selector(move || name.to_string())
    } else {
        el
    }
}

/// 为任意可交互元素附加悬浮功能说明（Tooltip）。
pub fn with_tooltip<E: StatefulInteractiveElement>(el: E, tip: impl Into<SharedString>) -> E {
    let tip = tip.into();
    el.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
}

/// 带功能提示的统一图标微按钮（用于顶栏 / 工具条等无文字图标按钮）。
pub fn icon_btn_tip(
    id: impl Into<gpui_kit::ElementId>,
    icon: impl IconNamed,
    active: bool,
    tip: impl Into<SharedString>,
    t: &ZhuyeTheme,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    with_tooltip(icon_btn(id, icon, active, t), tip)
}

/// 统一图标微按钮（用于标题栏 / 工具条 / 卡片右操作簇）。
pub fn icon_btn(
    id: impl Into<gpui_kit::ElementId>,
    icon: impl IconNamed,
    active: bool,
    t: &ZhuyeTheme,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let id = id.into();
    let hover_bg = t.fill;
    let base_bg = if active {
        t.accent_soft
    } else {
        t.bg.opacity(0.0)
    };
    let fg = if active { t.accent } else { t.fg_2 };
    let el = div()
        .id(id.clone())
        .flex()
        .items_center()
        .justify_center()
        .w(px(26.0))
        .h(px(26.0))
        .rounded(px(RADIUS_SM))
        .bg(base_bg)
        .text_color(fg)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .child(Icon::new(icon).size(px(14.0)).text_color(fg));
    named_debug_selector(el, &id)
}

/// 紧凑文字+可选图标胶囊按钮（带主次视觉变体）。
pub fn pill_btn(
    id: impl Into<gpui_kit::ElementId>,
    label: impl Into<String>,
    primary: bool,
    t: &ZhuyeTheme,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let id = id.into();
    let (bg, fg, hover_bg, border) = if primary {
        (t.accent, t.on_white, t.accent_hover, t.accent)
    } else {
        (t.surface_2, t.fg_2, t.fill, t.line)
    };
    let el = div()
        .id(id.clone())
        .flex()
        .items_center()
        .gap(px(5.0))
        .px(px(9.0))
        .py(px(4.0))
        .rounded(px(RADIUS_SM))
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_color(fg)
        .text_size(px(t.fs_sm))
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .child(label.into());
    named_debug_selector(el, &id)
}

/// 危险/警告动作小按钮。
pub fn danger_btn(
    id: impl Into<gpui_kit::ElementId>,
    label: impl Into<String>,
    t: &ZhuyeTheme,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let bg = t.danger_bg;
    let fg = t.danger;
    let hover = t.fill;
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(5.0))
        .px(px(9.0))
        .py(px(4.0))
        .rounded(px(RADIUS_SM))
        .bg(bg)
        .border_1()
        .border_color(fg.opacity(0.4))
        .text_color(fg)
        .text_size(px(t.fs_sm))
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(label.into())
}

/// 对齐 `ContextGauge.tsx` 的环形上下文占用率仪表（支持 Empty/Normal/Warning/Critical 着色）。
pub fn context_ring(id: &'static str, pct: f32, t: &ZhuyeTheme) -> AnyElement {
    let clamped = pct.clamp(0.0, 100.0);
    let is_unused = clamped <= 0.0;
    let color = crate::ui::input::context_pill::context_ring_color(clamped, t);
    let ring_id: SharedString = if is_unused {
        format!("{id}-empty").into()
    } else {
        id.into()
    };
    let dbg_id: &'static str = if is_unused {
        "inspector-ctx-ring-empty"
    } else {
        "inspector-ctx-ring-active"
    };
    div()
        .debug_selector(move || id.into())
        .flex()
        .items_center()
        .gap(px(5.0))
        .child(crate::ui::input::context_pill::context_ring_circle(
            ring_id, clamped, dbg_id, t,
        ))
        .child(
            div()
                .text_size(px(t.fs_xs))
                .text_color(if clamped >= 70.0 { color } else { t.fg_3 })
                .child(format!("{}%", clamped.round() as u32)),
        )
        .into_any_element()
}

/// 对齐 `src/logic/input/fuzzy.ts` 的轻量化模糊匹配打分函数。
/// 返回 `None` 表示未命中，返回 `Some(score)` 时分值越高越匹配。
pub fn fuzzy_score(query: &str, candidate: &str) -> Option<i32> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return Some(0);
    }
    let text = candidate.to_ascii_lowercase();
    if text == q {
        return Some(200);
    }
    if text.starts_with(&q) {
        return Some(100);
    }
    if text.contains(&q) {
        return Some(60);
    }
    let q_chars: Vec<char> = q.chars().collect();
    let mut qi = 0usize;
    let mut run = 0i32;
    let mut best_run = 0i32;
    let mut score = 0i32;
    let mut first_hit: Option<usize> = None;
    let mut last_hit: usize = 0;

    for (idx, ch) in text.chars().enumerate() {
        if qi < q_chars.len() && ch == q_chars[qi] {
            if first_hit.is_none() {
                first_hit = Some(idx);
            }
            last_hit = idx;
            run += 1;
            best_run = best_run.max(run);
            score += 1 + if run > 1 { 2 * (run - 1) } else { 0 };
            qi += 1;
        } else {
            run = 0;
        }
    }
    if qi < q_chars.len() {
        return None;
    }
    if best_run == q_chars.len() as i32 {
        score += 12;
    }
    if let Some(first) = first_hit
        && last_hit.saturating_sub(first) + 1 == q_chars.len()
    {
        score += 8;
    }
    Some(score)
}

/// 数字千分位格式化（用于 Token 与上下文窗展示）。
pub fn format_number(n: u64) -> String {
    let raw = n.to_string();
    let mut out = String::with_capacity(raw.len() + raw.len() / 3);
    for (idx, ch) in raw.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

/// 紧凑 Token K/M 缩写展示。
pub fn format_compact_tokens(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

/// 按 Toast 类型返回自动关闭延时（Info/Success 较快收起，Warn/Error 略长以便辨识）。
pub fn toast_auto_dismiss_delay(kind: ToastKind) -> Duration {
    match kind {
        ToastKind::Info | ToastKind::Success => Duration::from_millis(3500),
        ToastKind::Warn | ToastKind::Error => Duration::from_millis(5500),
    }
}

/// 为当前活跃的右下角 Toast 维护一次性自动过期定时器；手动关闭后自动丢弃旧计时。
pub fn sync_toast_auto_dismiss<V: 'static>(
    timers: &mut BTreeMap<String, Task<()>>,
    toasts: &[Toast],
    cx: &mut gpui_kit::Context<V>,
    remove_timer: fn(&mut V, &str),
) {
    timers.retain(|id, _| toasts.iter().any(|t| &t.id == id));
    let Some(agent_store) = cx.try_global::<AgentStoreHandle>().map(|h| h.0.clone()) else {
        return;
    };
    for toast in toasts {
        if timers.contains_key(&toast.id) {
            continue;
        }
        let tid = toast.id.clone();
        let delay = toast_auto_dismiss_delay(toast.kind);
        let store = agent_store.clone();
        let weak = cx.weak_entity();
        let task = cx.spawn(async move |_, cx| {
            cx.background_executor().timer(delay).await;
            cx.update(|cx| {
                store.update(cx, |s, cx| {
                    let before = s.state.toasts.len();
                    s.state.toasts.retain(|item| item.id != tid);
                    if s.state.toasts.len() != before {
                        cx.notify();
                    }
                });
                if let Some(view) = weak.upgrade() {
                    view.update(cx, |v, _| remove_timer(v, &tid));
                }
            });
        });
        timers.insert(toast.id.clone(), task);
    }
}

/// 手动或快捷键关闭指定 ID 的全局轻提示并触发 UI 刷新。
pub fn dismiss_toast(id: &str, _window: &mut Window, cx: &mut App) {
    if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
        let target = id.to_string();
        h.0.update(cx, |store, cx| {
            store.state.toasts.retain(|t| t.id != target);
            cx.notify();
        });
    }
}

/// 渲染右下角非阻塞 Toast 通知栈。
pub fn toast_overlay<F>(toasts: &[Toast], on_dismiss: F, t: &ZhuyeTheme) -> AnyElement
where
    F: Fn(&str, &mut gpui_kit::Window, &mut App) + Clone + 'static,
{
    if toasts.is_empty() {
        return div().into_any_element();
    }
    let start = toasts.len().saturating_sub(4);
    div()
        .id("zhuye-toast-stack")
        .debug_selector(|| "zhuye-toast-stack".into())
        .absolute()
        .bottom(px(36.0))
        .right(px(16.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .w(px(320.0))
        .children(toasts[start..].iter().map(|toast| {
            let (icon, accent, bg) = match toast.kind {
                ToastKind::Success => (IconName::CircleCheck, t.ok, t.ok_bg),
                ToastKind::Warn => (IconName::TriangleAlert, t.warn, t.warn_bg),
                ToastKind::Error => (IconName::CircleX, t.danger, t.danger_bg),
                ToastKind::Info => (IconName::Info, t.accent, t.accent_bg),
            };
            let id = toast.id.clone();
            let card_id = SharedString::from(format!("toast-card-{}", toast.id));
            let card_dbg = card_id.clone();
            let dismiss_cb = on_dismiss.clone();
            let fill = t.fill;
            let fg_3 = t.fg_3;
            div()
                .id(card_id)
                .debug_selector(move || card_dbg.to_string())
                .flex()
                .items_start()
                .gap(px(8.0))
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(RADIUS_MD))
                .bg(t.surface_2)
                .border_1()
                .border_color(accent.opacity(0.45))
                .child(
                    div()
                        .p(px(2.0))
                        .rounded(px(RADIUS_XS))
                        .bg(bg)
                        .child(Icon::new(icon).size(px(14.0)).text_color(accent)),
                )
                .child(
                    div()
                        .flex_1()
                        .text_size(px(t.fs_sm))
                        .text_color(t.fg)
                        .child(toast.message.clone()),
                )
                .child(
                    div()
                        .id(gpui_kit::SharedString::from(format!(
                            "toast-close-{}",
                            toast.id
                        )))
                        .cursor_pointer()
                        .p(px(2.0))
                        .rounded(px(RADIUS_XS))
                        .hover(move |s| s.bg(fill))
                        .on_click(move |_, window, cx| dismiss_cb(&id, window, cx))
                        .child(Icon::new(IconName::Close).size(px(12.0)).text_color(fg_3)),
                )
        }))
        .into_any_element()
}

/// 超紧凑文字动作胶囊按钮（消息行复制/编辑/回溯等次要动作共用）。
pub fn mini_action_chip<F>(
    id: impl Into<String>,
    label: impl Into<String>,
    t: &ZhuyeTheme,
    on_click: F,
) -> gpui_kit::Stateful<gpui_kit::Div>
where
    F: Fn(&mut Window, &mut App) + 'static,
{
    let hover = t.fill;
    div()
        .id(gpui_kit::SharedString::from(id.into()))
        .px(px(6.0))
        .py(px(2.0))
        .rounded(px(RADIUS_XS))
        .bg(t.bg.opacity(0.0))
        .text_size(px(t.fs_xs))
        .text_color(t.fg_3)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(label.into())
}
