//! 远程 SSH 交互式 PTY 终端构造函数（由 `widgets/terminal/mod.rs` 拆出，守 500 行预算）。

use gpui_kit::Context;
use zhuye_desktop_host::services::pty::{pty_close, pty_resize, pty_start_foreground_remote};
use zhuye_desktop_host::state::MinimalAgent;

use super::TerminalView;
use super::pty_queue::{MAX_PTY_BUFFER_BYTES, PtyQueueReceiver, pty_output_queue};

impl TerminalView {
    /// 构造并异步拉起当前前台 SSH 会话对应远程目录的交互式终端（零阻塞 UI 线程）。
    pub fn new_remote_pty(
        agent: MinimalAgent,
        host_display: String,
        remote_cwd: String,
        tokio_handle: tokio::runtime::Handle,
        cx: &mut Context<Self>,
    ) -> Self {
        let id = uuid::Uuid::new_v4().to_string();
        let mut this = Self::build_inner(Some(id.clone()), None, 80, 24, cx);
        let leaf = remote_cwd
            .trim()
            .rsplit('/')
            .find(|s| !s.is_empty())
            .unwrap_or(host_display.as_str());
        this.title = Some(format!("{host_display}:{leaf}"));
        this.feed_bytes(
            format!("[SSH 连接中: {host_display}:{remote_cwd}…]\r\n").as_bytes(),
            cx,
        );

        let (tx, rx) = pty_output_queue(MAX_PTY_BUFFER_BYTES);
        this.start_pty_pump(rx, cx);

        let weak = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let pid = id.clone();
            let res = tokio_handle
                .spawn(async move {
                    pty_start_foreground_remote(&agent, pid, 80, 24, move |ev| {
                        tx.push(ev);
                    })
                    .await
                })
                .await;
            let err_msg = match res {
                Ok(Ok(())) => None,
                Ok(Err(e)) => Some(e.msg),
                Err(e) => Some(e.to_string()),
            };
            cx.update(|cx| {
                let Some(ent) = weak.upgrade() else {
                    // 修复原因/依据：建连期间若视图已销毁，Drop 可能早于宿主机登记 PTY 执行；
                    // 此时远端启动若已成功必须补发 pty_close，防止远端 SSH PTY 泄漏。
                    if err_msg.is_none() {
                        let _ = pty_close(&id);
                    }
                    return;
                };
                ent.update(cx, |view, cx| {
                    if let Some(msg) = err_msg {
                        view.exited = true;
                        view.pty_id = None;
                        view.feed_bytes(
                            format!("\r\n[SSH 终端启动失败: {msg}]\r\n").as_bytes(),
                            cx,
                        );
                    } else if let Some(pid) = view.pty_id.as_deref() {
                        let (cols, rows) = view.dimensions();
                        let _ = pty_resize(pid, cols as u16, rows as u16);
                    }
                });
            });
        })
        .detach();

        this
    }
}

const PTY_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(8);
const PTY_MAX_BATCH_BYTES: usize = 64 * 1024;

impl TerminalView {
    /// 启动事件驱动 PTY 读取泵，将有界宿主输出批量合帧后推入渲染视图。
    pub(super) fn start_pty_pump(&mut self, rx: PtyQueueReceiver, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        self._pty_pump = Some(cx.spawn(async move |_, cx| {
            loop {
                // 事件驱动阻塞等待首包 PTY 输出（终端空闲期 0Hz 零唤醒）。
                rx.wait_ready().await;
                cx.background_executor().timer(PTY_POLL_INTERVAL).await;
                let batch = rx.drain_batch(PTY_MAX_BATCH_BYTES);
                if batch.bytes.is_empty()
                    && batch.dropped_bytes == 0
                    && !batch.exited
                    && batch.closed
                {
                    break;
                }
                let stop = cx.update(|cx| {
                    let Some(entity) = weak.upgrade() else {
                        return true;
                    };
                    entity.update(cx, |view, cx| {
                        if batch.dropped_bytes > 0 {
                            view.feed_bytes(
                                format!("\r\n[输出过快，已丢弃 {} 字节]\r\n", batch.dropped_bytes)
                                    .as_bytes(),
                                cx,
                            );
                        }
                        if !batch.bytes.is_empty() {
                            view.feed_bytes(&batch.bytes, cx);
                        }
                        if batch.exited {
                            view.exited = true;
                            view.feed_bytes(b"\r\n[Process exited]\r\n", cx);
                        }
                    });
                    batch.exited || batch.closed
                });
                if stop {
                    break;
                }
            }
        }));
    }
}
