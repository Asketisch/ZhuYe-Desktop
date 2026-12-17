//! Tailscale P2P HTTP + WebSocket 宿主机服务端。
//!
//! 对外在单一端口（默认 4732）统一提供：
//! - 只读诊断快照：`GET /status`
//! - 同账户身份与共享工作区目录：`GET /v1/identity`、`GET /v1/workspaces`、`GET /v1/fs/browse`
//! - 工作区文件 / 源码检索 / Git / 会话回放 API：`POST /v1/{fs,search,git}/*`、`GET /v1/sessions*`
//! - 隔离托管会话与交互式 PTY WebSocket：`GET /v1/ws/session`、`GET /v1/ws/pty`

pub mod auth;
pub mod routes_meta;
pub mod routes_workspace;
pub mod ws_pty;
pub mod ws_session;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, watch};

use self::auth::{AuthOutcome, authorize_request, extract_request_token};
use self::routes_meta::{
    handle_fs_browse, handle_identity, handle_status, handle_workspaces, json_err, parse_query_map,
};
use self::routes_workspace::handle_workspace_route;
use self::ws_pty::handle_ws_pty;
use self::ws_session::{HostedSessionPool, handle_ws_session};
use crate::domain::tailscale::TailscaleStatus;
use crate::state::MinimalAgent;

const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;

static ACTIVE_STOP: LazyLock<Mutex<Option<watch::Sender<bool>>>> =
    LazyLock::new(|| Mutex::new(None));
static ACTIVE_PORT: AtomicU16 = AtomicU16::new(0);

struct ServerContext {
    agent: MinimalAgent,
    token: Option<String>,
    ts_cached: Option<TailscaleStatus>,
    port: u16,
    pool: Arc<HostedSessionPool>,
}

/// 生成供桌面端界面展示的可达 URL 提示。
#[cfg(test)]
pub fn status_server_hint() -> String {
    let p = running_port();
    match p {
        Some(p) => format!(
            "http://<this-host>:{p}/status (reach via your tailnet, e.g. http://your-node.your-tailnet.ts.net:{p}/status)"
        ),
        None => "HTTP / P2P service is stopped".into(),
    }
}

/// 查询当前绑定监听端口；未启动返回 `None`。
pub fn running_port() -> Option<u16> {
    let p = ACTIVE_PORT.load(Ordering::Acquire);
    (p != 0).then_some(p)
}

/// 构建独立实例或重启全局唯一服务监听（`detached = Some` 不覆盖全局 `ACTIVE_PORT`）。
pub(crate) async fn start_with_options(
    agent: MinimalAgent,
    port: u16,
    token: Option<String>,
    update_global: bool,
) -> std::io::Result<(u16, watch::Sender<bool>)> {
    if update_global {
        stop().await;
    }

    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    let listener = TcpListener::bind(addr).await?;
    let bound = listener.local_addr()?.port();
    let ts_cached = if agent.inner.host_workspace.is_isolated() {
        None
    } else {
        Some(crate::domain::tailscale::detect().await)
    };
    let clean_token = token
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let (stop_tx, mut stop_rx) = watch::channel(false);
    if update_global {
        *ACTIVE_STOP.lock().await = Some(stop_tx.clone());
        ACTIVE_PORT.store(bound, Ordering::Release);
    }

    let ctx = Arc::new(ServerContext {
        agent,
        token: clean_token,
        ts_cached,
        port: bound,
        pool: Arc::new(HostedSessionPool::new()),
    });

    tokio::spawn(async move {
        tracing::info!(
            port = bound,
            "tailscale P2P + HTTP /status server listening"
        );
        loop {
            tokio::select! {
                _ = stop_rx.changed() => {
                    if *stop_rx.borrow() {
                        break;
                    }
                }
                accept = listener.accept() => {
                    match accept {
                        Ok((stream, peer)) => {
                            let c = Arc::clone(&ctx);
                            tokio::spawn(async move {
                                handle_connection(stream, peer, c).await;
                            });
                        }
                        Err(e) => {
                            tracing::warn!("tailscale_server accept error: {e}");
                            break;
                        }
                    }
                }
            }
        }
        ctx.pool.shutdown_all().await;
        if update_global {
            ACTIVE_PORT.store(0, Ordering::Release);
        }
        tracing::info!(port = bound, "tailscale P2P + HTTP /status server stopped");
    });

    Ok((bound, stop_tx))
}

/// 启动 Tailscale P2P 与 HTTP 状态服务器（若已有运行实例则先停旧再启新）。
pub async fn start(agent: MinimalAgent, port: u16, token: Option<String>) -> std::io::Result<u16> {
    let (bound, _) = start_with_options(agent, port, token, true).await?;
    Ok(bound)
}

/// 停止服务器并回收端口及托管会话。
pub async fn stop() {
    if let Some(tx) = ACTIVE_STOP.lock().await.take() {
        let _ = tx.send(true);
    }
    ACTIVE_PORT.store(0, Ordering::Release);
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

struct ParsedHeader {
    method: String,
    path: String,
    query: Option<String>,
    headers: Vec<(String, String)>,
    content_length: usize,
    is_ws_upgrade: bool,
    header_end: usize,
}

fn parse_http_headers(raw: &[u8]) -> Option<ParsedHeader> {
    let header_end = find_header_end(raw)?;
    let head_str = std::str::from_utf8(&raw[..header_end]).ok()?;
    let mut lines = head_str.split("\r\n");
    let first = lines.next()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?.to_ascii_uppercase();
    let target = parts.next()?;
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), Some(q.to_string())),
        None => (target.to_string(), None),
    };
    let mut headers = Vec::new();
    let mut content_length = 0usize;
    let mut has_upgrade = false;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_string();
            let val = v.trim().to_string();
            if key.eq_ignore_ascii_case("content-length") {
                content_length = val.parse::<usize>().unwrap_or(0);
            } else if key.eq_ignore_ascii_case("upgrade") && val.eq_ignore_ascii_case("websocket") {
                has_upgrade = true;
            }
            headers.push((key, val));
        }
    }
    Some(ParsedHeader {
        method,
        path,
        query,
        headers,
        content_length,
        is_ws_upgrade: has_upgrade,
        header_end: header_end + 4,
    })
}

async fn peek_headers(stream: &TcpStream) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; MAX_HEADER_BYTES];
    let mut last_n = 0usize;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let remain = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remain.is_zero() {
            return None;
        }
        let n = match tokio::time::timeout(remain, stream.peek(&mut buf)).await {
            Ok(Ok(n)) if n > 0 => n,
            _ => return None,
        };
        if find_header_end(&buf[..n]).is_some() {
            buf.truncate(n);
            return Some(buf);
        }
        if n >= MAX_HEADER_BYTES {
            return None;
        }
        if n == last_n {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        last_n = n;
    }
}

async fn handle_connection(mut stream: TcpStream, peer: SocketAddr, ctx: Arc<ServerContext>) {
    let Some(peeked) = peek_headers(&stream).await else {
        return;
    };
    let Some(parsed) = parse_http_headers(&peeked) else {
        let _ =
            write_json_response(&mut stream, 400, json_err(400, "malformed http request").1).await;
        return;
    };

    let provided_token = extract_request_token(&parsed.headers, parsed.query.as_deref());
    let trust_mode = ctx.agent.remote_config().trust_mode;
    let self_user_id = ctx
        .ts_cached
        .as_ref()
        .and_then(|ts| ts.self_user.as_ref().map(|u| u.user_id));

    match authorize_request(
        peer.ip(),
        trust_mode,
        ctx.token.as_deref(),
        self_user_id,
        provided_token.as_deref(),
    )
    .await
    {
        AuthOutcome::Allowed => {}
        AuthOutcome::Unauthorized(msg) => {
            let _ = write_unauthorized(&mut stream, msg).await;
            return;
        }
        AuthOutcome::Forbidden(msg) => {
            let _ = write_json_response(&mut stream, 403, json_err(403, &msg).1).await;
            return;
        }
    }

    let query_map: HashMap<String, String> = parse_query_map(parsed.query.as_deref());

    if parsed.method == "GET" && (parsed.path == "/v1/ws/session" || parsed.path == "/v1/ws/pty") {
        if !parsed.is_ws_upgrade {
            let _ = write_json_response(
                &mut stream,
                426,
                json_err(426, "websocket upgrade required").1,
            )
            .await;
            return;
        }
        let Ok(ws) = tokio_tungstenite::accept_async(stream).await else {
            return;
        };
        if parsed.path == "/v1/ws/session" {
            handle_ws_session(ws, ctx.agent.clone(), ctx.pool.clone(), query_map).await;
        } else {
            handle_ws_pty(ws, ctx.agent.clone(), query_map).await;
        }
        return;
    }

    if parsed.content_length > MAX_BODY_BYTES {
        let _ =
            write_json_response(&mut stream, 413, json_err(413, "request body too large").1).await;
        return;
    }
    let mut raw = vec![0u8; parsed.header_end + parsed.content_length];
    if tokio::time::timeout(Duration::from_secs(10), stream.read_exact(&mut raw))
        .await
        .is_err()
    {
        return;
    }
    let body = &raw[parsed.header_end..];

    let (status, resp_body) =
        dispatch_http(&ctx, &parsed.method, &parsed.path, &query_map, body).await;
    let _ = write_json_response(&mut stream, status, resp_body).await;
}

async fn dispatch_http(
    ctx: &ServerContext,
    method: &str,
    path: &str,
    query: &HashMap<String, String>,
    body: &[u8],
) -> (u16, String) {
    let get_only_routes = [
        "/status",
        "/v1/identity",
        "/v1/workspaces",
        "/v1/fs/browse",
        "/v1/sessions",
    ];
    if get_only_routes.contains(&path) && method != "GET" {
        return json_err(405, &format!("method {method} not allowed; use GET {path}"));
    }

    match (method, path) {
        ("GET", "/status") => handle_status(&ctx.agent),
        ("GET", "/v1/identity") => {
            handle_identity(&ctx.agent, ctx.ts_cached.as_ref(), ctx.port).await
        }
        ("GET", "/v1/workspaces") => handle_workspaces(&ctx.agent),
        ("GET", "/v1/fs/browse") => handle_fs_browse(&ctx.agent, query),
        _ => {
            if let Some(res) = handle_workspace_route(&ctx.agent, method, path, query, body).await {
                res
            } else {
                json_err(404, &format!("unknown route: {method} {path}"))
            }
        }
    }
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        426 => "Upgrade Required",
        _ => "Internal Server Error",
    }
}

async fn write_unauthorized(stream: &mut TcpStream, msg: &str) -> std::io::Result<()> {
    let body = json_err(401, msg).1;
    let resp = format!(
        "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Bearer\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    stream.write_all(resp.as_bytes()).await
}

async fn write_json_response(
    stream: &mut TcpStream,
    status: u16,
    body: String,
) -> std::io::Result<()> {
    let resp = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        status,
        reason_phrase(status),
        body.len(),
        body
    );
    stream.write_all(resp.as_bytes()).await
}
