//! 会话扇出序号跟踪与缺口重放防抖（对齐 `src/stores/agent/eventGap.ts`）。

use zhuye_protocol::Event;

/// 单会话事件序号追踪器。
#[derive(Debug, Default)]
pub struct SessionSeqTracker {
    last_session_seq: u64,
    resync_pending: bool,
}

impl SessionSeqTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// 消费一条事件；当 `seq > 0` 且检测到严格递增断裂（`seq > last + 1`）时返回 `true`。
    pub fn observe(&mut self, event: &Event) -> bool {
        if event.seq == 0 {
            return false;
        }
        // 修复原因/依据：后端重绑/重启后会话序号会从 1 重新递增，若不重置水位将导致后续长时间漏检缺口。
        if self.last_session_seq > 1 && event.seq == 1 {
            self.last_session_seq = 1;
            self.resync_pending = false;
            return false;
        }
        let gap = self.last_session_seq > 0 && event.seq > self.last_session_seq + 1;
        if event.seq > self.last_session_seq {
            self.last_session_seq = event.seq;
        }
        if gap && !self.resync_pending {
            self.resync_pending = true;
            return true;
        }
        false
    }

    /// 显式标记一次来自 `Lagged` 通道的强制重同步。
    pub fn mark_lagged_resync(&mut self) -> bool {
        if self.resync_pending {
            return false;
        }
        self.resync_pending = true;
        true
    }

    /// 重放完成后清除在飞标志。
    pub fn complete_resync(&mut self) {
        self.resync_pending = false;
    }

    /// 切换或新建会话时清空序号水位。
    pub fn reset(&mut self) {
        self.last_session_seq = 0;
        self.resync_pending = false;
    }
}

#[cfg(test)]
mod tests {
    use super::SessionSeqTracker;
    use zhuye_protocol::{Event, EventMsg};

    #[test]
    fn tracker_ignores_zero_and_detects_strict_gaps() {
        let mut tracker = SessionSeqTracker::new();
        assert!(!tracker.observe(&Event::new("s", EventMsg::ShutdownComplete)));
        assert!(!tracker.observe(&Event::new("s", EventMsg::ShutdownComplete).with_seq(1)));
        assert!(!tracker.observe(&Event::new("s", EventMsg::ShutdownComplete).with_seq(2)));
        assert!(tracker.observe(&Event::new("s", EventMsg::ShutdownComplete).with_seq(5)));
        // 在飞窗口内重复缺口应去重折叠。
        assert!(!tracker.observe(&Event::new("s", EventMsg::ShutdownComplete).with_seq(9)));
        tracker.complete_resync();
        tracker.reset();
        assert!(!tracker.observe(&Event::new("s", EventMsg::ShutdownComplete).with_seq(1)));
    }
}
