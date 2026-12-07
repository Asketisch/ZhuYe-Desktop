//! 对话消息流智能吸底状态机（默认跟随新消息到底部；用户主动上滑让位，滑回底部或切会话/发新消息时恢复）。

use gpui_kit::{Pixels, px};

use crate::stores::types::{Turn, TurnItem};

/// 滚轮向下接近底部时恢复自动贴底的像素阈值。
const NEAR_BOTTOM_REENGAGE_PX: f32 = 8.0;
/// 判断是否处于最底部 / 触发显示回到底部按钮的容差（px）。
const AT_BOTTOM_TOLERANCE_PX: f32 = 4.0;
/// 判定用户通过滚轮或拖拽滚动条发生有效位移的最小像素阈值。
const USER_MOVE_EPSILON_PX: f32 = 0.25;

/// 纯逻辑吸底状态机（供 `MessageListView` 与单元测试复用）。
#[derive(Debug, Clone)]
pub struct MessageScrollFollower {
    follow_bottom: bool,
    pending_snap: bool,
    last_session_key: Option<String>,
    last_turn_count: usize,
    last_head_turn_id: Option<String>,
    last_offset_y: Option<Pixels>,
    last_max_offset_y: Option<Pixels>,
}

impl Default for MessageScrollFollower {
    fn default() -> Self {
        Self {
            follow_bottom: true,
            pending_snap: true,
            last_session_key: None,
            last_turn_count: 0,
            last_head_turn_id: None,
            last_offset_y: None,
            last_max_offset_y: None,
        }
    }
}

impl MessageScrollFollower {
    /// 外部强制恢复贴底跟随（如切换会话、用户发送新消息或点击「回到底部」）。
    pub fn snap_to_bottom(&mut self) {
        self.follow_bottom = true;
        self.pending_snap = true;
        // 清理上一次偏移基线，避免重设贴底前的一次渲染把跳回前的旧偏移误判成用户上拖
        self.last_offset_y = None;
        self.last_max_offset_y = None;
    }

    /// 返回当前是否处于自动吸底跟随状态。
    pub fn is_following(&self) -> bool {
        self.follow_bottom
    }

    /// 返回当前是否应在输入框上方显示「回到底部」悬浮按钮。
    pub fn should_show_scroll_to_bottom(&self, offset_y: Pixels, max_offset_y: Pixels) -> bool {
        max_offset_y > px(0.0)
            && !self.follow_bottom
            && offset_y > -max_offset_y + px(AT_BOTTOM_TOLERANCE_PX)
    }

    /// 记录一次 `scroll_to_bottom()` 调用之后的真实偏移基线，便于下一帧识别滚动条上拖。
    pub fn note_snapped(&mut self, offset_y: Pixels, max_offset_y: Pixels) {
        if max_offset_y > px(0.0) && offset_y <= -max_offset_y + px(AT_BOTTOM_TOLERANCE_PX) {
            self.pending_snap = false;
        }
        self.last_offset_y = Some(offset_y);
        self.last_max_offset_y = Some(max_offset_y);
    }

    /// 同步会话标识与回合列表变化，在换会话、清空回退或用户发出新回合时恢复贴底；
    /// `/goal` 续跑、后台唤醒等内部自动回合到达时绝不抢夺用户向上阅读视口。
    pub fn sync_context(&mut self, session_key: Option<String>, turns: &[Turn]) {
        let head_id = turns.first().map(|t| t.id.clone());
        let len = turns.len();

        let session_changed = session_key != self.last_session_key;
        let truncated_or_switched = (turns.is_empty() && self.last_turn_count > 0)
            || len < self.last_turn_count
            || (self.last_head_turn_id.is_some() && head_id != self.last_head_turn_id);
        let new_user_turn = len > self.last_turn_count
            && turns[self.last_turn_count..]
                .iter()
                .any(is_user_originated_turn);

        if session_changed || truncated_or_switched || new_user_turn {
            self.snap_to_bottom();
        }
        self.last_session_key = session_key;
        self.last_turn_count = len;
        self.last_head_turn_id = head_id;
    }

    /// 在渲染前校验滚动画布当前偏移与最大偏移，返回本帧是否应当执行 `scroll_to_bottom`。
    pub fn sync_offsets(&mut self, offset_y: Pixels, max_offset_y: Pixels) -> bool {
        if max_offset_y <= px(0.0) {
            self.follow_bottom = true;
            self.pending_snap = false;
            self.last_offset_y = Some(offset_y);
            self.last_max_offset_y = Some(max_offset_y);
            return true;
        }

        let at_bottom = offset_y <= -max_offset_y + px(AT_BOTTOM_TOLERANCE_PX);
        let moved_up_by_user =
            self.last_offset_y
                .zip(self.last_max_offset_y)
                .is_some_and(|(prev_y, prev_max)| {
                    // 当最大可滚动高度未显著收缩时，偏移向 0 方向上移必然来自用户滚轮或拖拽滚动条
                    offset_y > prev_y + px(USER_MOVE_EPSILON_PX)
                        && max_offset_y >= prev_max - px(USER_MOVE_EPSILON_PX)
                });
        let moved_down_by_user = self
            .last_offset_y
            .is_some_and(|prev_y| offset_y < prev_y - px(USER_MOVE_EPSILON_PX));

        if moved_up_by_user {
            self.follow_bottom = false;
            self.pending_snap = false;
        } else if self.pending_snap {
            if at_bottom {
                self.pending_snap = false;
            }
        } else if !self.follow_bottom && moved_down_by_user && at_bottom {
            // 用户主动向下滚动/拖拽回到最底部时恢复自动贴底
            self.follow_bottom = true;
        }

        self.last_offset_y = Some(offset_y);
        self.last_max_offset_y = Some(max_offset_y);
        self.follow_bottom
    }

    /// 响应鼠标滚轮/触控板滑动：任何垂直主导的向上滑动立刻停止吸底，向下滑到底部附近恢复吸底。
    pub fn on_wheel(
        &mut self,
        delta_x: Pixels,
        delta_y: Pixels,
        offset_y: Pixels,
        max_offset_y: Pixels,
    ) {
        if max_offset_y <= px(0.0) || delta_y == px(0.0) || delta_x.abs() > delta_y.abs() {
            return;
        }
        if delta_y > px(0.0) {
            // 去除死区：哪怕触控板起步微幅上滑也立即让位，不与 4px 贴底阈值互相拉扯
            self.follow_bottom = false;
            self.pending_snap = false;
        } else {
            let next_y = (offset_y + delta_y).clamp(-max_offset_y, px(0.0));
            if next_y <= -max_offset_y + px(NEAR_BOTTOM_REENGAGE_PX) {
                self.snap_to_bottom();
            }
        }
    }
}

/// 判定回合是否属于用户主动发起（排除 `/goal` 自动续跑、后台任务唤醒与定时任务等内部回合）。
fn is_user_originated_turn(turn: &Turn) -> bool {
    let is_internal_id = turn.id.starts_with("goal-cont-")
        || turn.id.starts_with("bg-wake-")
        || turn.id.starts_with("scheduled-task-");
    if is_internal_id {
        return false;
    }
    turn.items.iter().any(|it| {
        matches!(
            it,
            TurnItem::UserText { .. } | TurnItem::UserAttachments { .. }
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stores::types::TurnRunStatus;

    fn turn(id: &str, user: bool) -> Turn {
        Turn {
            id: id.into(),
            rollout_id: None,
            items: if user {
                vec![TurnItem::UserText {
                    text: "hello".into(),
                }]
            } else {
                vec![]
            },
            status: TurnRunStatus::Streaming,
            tokens: None,
            duration_ms: None,
            completed_at: None,
            complete_status: None,
        }
    }

    #[test]
    fn wheel_up_disengages_and_wheel_to_bottom_reengages() {
        let mut f = MessageScrollFollower::default();
        let ts = vec![turn("t1", true)];
        f.sync_context(Some("s1".into()), &ts);
        assert!(f.sync_offsets(px(-800.0), px(800.0)));

        // 用户上滑仅 2px 即立刻让位，不被吸回底部
        f.on_wheel(px(0.0), px(2.0), px(-800.0), px(800.0));
        assert!(!f.is_following());
        assert!(!f.sync_offsets(px(-798.0), px(800.0)));

        // Agent 继续流式增长，仍保持在用户阅读位置不自动拉到底部
        assert!(!f.sync_offsets(px(-798.0), px(950.0)));

        // 用户下滑回到底部附近恢复自动吸底
        f.on_wheel(px(0.0), px(-200.0), px(-780.0), px(950.0));
        assert!(f.is_following());
        assert!(f.sync_offsets(px(-780.0), px(950.0)));
    }

    #[test]
    fn switching_session_or_new_user_turn_resumes_following() {
        let mut f = MessageScrollFollower::default();
        let t1 = vec![turn("t1", true)];
        f.sync_context(Some("s1".into()), &t1);
        f.sync_offsets(px(-500.0), px(500.0));
        f.on_wheel(px(0.0), px(10.0), px(-500.0), px(500.0));
        assert!(!f.is_following());

        // 用户发送新回合恢复贴底（且在下一帧绘制完成前不被旧偏移打断）
        let t2 = vec![turn("t1", true), turn("t2", true)];
        f.sync_context(Some("s1".into()), &t2);
        assert!(f.is_following());
        assert!(f.sync_offsets(px(-100.0), px(500.0)));
    }

    #[test]
    fn micro_trackpad_scroll_up_and_scrollbar_drag_stay_disengaged() {
        let mut f = MessageScrollFollower::default();
        let t1 = vec![turn("t1", true)];
        f.sync_context(Some("s1".into()), &t1);
        assert!(f.sync_offsets(px(-800.0), px(800.0)));
        f.note_snapped(px(-800.0), px(800.0));

        // 1) 触控板微幅上滑 0.2px（原 0.5px 死区会漏掉并拉回底部），必须立刻断开且不吸附回 -800
        f.on_wheel(px(0.0), px(0.2), px(-800.0), px(800.0));
        assert!(!f.is_following());
        assert!(!f.sync_offsets(px(-799.8), px(800.0)));
        // 哪怕停在离底 0.2px 处也不得因接近底部而被自动拉回
        assert!(!f.is_following());
        assert!(!f.should_show_scroll_to_bottom(px(-799.8), px(800.0)));

        // 内容继续增高后，当前位置相对新底部超过阈值，按钮显示但仍保持不贴底
        assert!(!f.sync_offsets(px(-799.8), px(850.0)));
        assert!(f.should_show_scroll_to_bottom(px(-799.8), px(850.0)));

        // 2) 恢复贴底后，即使未触发 wheel 事件（模拟拖拽滚动条上移），sync_offsets 也必须立即断开跟随
        f.snap_to_bottom();
        assert!(f.sync_offsets(px(-850.0), px(850.0)));
        f.note_snapped(px(-850.0), px(850.0));
        assert!(!f.sync_offsets(px(-845.0), px(850.0)));
        assert!(!f.is_following());
        assert!(f.should_show_scroll_to_bottom(px(-845.0), px(850.0)));
    }

    #[test]
    fn streaming_growth_keeps_following_while_goal_cont_turn_does_not_steal_scroll() {
        let mut f = MessageScrollFollower::default();
        let t1 = vec![turn("t1", true)];
        f.sync_context(Some("s1".into()), &t1);
        assert!(f.sync_offsets(px(-500.0), px(500.0)));
        f.note_snapped(px(-500.0), px(500.0));

        // 1) 自动贴底期间内容瞬间撑高（offset_y 暂留旧底 -500），不能误断开自动跟随
        assert!(f.sync_offsets(px(-500.0), px(620.0)));
        assert!(f.is_following());
        f.note_snapped(px(-620.0), px(620.0));

        // 2) 用户向上滚动查看，期间追加 `/goal` 续跑回合与后台唤醒回合，不得重新拉回底部
        f.on_wheel(px(0.0), px(120.0), px(-620.0), px(620.0));
        assert!(!f.is_following());
        assert!(!f.sync_offsets(px(-500.0), px(620.0)));
        assert!(f.should_show_scroll_to_bottom(px(-500.0), px(620.0)));

        let mut goal_turn = turn("goal-cont-1", false);
        goal_turn.items.push(TurnItem::SystemNote {
            text: "Goal 校验未通过，自动进入下一轮继续执行".into(),
        });
        // 即便旧回放极端情况误包含其它项，goal-cont-* 前缀也不得抢夺滚动
        let mut bg_turn = turn("bg-wake-1", true);
        bg_turn.id = "bg-wake-1".into();
        f.sync_context(Some("s1".into()), &[turn("t1", true), goal_turn, bg_turn]);
        assert!(!f.is_following());
        assert!(!f.sync_offsets(px(-500.0), px(740.0)));
    }
}
