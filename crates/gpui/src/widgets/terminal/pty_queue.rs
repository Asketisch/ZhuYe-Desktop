//! 终端 PTY 有界输出缓冲队列：限制内存上限（4 MiB），满时丢弃最旧输出字节并计数，绝不丢弃 `Exit` 事件。

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use parking_lot::Mutex;
use tokio::sync::Notify;
use zhuye_desktop_host::services::pty::PtyEvent;

/// 单终端输出缓冲硬上限（4 MiB），避免高速输出压垮渲染端导致 OOM。
pub const MAX_PTY_BUFFER_BYTES: usize = 4 * 1024 * 1024;

#[derive(Default)]
struct QueueState {
    chunks: VecDeque<Vec<u8>>,
    buffered_bytes: usize,
    dropped_bytes: usize,
    exited: bool,
    closed: bool,
}

/// 生产端（PTY 读取线程/远端回调）写入句柄，克隆轻量。
pub struct PtyQueueSender {
    state: Arc<Mutex<QueueState>>,
    notify: Arc<Notify>,
    sender_count: Arc<AtomicUsize>,
    max_bytes: usize,
}

impl Clone for PtyQueueSender {
    fn clone(&self) -> Self {
        self.sender_count.fetch_add(1, Ordering::Relaxed);
        Self {
            state: Arc::clone(&self.state),
            notify: Arc::clone(&self.notify),
            sender_count: Arc::clone(&self.sender_count),
            max_bytes: self.max_bytes,
        }
    }
}

/// 消费端（GPUI 8ms 合帧泵）读取句柄。
pub struct PtyQueueReceiver {
    state: Arc<Mutex<QueueState>>,
    notify: Arc<Notify>,
}

/// 本次排空取出的批次快照。
#[derive(Debug, Default, PartialEq, Eq)]
pub struct PtyBatch {
    pub bytes: Vec<u8>,
    pub dropped_bytes: usize,
    pub exited: bool,
    pub closed: bool,
}

/// 创建一对有界 PTY 输出队列句柄。
pub fn pty_output_queue(max_bytes: usize) -> (PtyQueueSender, PtyQueueReceiver) {
    let state = Arc::new(Mutex::new(QueueState::default()));
    let notify = Arc::new(Notify::new());
    let sender_count = Arc::new(AtomicUsize::new(1));
    (
        PtyQueueSender {
            state: Arc::clone(&state),
            notify: Arc::clone(&notify),
            sender_count,
            max_bytes: max_bytes.max(1024),
        },
        PtyQueueReceiver { state, notify },
    )
}

impl PtyQueueSender {
    /// 非阻塞推入 PTY 事件；超过字节上限时丢弃最旧输出块并累计 `dropped_bytes`，`Exit` 永不丢弃。
    pub fn push(&self, event: PtyEvent) {
        let mut st = self.state.lock();
        if st.closed {
            return;
        }
        match event {
            PtyEvent::Output { data, .. } => {
                if data.is_empty() {
                    return;
                }
                if data.len() >= self.max_bytes {
                    // 单包超过上限时保留尾部最新字节，确保用户看到最新终端输出。
                    let keep_from = data.len() - self.max_bytes;
                    st.dropped_bytes = st
                        .dropped_bytes
                        .saturating_add(st.buffered_bytes + keep_from);
                    st.chunks.clear();
                    st.chunks.push_back(data[keep_from..].to_vec());
                    st.buffered_bytes = self.max_bytes;
                } else {
                    while st.buffered_bytes + data.len() > self.max_bytes {
                        let Some(old) = st.chunks.pop_front() else {
                            break;
                        };
                        st.buffered_bytes = st.buffered_bytes.saturating_sub(old.len());
                        st.dropped_bytes = st.dropped_bytes.saturating_add(old.len());
                    }
                    st.buffered_bytes = st.buffered_bytes.saturating_add(data.len());
                    st.chunks.push_back(data);
                }
            }
            PtyEvent::Exit { .. } => {
                st.exited = true;
            }
        }
        drop(st);
        self.notify.notify_one();
    }
}

impl Drop for PtyQueueSender {
    fn drop(&mut self) {
        // 最后一个生产端释放时标记关闭并唤醒消费端收敛退出（独立于接收端引用计数）。
        if self.sender_count.fetch_sub(1, Ordering::AcqRel) == 1 {
            let mut st = self.state.lock();
            st.closed = true;
            drop(st);
            self.notify.notify_one();
        }
    }
}

impl PtyQueueReceiver {
    /// 异步等待至少一条输出、退出信号或发送端关闭。
    pub async fn wait_ready(&self) {
        loop {
            let notified = self.notify.notified();
            {
                let st = self.state.lock();
                if st.buffered_bytes > 0 || st.dropped_bytes > 0 || st.exited || st.closed {
                    return;
                }
            }
            notified.await;
        }
    }

    /// 排空最多 `max_batch_bytes` 的待渲染输出以及丢弃计数与退出标志。
    pub fn drain_batch(&self, max_batch_bytes: usize) -> PtyBatch {
        let mut st = self.state.lock();
        let mut bytes = Vec::new();
        let dropped_bytes = std::mem::take(&mut st.dropped_bytes);
        while bytes.len() < max_batch_bytes {
            let Some(front) = st.chunks.pop_front() else {
                break;
            };
            st.buffered_bytes = st.buffered_bytes.saturating_sub(front.len());
            bytes.extend_from_slice(&front);
        }
        let exited = st.exited && st.chunks.is_empty();
        if exited {
            st.exited = false;
            st.closed = true;
        }
        let closed = st.closed && st.chunks.is_empty();
        PtyBatch {
            bytes,
            dropped_bytes,
            exited,
            closed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_queue_drops_oldest_and_preserves_exit() {
        let (tx, rx) = pty_output_queue(1024);
        tx.push(PtyEvent::Output {
            id: "1".into(),
            data: vec![b'a'; 700],
        });
        tx.push(PtyEvent::Output {
            id: "1".into(),
            data: vec![b'b'; 700],
        });
        tx.push(PtyEvent::Exit { id: "1".into() });

        let batch = rx.drain_batch(4096);
        assert_eq!(batch.dropped_bytes, 700);
        assert_eq!(batch.bytes, vec![b'b'; 700]);
        assert!(batch.exited);
    }

    #[test]
    fn cloned_senders_close_only_after_last_drop() {
        let (tx1, rx) = pty_output_queue(1024);
        let tx2 = tx1.clone();
        drop(tx1);
        assert!(!rx.drain_batch(1024).closed);
        drop(tx2);
        assert!(rx.drain_batch(1024).closed);
    }
}
