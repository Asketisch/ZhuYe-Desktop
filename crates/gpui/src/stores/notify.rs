//! Agent 通知门控、消息截断与 Dock 徽标联动（对齐 `src/utils/notify.ts`）。

use std::time::{Duration, Instant};

use gpui_kit::App;

use crate::i18n::{Locale, t};
use crate::os::{dock::set_dock_badge, send_system_notification};
use crate::stores::preferences::NotifyOptions;
use crate::stores::types::AgentState;

const NOTIFY_THROTTLE: Duration = Duration::from_millis(1_500);
pub const MAX_BODY_CHARS: usize = 200;

/// 纯通知门控判定输入快照。
pub struct NotifyGateInput {
    pub focused: bool,
    pub duration_ms: Option<u64>,
    pub last_notified_at: Option<Instant>,
    pub now: Instant,
}

/// 回合结束是否弹出系统通知（门控顺序：总开关 → 时长阈值 → 失焦 → 1.5s 节流）。
pub fn should_notify_turn_complete(input: &NotifyGateInput, opts: &NotifyOptions) -> bool {
    if !opts.system {
        return false;
    }
    let Some(dur) = input.duration_ms else {
        return false;
    };
    if opts.min_duration_ms > 0 && dur < opts.min_duration_ms {
        return false;
    }
    if opts.only_unfocused && input.focused {
        return false;
    }
    if let Some(last) = input.last_notified_at
        && input.now.duration_since(last) < NOTIFY_THROTTLE
    {
        return false;
    }
    true
}

/// 通知正文安全截断至 200 个字符并附带省略号。
pub fn truncate_notification_body(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= MAX_BODY_CHARS {
        return trimmed.to_string();
    }
    let prefix: String = trimmed.chars().take(MAX_BODY_CHARS - 1).collect();
    format!("{prefix}…")
}

/// 计算当前活跃状态中的待审批/交互总数。
pub fn active_pending_interaction_count(state: &AgentState, background_pending: usize) -> usize {
    state.pending_interaction_count() + background_pending
}

/// 同步更新 macOS Dock 徽标计数。
/// 仅当 Dock 角标实际展示数值发生变化时才触发平台原生 Objective-C/系统调用。
pub fn sync_dock_badge(opts: &NotifyOptions, pending_count: usize) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static LAST_BADGE: AtomicUsize = AtomicUsize::new(usize::MAX);
    let desired = if opts.dock_badge { pending_count } else { 0 };
    if LAST_BADGE.swap(desired, Ordering::AcqRel) == desired {
        return;
    }
    if desired == 0 {
        set_dock_badge(None);
    } else {
        let label = desired.to_string();
        set_dock_badge(Some(&label));
    }
}

/// 当有新挂起审批/提问等需要用户介入且窗口不在焦点时发一条系统提醒。
pub fn notify_pending_attention(
    tag: &str,
    locale: Locale,
    opts: &NotifyOptions,
    focused: bool,
    cx: &mut App,
) {
    if !opts.system || !opts.notify_approval {
        return;
    }
    if opts.only_unfocused && focused {
        return;
    }
    let title = t("notifications.attentionTitle", locale);
    let body = t("notifications.attentionBody", locale);
    send_system_notification(tag, &title, &body, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turn_complete_gate_checks_duration_focus_and_throttle() {
        let now = Instant::now();
        let opts = NotifyOptions {
            system: true,
            only_unfocused: true,
            min_duration_ms: 60_000,
            ..NotifyOptions::default()
        };
        let too_fast = NotifyGateInput {
            focused: false,
            duration_ms: Some(1_000),
            last_notified_at: None,
            now,
        };
        assert!(!should_notify_turn_complete(&too_fast, &opts));

        let focused = NotifyGateInput {
            focused: true,
            duration_ms: Some(90_000),
            last_notified_at: None,
            now,
        };
        assert!(!should_notify_turn_complete(&focused, &opts));

        let valid = NotifyGateInput {
            focused: false,
            duration_ms: Some(90_000),
            last_notified_at: None,
            now,
        };
        assert!(should_notify_turn_complete(&valid, &opts));
    }
}
