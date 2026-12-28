//! Composer 右下角运行控制按钮（停止回合 ↔ 播放继续未完成的 Goal）。
//!
//! 拆为独立子模块以守住 `composer_bar.rs` ≤ 500 行预算。

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::IconName;
use gpui_kit::{AnyElement, App, IntoElement as _, StatefulInteractiveElement as _};
use zhuye_protocol::GoalState;

use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::stores::queue::{
    select_has_auto_wake_background_task, select_has_recoverable_unfinished_goal,
    select_is_goal_blocking_queue, select_is_turn_running,
};
use crate::theme::tokens::ZhuyeTheme;
use crate::ui::conversation::chat_goal::{trigger_continue_mounted_goal, trigger_resume_goal};
use crate::ui::primitives::{icon_btn_tip, tr};

/// 输入栏停止槽位对应的当前状态动作。
#[derive(Debug, Clone)]
pub(super) enum ComposerRunControl {
    Hidden,
    Stop,
    ResumeMountedGoal,
    ResumeRecoverableGoal(GoalState),
}

/// 基于当前会话状态与 Goal 快照推导停止/播放按钮态。
///
/// - 回合运行中或 `awaiting_continuation`（`goal-cont-*` / `bg-wake-*` 启动瞬间）维持 `Stop`，防图标闪变；
/// - 存在未完成可恢复断点时展示播放按钮，点击恢复并继续 Goal；
/// - 已挂载 Goal 但空闲（如瞬态错误中止、点「仅恢复目标」、`/goals` 启动未发首轮）且未在等后台命令时同样展示播放按钮。
pub(super) fn resolve_composer_run_control(
    store: &crate::stores::AgentStore,
    live_goal_snapshot: Option<&GoalState>,
) -> ComposerRunControl {
    let st = store.state();
    if select_is_turn_running(st) || st.awaiting_continuation() {
        return ComposerRunControl::Stop;
    }
    let has_auto_wake_bg = select_has_auto_wake_background_task(st);
    let snap = live_goal_snapshot.or_else(|| store.goal_snapshot());
    if !select_is_goal_blocking_queue(st, snap) && select_has_recoverable_unfinished_goal(st) {
        if let Some(rec) = st.recoverable_goal() {
            return ComposerRunControl::ResumeRecoverableGoal(rec.state.clone());
        }
    }
    if select_is_goal_blocking_queue(st, snap) && !has_auto_wake_bg {
        return ComposerRunControl::ResumeMountedGoal;
    }
    ComposerRunControl::Hidden
}

/// 渲染停止按钮或播放继续 Goal 按钮。
pub(super) fn render_composer_run_control(
    control: ComposerRunControl,
    t: &ZhuyeTheme,
    cx: &App,
) -> Option<AnyElement> {
    match control {
        ComposerRunControl::Hidden => None,
        ComposerRunControl::Stop => Some(
            icon_btn_tip(
                "comp-stop",
                IconName::Square,
                true,
                tr("composer.stop", cx),
                t,
            )
            .on_click(|_, _, cx| {
                if let (Some(host), Some(h)) = (
                    cx.try_global::<HostRuntime>().cloned(),
                    cx.try_global::<AgentStoreHandle>().cloned(),
                ) {
                    h.0.update(cx, |s, cx| {
                        s.interrupt(None, host.agent.clone());
                        cx.notify();
                    });
                }
            })
            .into_any_element(),
        ),
        ComposerRunControl::ResumeMountedGoal => Some(
            icon_btn_tip(
                "comp-resume-goal",
                AssetIconName::Play,
                true,
                tr("composer.resumeGoal", cx),
                t,
            )
            .on_click(|_, _, cx| trigger_continue_mounted_goal(cx))
            .into_any_element(),
        ),
        ComposerRunControl::ResumeRecoverableGoal(state) => Some(
            icon_btn_tip(
                "comp-resume-goal",
                AssetIconName::Play,
                true,
                tr("composer.resumeGoal", cx),
                t,
            )
            .on_click(move |_, _, cx| trigger_resume_goal(state.clone(), true, cx))
            .into_any_element(),
        ),
    }
}
