//! Shell 会话输出缓冲与流式读取 pump：有界分块 + UTF-8 容错拼接。

use std::sync::Arc;

use parking_lot::Mutex;
use tokio::sync::watch;

pub(crate) const MAX_BUFFER_BYTES: usize = 1024 * 1024;

/// 单会话输出缓冲（按流分段；增量消费）。
#[derive(Debug, Default)]
pub struct OutputBuffer {
    pub stdout: String,
    pub stderr: String,
    /// 进程退出码；`None` 表示仍在运行。
    pub exit_code: Option<i32>,
    /// 单调递增序号（stdout + stderr 合计）。
    #[cfg_attr(not(test), allow(dead_code))]
    pub seq: u64,
    /// 尚未报告的 stdout 丢弃字节数。
    pub stdout_dropped: usize,
    /// 尚未报告的 stderr 丢弃字节数。
    pub stderr_dropped: usize,
}

/// `read_delta` 的返回增量。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputDelta {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    #[cfg_attr(not(test), allow(dead_code))]
    pub seq: u64,
}

pub(crate) fn append_bounded(target: &mut String, dropped: &mut usize, text: &str) {
    target.push_str(text);
    if target.len() > MAX_BUFFER_BYTES {
        // 修复原因：长期无人读取或无换行的输出会无限占用内存；丢弃旧内容并报告。
        let mut remove = target.len() - MAX_BUFFER_BYTES;
        while !target.is_char_boundary(remove) {
            remove += 1;
        }
        target.drain(..remove);
        *dropped = dropped.saturating_add(remove);
    }
}

/// 单流 pump：有界读取并容错解码写入缓冲。
pub(crate) fn pump_stream<R>(
    reader: R,
    buffer: Arc<Mutex<OutputBuffer>>,
    signal: watch::Sender<u64>,
    is_stdout: bool,
) where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        use tokio::io::AsyncReadExt;
        let mut reader = reader;
        let mut chunk = [0u8; 8192];
        let mut pending = Vec::new();
        loop {
            let (n, done) = match reader.read(&mut chunk).await {
                Ok(0) => (0, true),
                Ok(n) => (n, false),
                Err(_) => (0, true),
            };
            pending.extend_from_slice(&chunk[..n]);
            // 保留跨块的不完整 UTF-8 序列，非法字节仍按替换字符输出。
            let tail = if done {
                0
            } else {
                (1..=pending.len().min(3))
                    .rev()
                    .find(|&len| {
                        matches!(
                            std::str::from_utf8(&pending[pending.len() - len..]),
                            Err(e) if e.valid_up_to() == 0 && e.error_len().is_none()
                        )
                    })
                    .unwrap_or(0)
            };
            let end = pending.len() - tail;
            if end == 0 && !done {
                continue;
            }
            if end > 0 {
                let line = String::from_utf8_lossy(&pending[..end]);
                let mut buf = buffer.lock();
                if is_stdout {
                    let OutputBuffer {
                        stdout,
                        stdout_dropped,
                        ..
                    } = &mut *buf;
                    append_bounded(stdout, stdout_dropped, &line);
                } else {
                    let OutputBuffer {
                        stderr,
                        stderr_dropped,
                        ..
                    } = &mut *buf;
                    append_bounded(stderr, stderr_dropped, &line);
                }
                buf.seq += 1;
                drop(buf);
                signal.send_modify(|s| *s = s.wrapping_add(1));
                pending.drain(..end);
            } else if done {
                signal.send_modify(|s| *s = s.wrapping_add(1));
            }
            if done {
                break;
            }
        }
    });
}
