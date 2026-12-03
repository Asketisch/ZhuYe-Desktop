//! 对话消息流智能吸底状态机（默认跟随新消息到底部；用户主动上滑让位，滑回底部或切会话/发新消息时恢复）。

use gpui_kit::{Pixels, px};

use crate::stores::types::{Turn, TurnItem};

/// 滚轮向下接近底部时恢复自动贴底的像素阈值。
const NEAR_BOTTOM_PX: f32 = 24.0;

/// 纯逻辑吸底状态机（供 `MessageListView` 与单元测试复用）。
#[derive(Debug, Clone)]
pub struct MessageScrollFollower {
    follow_bottom: bool,
    pending_snap: bool,
    last_session_key: Option<String>,
    last_turn_count: usize,
    last_head_turn_id: Option<String>,
}

impl Default for MessageScrollFollower {
    fn default() -> Self {
        Self {
            follow_bottom: true,
            pending_snap: true,
            last_session_key: None,
            last_turn_count: 0,
            last_head_turn_id: None,
        }
    }
}

impl MessageScrollFollower {
    /// 外部强制恢复贴底跟随（如切换会话或用户发送新消息）。
    pub fn snap_to_bottom(&mut self) {
        self.follow_bottom = true;
        self.pending_snap = true;
    }

    /// 返回当前是否处于自动吸底跟随状态。
    pub fn is_following(&self) -> bool {
        self.follow_bottom
    }

    /// 同步会话标识与回合列表变化，在换会话、清空回退或用户发出新回合时恢复贴底。
    pub fn sync_context(&mut self, session_key: Option<String>, turns: &[Turn]) {
        let head_id = turns.first().map(|t| t.id.clone());
        let len = turns.len();

        let session_changed = session_key != self.last_session_key;
        let truncated_or_switched = turns.is_empty()
            || len < self.last_turn_count
            || (self.last_head_turn_id.is_some() && head_id != self.last_head_turn_id);
        let new_user_turn = len > self.last_turn_count
            && turns.last().is_some_and(|t| {
                t.items.iter().any(|it| {
                    matches!(
                        it,
                        TurnItem::UserText { .. } | TurnItem::UserAttachments { .. }
                    )
                })
            });

        if session_changed || truncated_or_switched || new_user_turn {
            self.snap_to_bottom();
        }
        self.last_session_key = session_key;
        self.last_turn_count = len;
        self.last_head_turn_id = head_id;
    }

    /// 在渲染前校验滚动画布当前偏移与最大偏移，返回本帧是否应当执行 `scroll_to_bottom`。
    pub fn sync_offsets(&mut self, offset_y: Pixels, max_offset_y: Pixels) -> bool {
        if max_offset_y > px(0.0) {
            let at_bottom = offset_y <= -max_offset_y + px(4.0);
            if self.pending_snap {
                if at_bottom {
                    self.pending_snap = false;
                }
            } else if !self.follow_bottom && offset_y <= -max_offset_y + px(1.0) {
                // 用户将滚动条拖至最底部时恢复跟随
                self.follow_bottom = true;
            } else if self.follow_bottom && !at_bottom {
                // 滚动条离底（未发生内容增长前的既定偏移离开底部）→ 让位给用户查看
                self.follow_bottom = false;
            }
        }
        self.follow_bottom
    }

    /// 响应鼠标滚轮/触控板滑动：上滑立刻停止吸底，下滑到达底部附近恢复吸底。
    pub fn on_wheel(
        &mut self,
        delta_x: Pixels,
        delta_y: Pixels,
        offset_y: Pixels,
        max_offset_y: Pixels,
    ) {
        if max_offset_y <= px(0.0) || delta_x.abs() > delta_y.abs() {
            return;
        }
        if delta_y > px(0.5) {
            self.follow_bottom = false;
            self.pending_snap = false;
        } else if delta_y < px(-0.5) {
            let next_y = (offset_y + delta_y).clamp(-max_offset_y, px(0.0));
            if next_y <= -max_offset_y + px(NEAR_BOTTOM_PX) {
                self.follow_bottom = true;
                self.pending_snap = true;
            }
        }
    }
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
}
