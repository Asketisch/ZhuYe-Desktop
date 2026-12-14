//! 远程 SSH 交互式 PTY 终端构造函数（由 `widgets/terminal/mod.rs` 拆出，守 500 行预算）。

use gpui_kit::Context;
use tokio::sync::mpsc::unbounded_channel;
use zhuye_desktop_host::services::pty::{PtyEvent, pty_resize, pty_start_foreground_remote};
use zhuye_desktop_host::state::MinimalAgent;

use super::TerminalView;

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

        let (tx, rx) = unbounded_channel::<PtyEvent>();
        this.start_pty_pump(rx, cx);

        let weak = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let pid = id.clone();
            let res = tokio_handle
                .spawn(async move {
                    pty_start_foreground_remote(&agent, pid, 80, 24, move |ev| {
                        let _ = tx.send(ev);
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
    /// 启动事件驱动 PTY 读取泵，将宿主输出批量合帧后推入渲染视图。
    pub(super) fn start_pty_pump(
        &mut self,
        mut rx: tokio::sync::mpsc::UnboundedReceiver<zhuye_desktop_host::services::pty::PtyEvent>,
        cx: &mut Context<Self>,
    ) {
        use zhuye_desktop_host::services::pty::PtyEvent;

        let weak = cx.weak_entity();
        self._pty_pump = Some(cx.spawn(async move |_, cx| {
            let mut batch = Vec::with_capacity(4096);
            loop {
                // 事件驱动阻塞等待首包 PTY 输出（终端空闲期 0Hz 零唤醒）。
                let Some(first) = rx.recv().await else {
                    break;
                };
                batch.clear();
                let mut saw_exit = false;
                match first {
                    PtyEvent::Output { data, .. } => batch.extend_from_slice(&data),
                    PtyEvent::Exit { .. } => saw_exit = true,
                }
                if !saw_exit {
                    cx.background_executor().timer(PTY_POLL_INTERVAL).await;
                    while batch.len() < PTY_MAX_BATCH_BYTES {
                        match rx.try_recv() {
                            Ok(PtyEvent::Output { data, .. }) => batch.extend_from_slice(&data),
                            Ok(PtyEvent::Exit { .. }) => {
                                saw_exit = true;
                                break;
                            }
                            Err(_) => break,
                        }
                    }
                }
                let stop = cx.update(|cx| {
                    let Some(entity) = weak.upgrade() else {
                        return true;
                    };
                    entity.update(cx, |view, cx| {
                        if !batch.is_empty() {
                            view.feed_bytes(&batch, cx);
                        }
                        if saw_exit {
                            view.exited = true;
                            view.feed_bytes(b"\r\n[Process exited]\r\n", cx);
                        }
                    });
                    saw_exit
                });
                if stop {
                    break;
                }
            }
        }));
    }
}
