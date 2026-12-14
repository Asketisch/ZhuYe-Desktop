//! 事件驱动的 CEF 外部消息泵调度器（替代固定 4ms 忙等轮询）。
//!
//! 结合 `BrowserProcessHandler::on_schedule_message_pump_work` 与 IPC 命令接收线程唤醒信号，
//! 做到有工作时 0ms 零延迟唤醒，无渲染与交互时让线程进入 `Condvar` 休眠省电。

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct PumpState {
    deadline: Option<Instant>,
    closed: bool,
}

/// 跨线程安全的 CEF 消息泵唤醒调度器。
#[derive(Clone, Default)]
pub struct PumpScheduler {
    inner: Arc<(Mutex<PumpState>, Condvar)>,
}

impl PumpScheduler {
    /// 构造默认空闲状态的事件驱动消息泵调度器。
    pub fn new() -> Self {
        Self::default()
    }

    /// 立即唤醒主线程（`delay_ms = 0`），用于入站 IPC 命令或关闭信号。
    pub fn wake_now(&self) {
        self.schedule(0);
    }

    /// 按 CEF `on_schedule_message_pump_work(delay_ms)` 语义安排下一次泵执行时刻。
    pub fn schedule(&self, delay_ms: i64) {
        let clamped_ms = delay_ms.clamp(0, 250) as u64;
        let target = Instant::now() + Duration::from_millis(clamped_ms);
        let (lock, cv) = &*self.inner;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        st.deadline = Some(match st.deadline {
            Some(prev) => prev.min(target),
            None => target,
        });
        cv.notify_all();
    }

    /// 通知循环停止并唤醒所有等待者。
    pub fn close(&self) {
        let (lock, cv) = &*self.inner;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        st.closed = true;
        cv.notify_all();
    }

    /// 阻塞等待直到已调度时刻到期、收到 `wake_now` 或超出 `max_idle`。
    pub fn wait_next(&self, max_idle: Duration) {
        let (lock, cv) = &*self.inner;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        if st.closed {
            return;
        }
        let now = Instant::now();
        let wait_dur = match st.deadline {
            Some(d) if d <= now => {
                st.deadline = None;
                return;
            }
            Some(d) => d.saturating_duration_since(now).min(max_idle),
            None => max_idle,
        };
        let (mut st, _) = cv
            .wait_timeout(st, wait_dur)
            .unwrap_or_else(|e| e.into_inner());
        let after = Instant::now();
        if let Some(d) = st.deadline
            && d <= after
        {
            st.deadline = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::PumpScheduler;

    #[test]
    fn wake_now_interrupts_long_idle_immediately() {
        let pump = PumpScheduler::new();
        let p2 = pump.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(12));
            p2.wake_now();
        });
        let started = Instant::now();
        pump.wait_next(Duration::from_millis(500));
        assert!(started.elapsed() < Duration::from_millis(150));
    }

    #[test]
    fn deadline_already_due_does_not_sleep() {
        let pump = PumpScheduler::new();
        pump.wake_now();
        let started = Instant::now();
        pump.wait_next(Duration::from_millis(200));
        assert!(started.elapsed() < Duration::from_millis(25));
    }
}
