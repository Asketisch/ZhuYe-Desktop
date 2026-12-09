//! CDP Fetch 请求拦截与 Mock 路由规则引擎（等价 Playwright `page.route`）。

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::domain::codec::base64_encode;

/// 单条网络拦截 / Mock 规则（等价 Playwright `page.route`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteRule {
    /// 规则唯一 ID。
    pub id: String,
    /// 支持 `*` 通配的 URL 匹配模式（未带 `*` 时按子串包含匹配）。
    pub url_pattern: String,
    /// Mock HTTP 状态码（默认 `200`）。
    pub status: Option<u16>,
    /// 覆盖或注入的响应头列表。
    pub headers: Vec<(String, String)>,
    /// 可选 Mock 响应体文本。
    pub body: Option<String>,
    /// 是否直接中断屏蔽该请求（`FailedReason::BlockedByClient`）。
    pub block: bool,
}

/// 按规则列表逆序匹配最近注册的拦截规则（后注册优先，支持 `*` 通配或子串匹配）。
pub fn match_route_rule<'a>(rules: &'a [RouteRule], url: &str) -> Option<&'a RouteRule> {
    rules
        .iter()
        .rev()
        .find(|r| wildcard_or_substr_match(&r.url_pattern, url))
}

fn wildcard_or_substr_match(pattern: &str, text: &str) -> bool {
    let p = pattern.trim();
    if p.is_empty() || p == "*" {
        return true;
    }
    if !p.contains('*') {
        return text.contains(p);
    }
    let parts: Vec<&str> = p.split('*').collect();
    let mut pos = 0usize;
    for (idx, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if idx == 0 && !p.starts_with('*') {
            if !text.starts_with(part) {
                return false;
            }
            pos = part.len();
            continue;
        }
        let Some(found) = text[pos..].find(part) else {
            return false;
        };
        pos += found + part.len();
    }
    p.ends_with('*') || text.ends_with(parts.last().copied().unwrap_or(""))
}

/// 根据匹配规则构造 CDP `Fetch.*` 放行、屏蔽或 Mock 响应指令。
pub fn build_fetch_resolution(
    pause_id: &str,
    matched: Option<&RouteRule>,
) -> (&'static str, Value) {
    let Some(rule) = matched else {
        return ("Fetch.continueRequest", json!({ "requestId": pause_id }));
    };
    if rule.block {
        return (
            "Fetch.failRequest",
            json!({ "requestId": pause_id, "errorReason": "BlockedByClient" }),
        );
    }
    let headers: Vec<Value> = rule
        .headers
        .iter()
        .map(|(k, v)| json!({ "name": k, "value": v }))
        .collect();
    let body_b64 = rule
        .body
        .as_deref()
        .map(|b| base64_encode(b.as_bytes()))
        .unwrap_or_default();
    let mut params = json!({
        "requestId": pause_id,
        "responseCode": rule.status.unwrap_or(200),
        "body": body_b64,
    });
    if !headers.is_empty() {
        params["responseHeaders"] = Value::Array(headers);
    }
    ("Fetch.fulfillRequest", params)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_rule_matches_wildcard_and_builds_mock_response() {
        let rule = RouteRule {
            id: "r1".into(),
            url_pattern: "*/api/users*".into(),
            status: Some(201),
            headers: vec![("content-type".into(), "application/json".into())],
            body: Some(r#"{"ok":true}"#.into()),
            block: false,
        };
        let rules = [rule];
        let matched = match_route_rule(&rules, "https://app.local/api/users?page=2");
        assert!(matched.is_some());
        let (method, params) = build_fetch_resolution("pause-9", matched);
        assert_eq!(method, "Fetch.fulfillRequest");
        assert_eq!(params["responseCode"], 201);
        assert!(!params["body"].as_str().unwrap().is_empty());
    }
}
