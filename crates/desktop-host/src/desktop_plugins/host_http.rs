//! 桌面 WASM 插件受控 HTTP 出站执行器（域名白名单、禁重定向防 SSRF、共享连接池）。

use std::collections::BTreeMap;

use zhuye_plugin_api::{PluginPermission, host_pattern_matches};

use super::permissions::PermissionGate;

const MAX_HTTP_RESPONSE_BYTES: usize = 512 * 1024;

/// 校验域名白名单并执行单次有界 HTTP 请求（禁止自动重定向防止跳往内网/元服务）。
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
    let host = parsed
        .host_str()
        .ok_or_else(|| "URL 缺少主机名".to_string())?
        .to_string();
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
    let body = v
        .get("body")
        .and_then(|b| b.as_str())
        .unwrap_or_default()
        .to_string();
    let url_owned = url_s.to_string();
    let fut = async move {
        let mut req = crate::http_client::no_redirect_20s().request(method, &url_owned);
        for (k, val) in headers {
            req = req.header(k, val);
        }
        if !body.is_empty() {
            req = req.body(body);
        }
        let resp = req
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
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| format!("读取 HTTP 响应失败: {e}"))?;
        let truncated = bytes.len() > MAX_HTTP_RESPONSE_BYTES;
        let slice = if truncated {
            &bytes[..MAX_HTTP_RESPONSE_BYTES]
        } else {
            &bytes[..]
        };
        Ok(serde_json::json!({
            "status": status,
            "headers": resp_headers,
            "body": String::from_utf8_lossy(slice),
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
