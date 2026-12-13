//! SSH 远端 `zhuye serve` stderr 采集与 stdout Event 异步转发泵（含断线状态保留与合成中止事件）。

use std::sync::Arc;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{ChildStderr, ChildStdout};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use zhuye_protocol::{
    AbortReason, ErrorEvent, Event, EventMsg, ThreadId, TurnAbortedEvent, TurnId,
};

use super::sessions::{RemoteConnState, RemoteSessionHandle};
use super::{MinimalAgent, foreground_remote};

pub(super) struct RemotePumpArgs {
    pub(super) sid_str: String,
    pub(super) host_name: String,
    pub(super) cwd: String,
    pub(super) reader: BufReader<ChildStdout>,
    pub(super) stderr_opt: Option<ChildStderr>,
    pub(super) handle: Arc<RemoteSessionHandle>,
    pub(super) cancel: CancellationToken,
}

/// 启动远端 stderr 日志尾随与 stdout JSONL Event 转发循环。
pub(super) fn spawn_remote_pumps(agent: &MinimalAgent, args: RemotePumpArgs) {
    let RemotePumpArgs {
        sid_str,
        host_name,
        cwd,
        reader,
        stderr_opt,
        handle,
        cancel,
    } = args;
    let stderr_tail = Arc::new(Mutex::new(String::new()));
    if let Some(stderr) = stderr_opt {
        let tail_ref = stderr_tail.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                tracing::warn!(target: "zhuye_remote", "{line}");
                let mut guard = tail_ref.lock().await;
                if !guard.is_empty() {
                    guard.push('\n');
                }
                guard.push_str(line.trim());
                if guard.len() > 2048 {
                    let drop_n = guard.len() - 2048;
                    guard.drain(..drop_n);
                }
            }
        });
    }

    let pump_agent = agent.clone();
    tokio::spawn(async move {
        let mut lines = reader.lines();
        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                next = lines.next_line() => match next {
                    Ok(Some(line)) if line.trim().is_empty() => continue,
                    Ok(Some(line)) => {
                        let Ok(event) = serde_json::from_str::<Event>(line.trim()) else {
                            tracing::warn!(target: "zhuye_remote", "非 Event 行忽略: {line:.120}");
                            continue;
                        };
                        route_remote_event(&pump_agent, &sid_str, event);
                    }
                    Ok(None) | Err(_) => break,
                }
            }
        }
        // 手动 `disconnect()` 取消时已清理注册表；非预期断线须保留状态并禁止静默退回本地。
        if cancel.is_cancelled() {
            return;
        }
        let exit_code = if let Some(p) = handle.process.lock().await.take() {
            let mut ch = p.child.lock().await;
            tokio::time::timeout(std::time::Duration::from_millis(250), ch.wait())
                .await
                .ok()
                .and_then(Result::ok)
                .and_then(|st| st.code())
        } else {
            None
        };
        let tail = stderr_tail.lock().await.trim().to_string();
        let reason = if !tail.is_empty() {
            Some(tail)
        } else {
            exit_code.map(|c| format!("SSH/serve 意外退出（退出码 {c}）"))
        };
        *handle.state.lock() = RemoteConnState::Disconnected {
            reason: reason.clone(),
            exit_code,
        };
        let msg = reason
            .clone()
            .unwrap_or_else(|| "SSH 连接已断开，可点击重连以 `--resume` 恢复会话".to_string());
        tracing::warn!(target: "zhuye_remote", sid = %sid_str, %msg, "远程会话意外断开");

        route_remote_event(
            &pump_agent,
            &sid_str,
            Event::new(
                "",
                EventMsg::TurnAborted(TurnAbortedEvent {
                    turn_id: TurnId::new(),
                    reason: AbortReason::Error {
                        code: "remote_ssh_disconnected".into(),
                        message: msg.clone(),
                    },
                }),
            ),
        );
        route_remote_event(
            &pump_agent,
            &sid_str,
            Event::new(
                "",
                EventMsg::Error(ErrorEvent {
                    code: "remote_ssh_disconnected".into(),
                    message: msg,
                    details: Some(serde_json::json!({
                        "sid": sid_str,
                        "host": host_name,
                        "cwd": cwd,
                        "exitCode": exit_code,
                    })),
                }),
            ),
        );
    });
}

/// 事件分流:前台(用户正在看的远程会话)进 session_tx;其余带 sid 进 background_tx。
pub(super) fn route_remote_event(agent: &MinimalAgent, sid: &str, event: Event) {
    if foreground_remote(agent).as_deref() == Some(sid) {
        agent.sessions().emit_session_event(event);
    } else if let Ok(tid) = ThreadId::parse_str(sid) {
        agent.sessions().emit_background_event(tid, event);
    }
}
