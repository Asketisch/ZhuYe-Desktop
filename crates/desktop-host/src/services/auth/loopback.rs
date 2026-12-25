//! 本地 HTTP/1.1 回环回调服务（OAuth Loopback + 手动粘贴回调地址兜底）。

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{Notify, oneshot};

use crate::error::{HostError, HostResult};

/// 浏览器回环或用户粘贴地址解析出的回调参数。
#[derive(Debug, Clone)]
pub struct CallbackParams {
    pub code: String,
    pub state: Option<String>,
    pub client_id: Option<String>,
    pub raw_query: HashMap<String, String>,
}

type CallbackTx = Arc<parking_lot::Mutex<Option<oneshot::Sender<Result<CallbackParams, String>>>>>;

/// 绑定后的本地回环回调句柄（支持浏览器直调与远端/容器环境手动粘贴 URL 两种完成路径）。
pub struct LoopbackCallbackServer {
    redirect_uri: String,
    expected_state: Option<String>,
    allowed_paths: Vec<String>,
    claimed: Arc<AtomicBool>,
    tx: CallbackTx,
    stop: Arc<Notify>,
}

impl LoopbackCallbackServer {
    /// 绑定首选端口列表（全部占用时回落 `127.0.0.1:0` 动态端口）并启动监听任务。
    pub async fn start(
        preferred_ports: &[u16],
        callback_path: &str,
        expected_state: Option<String>,
    ) -> HostResult<(Self, oneshot::Receiver<Result<CallbackParams, String>>)> {
        let listener = bind_first_available(preferred_ports).await?;
        let port = listener
            .local_addr()
            .map_err(|e| HostError {
                msg: format!("读取回环监听端口失败: {e}"),
            })?
            .port();
        let norm_path = if callback_path.starts_with('/') {
            callback_path.to_string()
        } else {
            format!("/{callback_path}")
        };
        let redirect_uri = format!("http://127.0.0.1:{port}{norm_path}");
        let mut allowed_paths = vec![norm_path];
        for extra in [
            "/callback",
            "/auth/callback",
            "/oauth2callback",
            "/oauth-callback",
        ] {
            if !allowed_paths.iter().any(|p| p == extra) {
                allowed_paths.push(extra.to_string());
            }
        }

        let (tx, rx) = oneshot::channel();
        let tx = Arc::new(parking_lot::Mutex::new(Some(tx)));
        let claimed = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(Notify::new());

        let handle = Self {
            redirect_uri,
            expected_state,
            allowed_paths,
            claimed,
            tx,
            stop,
        };
        handle.spawn_accept_loop(listener);
        Ok((handle, rx))
    }

    pub fn redirect_uri(&self) -> &str {
        &self.redirect_uri
    }

    pub fn callback_port(&self) -> Option<u16> {
        url::Url::parse(&self.redirect_uri)
            .ok()
            .and_then(|u| u.port())
    }

    /// 停止本地监听。
    pub fn shutdown(&self) {
        self.stop.notify_waiters();
    }
}

impl Drop for LoopbackCallbackServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl LoopbackCallbackServer {
    /// 接收用户在远程/受阻浏览器环境下粘贴的完整回环地址，经同口径校验后完成授权。
    pub fn submit_pasted_url(&self, raw: &str) -> HostResult<()> {
        let trimmed = raw.trim();
        let parsed = url::Url::parse(trimmed).map_err(|_| HostError {
            msg: "请粘贴浏览器最终跳转的完整地址（以 http:// 开头）".into(),
        })?;
        if parsed.scheme() != "http" {
            return Err(HostError {
                msg: "回调地址必须以 http:// 开头".into(),
            });
        }
        let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
        if !matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1" | "[::1]") {
            return Err(HostError {
                msg: "回调地址主机名必须是本机回环地址".into(),
            });
        }
        if parsed.port() != self.callback_port() {
            return Err(HostError {
                msg: "该回调地址端口与当前授权会话不匹配，请确认复制的是最新打开标签页的地址"
                    .into(),
            });
        }
        if !self.allowed_paths.iter().any(|p| p == parsed.path()) {
            return Err(HostError {
                msg: "该回调地址路径不属于当前授权会话".into(),
            });
        }
        let query: HashMap<String, String> = parsed
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        self.consume_query(query).map_err(|msg| HostError { msg })
    }

    fn consume_query(&self, query: HashMap<String, String>) -> Result<(), String> {
        if let Some(expected) = self.expected_state.as_deref() {
            let actual = query.get("state").map(String::as_str).unwrap_or_default();
            if actual != expected {
                return Err("回调 state 校验失败：此链接不属于当前授权会话".into());
            }
        }
        if let Some(err_code) = query.get("error").filter(|s| !s.is_empty()) {
            let desc = query
                .get("error_description")
                .filter(|s| !s.is_empty())
                .unwrap_or(err_code);
            if self.try_claim() {
                self.send_result(Err(desc.clone()));
            }
            return Err(desc.clone());
        }
        let Some(code) = query.get("code").filter(|s| !s.trim().is_empty()).cloned() else {
            return Err("回调地址缺少授权码 (code) 参数".into());
        };
        if !self.try_claim() {
            return Err("授权回调已被处理，请稍候".into());
        }
        let params = CallbackParams {
            code,
            state: query.get("state").cloned(),
            client_id: query.get("client_id").cloned(),
            raw_query: query,
        };
        self.send_result(Ok(params));
        Ok(())
    }

    fn try_claim(&self) -> bool {
        !self.claimed.swap(true, Ordering::AcqRel)
    }

    fn send_result(&self, result: Result<CallbackParams, String>) {
        if let Some(tx) = self.tx.lock().take() {
            let _ = tx.send(result);
        }
        self.shutdown();
    }

    fn spawn_accept_loop(&self, listener: TcpListener) {
        let stop = self.stop.clone();
        let expected_state = self.expected_state.clone();
        let allowed_paths = self.allowed_paths.clone();
        let claimed = self.claimed.clone();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = stop.notified() => break,
                    accepted = listener.accept() => {
                        let Ok((mut stream, _)) = accepted else { break };
                        let expected_state = expected_state.clone();
                        let allowed_paths = allowed_paths.clone();
                        let claimed = claimed.clone();
                        let tx = tx.clone();
                        let stop_inner = stop.clone();
                        tokio::spawn(async move {
                            let buf = match tokio::time::timeout(
                                std::time::Duration::from_secs(5),
                                read_http_request_head(&mut stream),
                            ).await {
                                Ok(Ok(buf)) if !buf.is_empty() => buf,
                                Ok(Err(true)) => {
                                    let _ = write_html(&mut stream, 431, false, "回调请求头过大").await;
                                    return;
                                }
                                _ => return,
                            };
                            let req_line = String::from_utf8_lossy(&buf);
                            let target = req_line
                                .lines()
                                .next()
                                .and_then(|l| l.split_whitespace().nth(1))
                                .unwrap_or("/");
                            let Ok(parsed) = url::Url::parse(&format!("http://127.0.0.1{target}")) else {
                                let _ = write_html(&mut stream, 400, false, "无效回调请求").await;
                                return;
                            };
                            let query: HashMap<String, String> = parsed
                                .query_pairs()
                                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                                .collect();
                            if parsed.path() == "/cancel" {
                                // 修复原因/依据：/cancel 同样校验 state，防止无关本机页面或 CSRF 恶意终止进行中的授权会话。
                                if let Some(expected) = expected_state.as_deref() {
                                    let actual = query.get("state").map(String::as_str).unwrap_or_default();
                                    if actual != expected {
                                        let _ = write_html(&mut stream, 400, false, "此取消请求不属于当前烛夜授权会话").await;
                                        return;
                                    }
                                }
                                if !claimed.swap(true, Ordering::AcqRel) {
                                    if let Some(sender) = tx.lock().take() {
                                        let _ = sender.send(Err("已取消授权".into()));
                                    }
                                    stop_inner.notify_waiters();
                                }
                                let _ = write_http_empty(&mut stream, 204).await;
                                return;
                            }
                            if !allowed_paths.iter().any(|p| p == parsed.path()) {
                                let _ = write_html(&mut stream, 404, false, "未知回调路径").await;
                                return;
                            }
                            if let Some(expected) = expected_state.as_deref() {
                                let actual = query.get("state").map(String::as_str).unwrap_or_default();
                                if actual != expected {
                                    let _ = write_html(&mut stream, 400, false, "此链接不属于当前烛夜授权会话，请返回重试").await;
                                    return;
                                }
                            }
                            if let Some(err_code) = query.get("error").filter(|s| !s.is_empty()) {
                                let desc = query
                                    .get("error_description")
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or(err_code)
                                    .clone();
                                if !claimed.swap(true, Ordering::AcqRel) {
                                    if let Some(sender) = tx.lock().take() {
                                        let _ = sender.send(Err(desc.clone()));
                                    }
                                    stop_inner.notify_waiters();
                                }
                                let _ = write_html(&mut stream, 400, false, &format!("授权未完成：{desc}")).await;
                                return;
                            }
                            let Some(code) = query.get("code").filter(|s| !s.trim().is_empty()).cloned() else {
                                let _ = write_html(&mut stream, 400, false, "回调缺少 code 参数，请返回烛夜重试").await;
                                return;
                            };
                            if claimed.swap(true, Ordering::AcqRel) {
                                let _ = write_html(&mut stream, 200, true, "授权正在收尾，请返回烛夜查看").await;
                                return;
                            }
                            let params = CallbackParams {
                                code,
                                state: query.get("state").cloned(),
                                client_id: query.get("client_id").cloned(),
                                raw_query: query,
                            };
                            if let Some(sender) = tx.lock().take() {
                                let _ = sender.send(Ok(params));
                            }
                            let _ = write_html(&mut stream, 200, true, "授权成功，可以关闭此标签页并返回烛夜桌面端").await;
                            stop_inner.notify_waiters();
                        });
                    }
                }
            }
        });
    }
}

const MAX_HTTP_HEADER_BYTES: usize = 16 * 1024;

/// 循环读取 HTTP 请求头直到遇到空行分隔符或达到上限（`Err(true)` 表示超限）。
async fn read_http_request_head(stream: &mut tokio::net::TcpStream) -> Result<Vec<u8>, bool> {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 2048];
    loop {
        let n = stream.read(&mut chunk).await.map_err(|_| false)?;
        if n == 0 {
            return Ok(buf);
        }
        if buf.len().saturating_add(n) > MAX_HTTP_HEADER_BYTES {
            return Err(true);
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.windows(2).any(|w| w == b"\n\n") {
            return Ok(buf);
        }
    }
}

async fn bind_first_available(preferred_ports: &[u16]) -> HostResult<TcpListener> {
    for &port in preferred_ports {
        if port > 0
            && let Ok(ln) = TcpListener::bind(("127.0.0.1", port)).await
        {
            return Ok(ln);
        }
    }
    TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|e| HostError {
            msg: format!("无法监听本机回环回调端口: {e}"),
        })
}

async fn write_http_empty(stream: &mut tokio::net::TcpStream, status: u16) -> std::io::Result<()> {
    let resp = format!("HTTP/1.1 {status} No Content\r\nConnection: close\r\n\r\n");
    stream.write_all(resp.as_bytes()).await
}

async fn write_html(
    stream: &mut tokio::net::TcpStream,
    status: u16,
    ok: bool,
    message: &str,
) -> std::io::Result<()> {
    let status_text = if ok { "OK" } else { "Bad Request" };
    let title = if ok {
        "烛夜 · 授权完成"
    } else {
        "烛夜 · 授权失败"
    };
    let accent = if ok { "#16a34a" } else { "#dc2626" };
    let safe_msg = message
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let body = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>{title}</title>\
         <style>body{{font-family:system-ui,-apple-system,sans-serif;display:flex;align-items:center;\
         justify-content:center;min-height:100vh;margin:0;background:#1a1a1a;color:#f2f1ee}}\
         .card{{max-width:440px;padding:28px 32px;border-radius:12px;background:#242424;\
         border:1px solid #363636;text-align:center}}\
         .dot{{width:10px;height:10px;border-radius:50%;background:{accent};display:inline-block;margin-right:8px}}\
         h1{{font-size:18px;margin:0 0 10px;font-weight:600}}p{{font-size:14px;line-height:1.5;color:#c9c7c2;margin:0}}</style>\
         </head><body><div class=\"card\"><h1><span class=\"dot\"></span>{title}</h1><p>{safe_msg}</p></div></body></html>"
    );
    let header = format!(
        "HTTP/1.1 {status} {status_text}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(body.as_bytes()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn loopback_receives_browser_callback_once() {
        let (srv, rx) = LoopbackCallbackServer::start(&[], "/callback", Some("s1".into()))
            .await
            .unwrap();
        let url = format!("{}?code=c123&state=s1", srv.redirect_uri());
        let resp = reqwest::get(&url).await.unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        let got = rx.await.unwrap().unwrap();
        assert_eq!(got.code, "c123");
    }

    #[tokio::test]
    async fn loopback_accepts_pasted_url_fallback() {
        let (srv, rx) = LoopbackCallbackServer::start(&[], "/auth/callback", Some("st9".into()))
            .await
            .unwrap();
        let pasted = format!("{}?code=abc&client_id=cid&state=st9", srv.redirect_uri());
        srv.submit_pasted_url(&pasted).unwrap();
        let got = rx.await.unwrap().unwrap();
        assert_eq!(got.code, "abc");
        assert_eq!(got.client_id.as_deref(), Some("cid"));
    }

    #[tokio::test]
    async fn loopback_rejects_wrong_state_and_allows_retry() {
        let (srv, rx) = LoopbackCallbackServer::start(&[], "/callback", Some("expected".into()))
            .await
            .unwrap();
        let bad = format!("{}?code=abc&state=wrong", srv.redirect_uri());
        assert!(srv.submit_pasted_url(&bad).is_err());
        let good = format!("{}?code=abc&state=expected", srv.redirect_uri());
        srv.submit_pasted_url(&good).unwrap();
        assert_eq!(rx.await.unwrap().unwrap().code, "abc");
    }
}
