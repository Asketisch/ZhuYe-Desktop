//! Wave 3 多智能体编排视图族（Automation 中心 + 目标模式 Goals）。
//!
//! 覆盖 legacy `orchestration/{agents, tasks-board, squad, schedule, autopilot, collaboration, lanes, plan}` 与 Goal 控制页：
//! - `AutomationPageView`：六档统一编排台（Agents / Subagents / Tasks & Teams / Squad / Schedule & Autopilot / Discussion & Pipeline + Lanes 泳道监控）
//! - `GoalsPageView`：目标模式状态机看板与控制入口（`/goals`）

mod agents_defs;
mod agents_subagents;
pub mod agents_tab;
pub mod automation_page;
pub mod goals_page;
#[cfg(all(test, feature = "test-support"))]
mod goals_page_tests;
mod tasks_board;
mod tasks_squad;
pub mod tasks_tab;
mod workflows_collab;
mod workflows_schedule;
pub mod workflows_tab;

pub use automation_page::AutomationPageView;
pub use goals_page::GoalsPageView;

/// 将 `SystemTime` 或 epoch 毫秒格式化为紧凑时间标签。
pub(crate) fn fmt_epoch_ms(ms: u64) -> String {
    if ms == 0 {
        return "—".into();
    }
    let secs = (ms / 1_000) as i64;
    let nanos = ((ms % 1_000) * 1_000_000) as u32;
    chrono::DateTime::<chrono::Utc>::from_timestamp(secs, nanos)
        .map(|dt| {
            dt.with_timezone(&chrono::Local)
                .format("%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_else(|| ms.to_string())
}
