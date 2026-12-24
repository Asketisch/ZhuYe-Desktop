//! 桌面端统一动效原语层（灵感源自 Anime.js 物理缓动与 affectUI 开源动效组件）。
//!
//! 设计红线：
//! - 所有持续动效限制 ≤ 24 FPS，并与 `Animation::repeat_synced()` 全局时钟对齐；
//! - 一次性数值插值复用 `gpui_kit::base::spring`，静止后自动停帧（0 FPS）；
//! - 全部色彩严格消费 `ZhuyeTheme` 语义令牌，禁止硬编码十六进制色值。

pub mod number_ticker;
pub mod shimmer;
pub mod thinking_loader;

#[cfg(all(test, feature = "test-support"))]
mod motion_tests;

pub use number_ticker::{
    format_ticker_int, format_ticker_ms, format_ticker_tokens, spring_number_value,
};
pub use shimmer::{diff_ratio_bar, skeleton_block};
pub use thinking_loader::{pixel_twinkle_mark, thinking_loader_spinner, thinking_phase_label};

/// affectUI 风格默认减速曲线（近似 `cubic-bezier(0.22, 1, 0.36, 1)`）。
#[inline]
pub fn ease_out_quart(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    1.0 - (1.0 - x).powi(4)
}

/// 轻快回弹曲线（近似 `cubic-bezier(0.34, 1.56, 0.64, 1)`，仅限小徽章 / 选中态弹入）。
#[inline]
pub fn ease_spring_pop(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    const C1: f32 = 1.70158;
    const C3: f32 = C1 + 1.0;
    1.0 + C3 * (x - 1.0).powi(3) + C1 * (x - 1.0).powi(2)
}

/// 错峰入场延迟（毫秒），限制上限避免长列表尾部等待过久。
#[inline]
pub fn stagger_delay_ms(index: usize, step_ms: u64, max_ms: u64) -> u64 {
    (index as u64).saturating_mul(step_ms).min(max_ms)
}

/// 将耗时毫秒格式化为简洁秒表文案（`< 10s` 保留 1 位小数，`>= 10s` 取整秒）。
pub fn format_elapsed_secs(elapsed_ms: u64) -> String {
    if elapsed_ms < 10_000 {
        format!("{:.1}s", elapsed_ms as f64 / 1000.0)
    } else {
        format!("{}s", elapsed_ms / 1000)
    }
}

/// 计算 3×3 像素矩阵单元格 `(row, col)` 在相位 `phase ∈ [0, 1)` 下的亮度权重 `[0.22, 1.0]`。
/// 对角波纹脉冲用于复刻 affectUI 标志性 Agent 工作徽记。
#[inline]
pub fn twinkle_cell_alpha(row: usize, col: usize, phase: f32) -> f32 {
    let diag = (row + col) as f32 / 4.0;
    let wave = ((phase - diag * 0.55) * std::f32::consts::TAU).sin() * 0.5 + 0.5;
    0.22 + 0.78 * wave
}
