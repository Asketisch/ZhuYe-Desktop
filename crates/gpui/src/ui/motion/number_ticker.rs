//! 数值阻尼滚动（Number Ticker）辅助：复用 `gpui_kit::base::spring` 实现静止归零功耗。

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, SharedString, Window};

/// 通过 GPUI 内建弹簧策略平滑逼近目标浮点值（静止时自动停帧，0 FPS）。
#[inline]
pub fn spring_number_value(
    id: impl Into<SharedString>,
    target: f32,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    let policy = cx.theme().motion_tokens().spring_control;
    gpui_kit::base::spring(id.into(), target, policy, window, cx)
}

/// 格式化带千分位分隔符的整数（等宽数字显示避免滚动抖动）。
pub fn format_ticker_int(value: u64) -> String {
    let s = value.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(bytes.len() + bytes.len() / 3);
    for (i, ch) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(*ch as char);
    }
    out
}

/// 格式化紧凑 Token 计数（`< 1000` 显示精确值，否则显示 `K` / `M`）。
pub fn format_ticker_tokens(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        format!("{:.2}M", tokens as f64 / 1_000_000.0)
    } else if tokens >= 1_000 {
        format!("{:.1}K", tokens as f64 / 1_000.0)
    } else {
        tokens.to_string()
    }
}

/// 格式化耗时毫秒值（`< 1000ms` 显示 `ms`，否则显示 `s`）。
pub fn format_ticker_ms(ms: u64) -> String {
    if ms < 1_000 {
        format!("{ms}ms")
    } else {
        format!("{:.2}s", ms as f64 / 1000.0)
    }
}
