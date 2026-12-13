//! v1.11 基建#12:Tailscale 远程网页访问状态服务器。
//!
//! 一个**极小**的 HTTP 端点(手写 HTTP/1.1 GET 响应,零新依赖):
//! `GET /status` 返回 agent 诊断快照 JSON —— 配合 Tailscale 的
//! MagicDNS(`your-mac.your-tailnet.ts.net`),同一 tailnet 下的设备
//! (手机 / 平板)浏览器打开 `http://<dns>:<port>/status` 即可查看
//! 桌面 agent 的运行状态,无需在局域网内。
//!
//! 安全模型:
//! - 默认绑定 `0.0.0.0`(Tailscale 接口可达;未开 Tailscale 时仅
//!   本机/局域网可达 —— 状态页是**只读**诊断,无提交能力);
//! - `RemoteConfig.auth_token` 非空时强制校验(`?token=` 或
//!   `Authorization: Bearer`),不匹配 → 401;
//! - 非 `/status` 路径 → 404;非 GET → 405。
//!
//! 生命周期:全局单例(start 幂等替换;stop 经 `Notify` 优雅退出)。

use std::sync::Arc;
use std::time::Duration;

use parking_lot::RwLock;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{Notify, Semaphore};
use tokio::task::JoinHandle;
use zhuye_browser_ipc::constant_time_eq;

use crate::state::MinimalAgent;

const STATUS_IO_TIMEOUT: Duration = Duration::from_secs(5);
const STATUS_MAX_CONNS: usize = 32;

/// 当前运行中的状态服务器(join handle + 停止信号)。`None` = 未启动。
static SERVER: std::sync::LazyLock<RwLock<Option<StatusServerHandle>>> =
    std::sync::LazyLock::new(|| RwLock::new(None));

struct StatusServerHandle {
    join: JoinHandle<()>,
    stop: Arc<Notify>,
    port: u16,
}

/// 状态服务器的对外提示(供状态 JSON 接口返回访问 URL)。
pub(crate) fn status_server_hint() -> String {
    let port = running_port();
    match port {
        None => "status server not running".into(),
        Some(p) => format!(
            "http://<this-host>:{p}/status (reach via your tailnet, e.g. http://your-node.your-tailnet.ts.net:{p}/status)"
        ),
    }
}

/// 当前服务器状态(端口;未启动 → `None`)。
pub fn running_port() -> Option<u16> {
    SERVER.read().as_ref().map(|h| h.port)
}

/// 启动状态服务器(已在跑则先停旧实例 —— 幂等替换)。返回绑定端口。
pub async fn start(
    agent: MinimalAgent,
    port: u16,
    auth_token: Option<String>,
) -> std::io::Result<u16> {
    stop().await;
    let token = auth_token.filter(|t| !t.trim().is_empty());
    let token_protected = token.is_some();
    // 未配置认证令牌时仅绑定本机回环地址，防止状态信息暴露给未授权局域网设备。
    let bind_ip = if token_protected {
        "0.0.0.0"
    } else {
        "127.0.0.1"
    };
    let listener = TcpListener::bind((bind_ip, port)).await?;
    let bound = listener.local_addr()?.port();
    let stop = Arc::new(Notify::new());
    let stop_for_task = stop.clone();
    let sem = Arc::new(Semaphore::new(STATUS_MAX_CONNS));
    let token_for_task = token;
    let join = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = stop_for_task.notified() => break,
                accepted = listener.accept() => {
                    let Ok((stream, _)) = accepted else { break };
                    let Ok(permit) = sem.clone().try_acquire_owned() else {
                        continue;
                    };
                    let agent = agent.clone();
                    let token = token_for_task.clone();
                    tokio::spawn(async move {
                        let _permit = permit;
                        serve_one(stream, agent, token).await;
                    });
                }
            }
        }
    });
    *SERVER.write() = Some(StatusServerHandle {
        join,
        stop,
        port: bound,
    });
    tracing::info!(port = bound, token_protected, "status server started");
    Ok(bound)
}

/// 停止状态服务器(未运行时 no-op)。
pub async fn stop() {
    let handle = SERVER.write().take();
    if let Some(h) = handle {
        h.stop.notify_waiters();
        // 等待 accept loop 退出(最多 2s,防挂死)。
        let _ = tokio::time::timeout(std::time::Duration::from_secs(2), h.join).await;
        tracing::info!(port = h.port, "status server stopped");
    }
}

/// 处理单个连接:解析请求行与 token,写响应。请求体被忽略(只读端点)。
async fn serve_one(
    mut stream: tokio::net::TcpStream,
    agent: MinimalAgent,
    auth_token: Option<String>,
) {
    // 读完整请求头(上限 8KB,防恶意超长)。必须读到 `\r\n\r\n`(请求头
    // 结束)再响应:单次 read 在 instrumented 构建下可能只拿到半截请求,
    // 立即 shutdown 会让内核因「连接上有未读数据」发 RST,客户端表现为
    // ConnectionReset(偶现竞态)。
    let mut buf = Vec::with_capacity(8192);
    let mut chunk = [0u8; 4096];
    loop {
        let n = match tokio::time::timeout(STATUS_IO_TIMEOUT, stream.read(&mut chunk)).await {
            Ok(Ok(n)) if n > 0 => n,
            _ => break,
        };
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > 8192 || buf.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    if buf.is_empty() {
        return;
    }
    let head = String::from_utf8_lossy(&buf);
    let mut lines = head.lines();
    let request_line = lines.next().unwrap_or_default();
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_string();
    let path = parts.next().unwrap_or_default().to_string();
    let bearer = lines.find_map(|l| {
        let (name, val) = l.split_once(':')?;
        if !name.trim().eq_ignore_ascii_case("authorization") {
            return None;
        }
        let v = val.trim();
        (v.len() >= 7 && v[..7].eq_ignore_ascii_case("bearer ")).then(|| v[7..].trim().to_string())
    });

    // 非 GET → 405。
    if method != "GET" {
        write_response(
            &mut stream,
            405,
            "Method Not Allowed",
            "text/plain",
            "use GET /status",
        )
        .await;
        return;
    }
    // 路径:/status(容忍 query string)。
    let path_only = path.split('?').next().unwrap_or_default();
    if path_only != "/status" {
        write_response(
            &mut stream,
            404,
            "Not Found",
            "text/plain",
            "unknown path; try GET /status",
        )
        .await;
        return;
    }
    // token 校验:配置了 token 时,?token= 或 Bearer 必须命中其一。
    if let Some(expected) = &auth_token {
        let query_token = path.split_once('?').map(|(_, q)| q).and_then(|q| {
            q.split('&').find_map(|kv| {
                let (key, value) = kv.split_once('=')?;
                (key == "token").then(|| value.to_string())
            })
        });
        let supplied = query_token.or(bearer);
        let authorized = supplied
            .as_deref()
            .is_some_and(|got| constant_time_eq(got.as_bytes(), expected.as_bytes()));
        if !authorized {
            write_response(
                &mut stream,
                401,
                "Unauthorized",
                "text/plain",
                "missing or invalid token",
            )
            .await;
            return;
        }
    }
    // 诊断快照(agent_status 是同步、轻量读 —— 不阻塞 runtime)。
    let status = agent.agent_status();
    let tailscale_hint = status_server_hint();
    let body = json!({
        "service": "zhuye-desktop-status",
        "workspace": status.workspace,
        "model": status.model,
        "ready": status.ready,
        "has_model": status.has_model,
        "degraded_reason": status.degraded_reason,
        "tailscale_hint": tailscale_hint,
        "generated_at": chrono::Utc::now().to_rfc3339(),
    })
    .to_string();
    write_response(&mut stream, 200, "OK", "application/json", &body).await;
}

/// 写一个完整 HTTP/1.1 响应(Content-Length 精确,连接即关)。
async fn write_response(
    stream: &mut tokio::net::TcpStream,
    code: u16,
    reason: &str,
    content_type: &str,
    body: &str,
) {
    let head = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = tokio::time::timeout(STATUS_IO_TIMEOUT, async {
        let _ = stream.write_all(head.as_bytes()).await;
        let _ = stream.write_all(body.as_bytes()).await;
        let _ = stream.flush().await;
    })
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 测试串行锁:SERVER 是进程级单例,start 幂等替换会停掉其他测试
    /// 正在用的实例(cargo test 默认并行),并发跑必互踩。整组测试持
    /// 同一把锁串行执行 —— async 测试跨 await 持有,必须用 tokio 的
    /// 异步感知 Mutex(parking_lot 的 guard 跨 await 会死锁同 worker)。
    static TEST_LOCK: std::sync::LazyLock<tokio::sync::Mutex<()>> =
        std::sync::LazyLock::new(|| tokio::sync::Mutex::new(()));

    /// start/stop 幂等:二次 start 替换旧实例,stop 后 running_port 为空。
    #[tokio::test]
    async fn start_stop_roundtrip() {
        let _serial = TEST_LOCK.lock().await;
        let agent = MinimalAgent::new_empty();
        let port = start(agent.clone(), 0, None).await.expect("bind port 0");
        assert!(running_port().is_some());
        // HTTP GET /status 可达且返回 JSON。
        let url = format!("http://127.0.0.1:{port}/status");
        let resp = reqwest::get(&url).await.expect("GET /status");
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = resp.json().await.expect("json body");
        assert_eq!(body["service"], "zhuye-desktop-status");
        assert!(body["workspace"].is_string());
        stop().await;
        assert!(running_port().is_none());
        // stop 幂等。
        stop().await;
    }

    /// 配置 token 后:无 token → 401;正确 query token → 200;
    /// 错误 token → 401;Bearer → 200。
    #[tokio::test]
    async fn token_protects_endpoint() {
        let _serial = TEST_LOCK.lock().await;
        let agent = MinimalAgent::new_empty();
        let port = start(agent, 0, Some("sekrit".into())).await.unwrap();
        let base = format!("http://127.0.0.1:{port}");
        let client = reqwest::Client::new();
        let r401 = client.get(format!("{base}/status")).send().await.unwrap();
        assert_eq!(r401.status(), 401);
        let r401b = client
            .get(format!("{base}/status?token=wrong"))
            .send()
            .await
            .unwrap();
        assert_eq!(r401b.status(), 401);
        let r200 = client
            .get(format!("{base}/status?token=sekrit"))
            .send()
            .await
            .unwrap();
        assert_eq!(r200.status(), 200);
        let r200b = client
            .get(format!("{base}/status"))
            .bearer_auth("sekrit")
            .send()
            .await
            .unwrap();
        assert_eq!(r200b.status(), 200);
        stop().await;
    }

    /// 非 /status 路径 404;POST 405。
    #[tokio::test]
    async fn path_and_method_guards() {
        let _serial = TEST_LOCK.lock().await;
        let agent = MinimalAgent::new_empty();
        let port = start(agent, 0, None).await.unwrap();
        let client = reqwest::Client::new();
        let r404 = client
            .get(format!("http://127.0.0.1:{port}/other"))
            .send()
            .await
            .unwrap();
        assert_eq!(r404.status(), 404);
        let r405 = client
            .post(format!("http://127.0.0.1:{port}/status"))
            .send()
            .await
            .unwrap();
        assert_eq!(r405.status(), 405);
        stop().await;
    }
}
