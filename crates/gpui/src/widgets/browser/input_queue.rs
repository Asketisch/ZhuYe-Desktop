//! 浏览器有界顺序输入派遣队列：合并连续移动与同修饰键滚轮事件并复用单一 Tokio 派发协程。

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::App;
use parking_lot::Mutex;
use tokio::sync::Notify;
use zhuye_desktop_host::services::browser::{self, BrowserInputEvent};

use crate::app::HostRuntime;

const MAX_BROWSER_INPUT_QUEUE: usize = 128;

/// 有界顺序输入派遣队列：原位合并连续 `MouseMove` 尾帧与同修饰键 `MouseWheel` 滚动增量。
#[derive(Clone)]
pub(super) struct BrowserInputQueue {
    inner: Arc<BrowserInputQueueInner>,
    _lifetime: Arc<WorkerLifetimeGuard>,
}

impl Default for BrowserInputQueue {
    fn default() -> Self {
        let inner = Arc::new(BrowserInputQueueInner::default());
        let lifetime = Arc::new(WorkerLifetimeGuard {
            inner: Some(Arc::clone(&inner)),
        });
        Self {
            inner,
            _lifetime: lifetime,
        }
    }
}

#[derive(Default)]
struct BrowserInputQueueInner {
    queue: Mutex<VecDeque<BrowserInputEvent>>,
    notify: Notify,
    worker_started: AtomicBool,
    closed: AtomicBool,
}

struct WorkerLifetimeGuard {
    inner: Option<Arc<BrowserInputQueueInner>>,
}

impl Drop for WorkerLifetimeGuard {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.take() {
            inner.closed.store(true, Ordering::Release);
            inner.notify.notify_one();
        }
    }
}

impl BrowserInputQueue {
    /// 入队有界输入并原位合并连续 `MouseMove` 尾帧及同修饰键 `MouseWheel` 滚动增量。
    pub(super) fn coalesce_push(queue: &mut VecDeque<BrowserInputEvent>, event: BrowserInputEvent) {
        match event {
            BrowserInputEvent::MouseMove { .. } => {
                if let Some(last @ BrowserInputEvent::MouseMove { .. }) = queue.back_mut() {
                    *last = event;
                    return;
                }
            }
            BrowserInputEvent::MouseWheel {
                x,
                y,
                delta_x,
                delta_y,
                modifiers,
            } => {
                if let Some(BrowserInputEvent::MouseWheel {
                    x: px,
                    y: py,
                    delta_x: pdx,
                    delta_y: pdy,
                    modifiers: pmods,
                }) = queue.back_mut()
                    && *pmods == modifiers
                {
                    *px = x;
                    *py = y;
                    *pdx += delta_x;
                    *pdy += delta_y;
                    return;
                }
            }
            _ => {}
        }
        if queue.len() >= MAX_BROWSER_INPUT_QUEUE {
            if let Some(pos) = queue
                .iter()
                .position(|ev| matches!(ev, BrowserInputEvent::MouseMove { .. }))
            {
                let _ = queue.remove(pos);
            } else {
                return;
            }
        }
        queue.push_back(event);
    }

    pub(super) fn enqueue(&self, event: BrowserInputEvent, cx: &App) {
        let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        {
            let mut q = self.inner.queue.lock();
            Self::coalesce_push(&mut q, event);
        }
        if !self.inner.worker_started.swap(true, Ordering::AcqRel) {
            let inner = Arc::clone(&self.inner);
            let agent = rt.agent.clone();
            rt.spawn(async move {
                loop {
                    let next = inner.queue.lock().pop_front();
                    if let Some(ev) = next {
                        let _ = browser::dispatch_input(&agent, ev).await;
                    } else if inner.closed.load(Ordering::Acquire) {
                        // 修复原因/依据：所有队列持有者释放后退出 worker，防止泄漏后台任务与 MinimalAgent。
                        break;
                    } else {
                        inner.notify.notified().await;
                    }
                }
            });
        }
        self.inner.notify.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use zhuye_desktop_host::services::browser::BrowserInputEvent;

    use super::BrowserInputQueue;

    #[test]
    fn wheel_events_coalesce_delta_within_same_modifiers() {
        let mut q = VecDeque::new();
        for i in 1..=3 {
            BrowserInputQueue::coalesce_push(
                &mut q,
                BrowserInputEvent::MouseWheel {
                    x: 0.1 * i as f64,
                    y: 0.5,
                    delta_x: 0.25,
                    delta_y: -1.5,
                    modifiers: 0,
                },
            );
        }
        BrowserInputQueue::coalesce_push(
            &mut q,
            BrowserInputEvent::MouseWheel {
                x: 0.4,
                y: 0.5,
                delta_x: 0.0,
                delta_y: -2.0,
                modifiers: 4,
            },
        );
        assert_eq!(q.len(), 2);
        match q.front().unwrap() {
            BrowserInputEvent::MouseWheel {
                x,
                delta_x,
                delta_y,
                modifiers,
                ..
            } => {
                assert!((*x - 0.3).abs() < 1e-6);
                assert!((*delta_x - 0.75).abs() < 1e-6);
                assert!((*delta_y + 4.5).abs() < 1e-6);
                assert_eq!(*modifiers, 0);
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }
}
