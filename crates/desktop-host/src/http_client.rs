//! 桌面宿主进程级共享 `reqwest::Client` 连接池。
//!
//! 避免每次健康探测、模型拉取或认证请求临时创建 TLS / HTTP2 Client，
//! 复用连接池、DNS 缓存与 TLS 会话恢复。

use std::sync::OnceLock;
use std::time::Duration;

fn build_pool(
    timeout: Option<Duration>,
    connect_timeout: Duration,
    follow_redirects: bool,
) -> reqwest::Client {
    let mut b = reqwest::Client::builder()
        .connect_timeout(connect_timeout)
        .pool_max_idle_per_host(16)
        .user_agent(concat!("ZhuYe-Desktop/", env!("CARGO_PKG_VERSION")));
    if let Some(t) = timeout {
        b = b.timeout(t);
    }
    if !follow_redirects {
        b = b.redirect(reqwest::redirect::Policy::none());
    }
    b.build().unwrap_or_else(|_| reqwest::Client::new())
}

/// 8 秒短超时通用池（榜单拉取 / 版本探测等）。
pub(crate) fn quick_8s() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| build_pool(Some(Duration::from_secs(8)), Duration::from_secs(5), true))
}

/// 15 秒中等超时池（模型列表与轻量探测）。
pub(crate) fn quick_15s() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| build_pool(Some(Duration::from_secs(15)), Duration::from_secs(10), true))
}

/// 20 秒授权/凭证探测超时池。
pub(crate) fn shared_20s() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| build_pool(Some(Duration::from_secs(20)), Duration::from_secs(10), true))
}

/// 30 秒标准 API 探测与 OAuth 请求池。
pub(crate) fn shared_30s() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| build_pool(Some(Duration::from_secs(30)), Duration::from_secs(10), true))
}

/// 20 秒禁止自动重定向池（OAuth 授权发现防 SSRF 泄漏）。
pub(crate) fn no_redirect_20s() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| {
        build_pool(
            Some(Duration::from_secs(20)),
            Duration::from_secs(10),
            false,
        )
    })
}

/// 断点续传与大模型/Sidecar 二进制流下载专用连接池（不设整包请求总超时）。
pub(crate) fn download() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| build_pool(None, Duration::from_secs(15), true))
}

/// 认证/探测等轻量 JSON 响应默认字节上限（2 MiB）。
pub(crate) const DEFAULT_JSON_MAX_BYTES: usize = 2 * 1024 * 1024;

/// 流式分块读取响应体并在追加前校验字节上限，防止超大响应或伪造 `Content-Length` 引发 OOM。
pub(crate) async fn read_bounded_bytes(
    mut resp: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    if let Some(len) = resp.content_length()
        && len > max_bytes as u64
    {
        return Err(format!("响应体超过大小上限 ({len} > {max_bytes} 字节)"));
    }
    let mut buf = Vec::new();
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                if buf.len().saturating_add(chunk.len()) > max_bytes {
                    return Err(format!("响应体超过大小上限 ({max_bytes} 字节)"));
                }
                buf.extend_from_slice(&chunk);
            }
            Ok(None) => return Ok(buf),
            Err(e) => return Err(format!("读取响应失败: {e}")),
        }
    }
}

/// 流式有界读取响应体并按 UTF-8（lossy）转为字符串。
pub(crate) async fn read_bounded_text(
    resp: reqwest::Response,
    max_bytes: usize,
) -> Result<String, String> {
    let bytes = read_bounded_bytes(resp, max_bytes).await?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}
