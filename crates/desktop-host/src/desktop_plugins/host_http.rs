//! 桌面 WASM 插件受控 HTTP 出站执行器（域名白名单、禁重定向防 SSRF、共享连接池）。

use std::collections::BTreeMap;

use zhuye_plugin_api::{PluginPermission, host_pattern_matches};

use super::permissions::PermissionGate;

const MAX_HTTP_RESPONSE_BYTES: usize = 512 * 1024;

/// 校验域名白名单与目标 IP（防 SSRF/DNS 重绑定），拒绝 Host 头覆盖，并流式有界读取响应体。
pub(super) fn execute_plugin_http(
    perms: &PermissionGate,
    plugin_id: &str,
    declared_permissions: &[PluginPermission],
    rt_handle: Option<&tokio::runtime::Handle>,
    request_json: &str,
) -> Result<String, String> {
    let v: serde_json::Value =
        serde_json::from_str(request_json).map_err(|e| format!("HTTP 请求 JSON 无效: {e}"))?;
    let method_s = v.get("method").and_then(|x| x.as_str()).unwrap_or("GET");
    let url_s = v
        .get("url")
        .and_then(|x| x.as_str())
        .ok_or_else(|| "缺少 url 字段".to_string())?;
    let parsed = url::Url::parse(url_s).map_err(|e| format!("无效 URL: {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(format!("仅允许 http/https URL，收到 {}", parsed.scheme()));
    }
    let host_parsed = parsed
        .host()
        .ok_or_else(|| "URL 缺少主机名".to_string())?
        .to_owned();
    let host = match &host_parsed {
        url::Host::Domain(d) => d.clone(),
        url::Host::Ipv4(ip) => ip.to_string(),
        url::Host::Ipv6(ip) => ip.to_string(),
    };
    let port = parsed
        .port_or_known_default()
        .ok_or_else(|| "无法解析目标端口".to_string())?;
    perms.check(
        plugin_id,
        declared_permissions,
        &PluginPermission::HttpEgress {
            hosts: vec![host.clone()],
        },
    )?;
    let allowed = perms.granted_for(plugin_id).iter().any(|p| {
        matches!(p, PluginPermission::HttpEgress { hosts } if hosts.iter().any(|pat| host_pattern_matches(pat, &host)))
    });
    if !allowed {
        return Err(format!("host-http 出站域名未授权: {host}"));
    }

    let method = match method_s.trim().to_ascii_uppercase().as_str() {
        "GET" => reqwest::Method::GET,
        "POST" => reqwest::Method::POST,
        "PUT" => reqwest::Method::PUT,
        "PATCH" => reqwest::Method::PATCH,
        "DELETE" => reqwest::Method::DELETE,
        "HEAD" => reqwest::Method::HEAD,
        other => return Err(format!("不支持的 HTTP 方法: {other}")),
    };
    let headers: BTreeMap<String, String> = v
        .get("headers")
        .and_then(|h| serde_json::from_value(h.clone()).ok())
        .unwrap_or_default();
    if headers.keys().any(|k| k.eq_ignore_ascii_case("host")) {
        return Err("host-http 禁止覆盖 Host 请求头".to_string());
    }
    let body = v
        .get("body")
        .and_then(|b| b.as_str())
        .unwrap_or_default()
        .to_string();
    const MAX_HTTP_REQUEST_BYTES: usize = 1024 * 1024;
    if body.len() > MAX_HTTP_REQUEST_BYTES {
        return Err(format!(
            "host-http 请求体超出上限 ({} > {} 字节)",
            body.len(),
            MAX_HTTP_REQUEST_BYTES
        ));
    }
    let url_owned = url_s.to_string();
    let fut = async move {
        // 修复原因/依据：解析并校验全部目标 IP，再用 resolve_to_addrs 钉死连接目标以防 SSRF 与 DNS 重绑定。
        let addrs = resolve_and_validate_addrs(&host_parsed, port).await?;
        let mut cb = reqwest::Client::builder()
            // 修复原因/依据：禁用环境变量/系统代理，防止代理绕过 resolve_to_addrs 的 SSRF 钉死校验。
            .no_proxy()
            .connect_timeout(std::time::Duration::from_secs(10))
            .timeout(std::time::Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("ZhuYe-Desktop/", env!("CARGO_PKG_VERSION")));
        if matches!(host_parsed, url::Host::Domain(_)) {
            cb = cb.resolve_to_addrs(&host, &addrs);
        }
        let client = cb
            .build()
            .map_err(|e| format!("构造 HTTP 客户端失败: {e}"))?;
        let mut req = client.request(method, &url_owned);
        for (k, val) in headers {
            req = req.header(k, val);
        }
        if !body.is_empty() {
            req = req.body(body);
        }
        let mut resp = req
            .send()
            .await
            .map_err(|e| format!("HTTP 请求失败: {e}"))?;
        let status = resp.status().as_u16();
        let mut resp_headers = serde_json::Map::new();
        for (k, val) in resp.headers() {
            if let Ok(s) = val.to_str() {
                resp_headers.insert(k.as_str().into(), serde_json::Value::String(s.into()));
            }
        }
        let mut buf: Vec<u8> = Vec::new();
        let mut truncated = false;
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("读取 HTTP 响应失败: {e}"))?
        {
            let remaining = (MAX_HTTP_RESPONSE_BYTES + 1).saturating_sub(buf.len());
            if chunk.len() >= remaining {
                buf.extend_from_slice(&chunk[..remaining]);
                truncated = buf.len() > MAX_HTTP_RESPONSE_BYTES;
                if truncated {
                    buf.truncate(MAX_HTTP_RESPONSE_BYTES);
                    break;
                }
            } else {
                buf.extend_from_slice(&chunk);
            }
        }
        Ok(serde_json::json!({
            "status": status,
            "headers": resp_headers,
            "body": String::from_utf8_lossy(&buf),
            "truncated": truncated,
        })
        .to_string())
    };
    match rt_handle {
        Some(handle) => handle.block_on(fut),
        None => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("创建 HTTP runtime 失败: {e}"))?
            .block_on(fut),
    }
}

async fn resolve_and_validate_addrs(
    host: &url::Host<String>,
    port: u16,
) -> Result<Vec<std::net::SocketAddr>, String> {
    let addrs: Vec<std::net::SocketAddr> = match host {
        url::Host::Ipv4(ip) => vec![std::net::SocketAddr::new(std::net::IpAddr::V4(*ip), port)],
        url::Host::Ipv6(ip) => vec![std::net::SocketAddr::new(std::net::IpAddr::V6(*ip), port)],
        url::Host::Domain(domain) => tokio::net::lookup_host((domain.as_str(), port))
            .await
            .map_err(|e| format!("DNS 解析失败 ({domain}): {e}"))?
            .collect(),
    };
    if addrs.is_empty() {
        return Err("DNS 未返回任何可用地址".to_string());
    }
    for addr in &addrs {
        if is_blocked_ssrf_ip(addr.ip()) {
            return Err(format!("host-http 拦截内网/保留地址: {}", addr.ip()));
        }
    }
    Ok(addrs)
}

fn is_blocked_ssrf_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let oct = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                // CGNAT 100.64.0.0/10、0.0.0.0/8、RFC2544 198.18.0.0/15 与 RFC5737 文档保留网段
                || oct[0] == 0
                || (oct[0] == 100 && (64..=127).contains(&oct[1]))
                || (oct[0] == 198 && (oct[1] == 18 || oct[1] == 19))
                || (oct[0] == 192 && oct[1] == 0 && oct[2] == 2)
                || (oct[0] == 198 && oct[1] == 51 && oct[2] == 100)
                || (oct[0] == 203 && oct[1] == 0 && oct[2] == 113)
        }
        std::net::IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_blocked_ssrf_ip(std::net::IpAddr::V4(v4));
            }
            let segs = v6.segments();
            // 修复原因/依据：拦截 NAT64、6to4 (2002::/16)、Teredo (2001:0000::/32) 与废弃 IPv4-compatible (::/96) 以防绕过 SSRF 检查。
            let is_nat64 = segs[0] == 0x0064
                && segs[1] == 0xff9b
                && (segs[2] == 0x0001 || segs[2..6] == [0, 0, 0, 0]);
            let is_ipv4_compat = segs[..6] == [0, 0, 0, 0, 0, 0];
            let is_6to4 = segs[0] == 0x2002;
            let is_teredo = segs[0] == 0x2001 && segs[1] == 0x0000;
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
                || is_nat64
                || is_ipv4_compat
                || is_6to4
                || is_teredo
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_blocked_ssrf_ip;
    use std::net::IpAddr;

    #[test]
    fn blocks_nat64_and_ipv4_compatible_ipv6() {
        for raw in [
            "64:ff9b::127.0.0.1",
            "64:ff9b:1::169.254.169.254",
            "::127.0.0.1",
            "::169.254.169.254",
            "::ffff:127.0.0.1",
        ] {
            let ip: IpAddr = raw.parse().expect("valid ip");
            assert!(is_blocked_ssrf_ip(ip), "must block {raw}");
        }
        assert!(!is_blocked_ssrf_ip(
            "2606:2800:220:1:248:1893:25c8:1946".parse().unwrap()
        ));
    }
}
