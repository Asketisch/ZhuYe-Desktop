//! Tailscale P2P 与 HTTP 状态服务鉴权器。
//!
//! 依据 `TailscaleTrustMode` 与来访 `SocketAddr` 判定放行策略：
//! - `SameUserAuto`：校验来访 IP 归属 Tailscale 网段并通过 `tailscale whois --json`
//!   验证对端与本机为同一 `UserID`（本机回环在未设置 Token 时放行，设置 Token 后
//!   仍要求携带以兼容本地状态接口与现有鉴权单测）；
//! - `SameUserPlusToken`：同时要求 Tailscale 同账号验证 + Bearer/Query Token 匹配；
//! - `TokenOnly`：仅使用恒定时间 Token 比对鉴权（回环或经隧道流量均可使用）。

use std::net::IpAddr;

use zhuye_browser_ipc::constant_time_eq;

use crate::domain::tailscale_whois::{is_tailscale_or_loopback_ip, verify_same_user_peer};
use crate::state::TailscaleTrustMode;

/// 单次请求鉴权结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthOutcome {
    Allowed,
    Unauthorized(&'static str),
    Forbidden(String),
}

/// 从 `Authorization: Bearer ...` 请求头或 URL `?token=...` 提取鉴权口令。
pub(crate) fn extract_request_token(
    headers: &[(String, String)],
    query: Option<&str>,
) -> Option<String> {
    if let Some((_, val)) = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("authorization"))
        && let Some(token) = val
            .strip_prefix("Bearer ")
            .or_else(|| val.strip_prefix("bearer "))
            .map(str::trim)
            .filter(|t| !t.is_empty())
    {
        return Some(token.to_string());
    }
    let query = query?;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k == "token"
            && !v.is_empty()
        {
            return Some(percent_decode(v));
        }
    }
    None
}

/// 轻量 percent 解码（供 query string 路径/工作区/口令参数复用）。
pub(crate) fn percent_decode(raw: &str) -> String {
    let mut out = Vec::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn tokens_match(expected: Option<&str>, provided: Option<&str>) -> bool {
    let Some(exp) = expected.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let Some(got) = provided else {
        return false;
    };
    constant_time_eq(exp.as_bytes(), got.as_bytes())
}

/// 校验当前请求来源与凭据。
pub async fn authorize_request(
    peer_ip: IpAddr,
    trust_mode: TailscaleTrustMode,
    expected_token: Option<&str>,
    self_user_id: Option<i64>,
    provided_token: Option<&str>,
) -> AuthOutcome {
    let has_token = expected_token.is_some_and(|t| !t.trim().is_empty());

    if trust_mode == TailscaleTrustMode::TokenOnly {
        return if tokens_match(expected_token, provided_token) {
            AuthOutcome::Allowed
        } else {
            AuthOutcome::Unauthorized("missing or invalid bearer token")
        };
    }

    if !is_tailscale_or_loopback_ip(peer_ip) {
        return AuthOutcome::Forbidden(format!(
            "source ip {peer_ip} is outside tailscale CGNAT/ULA and loopback"
        ));
    }

    if peer_ip.is_loopback() {
        // 本机回环：未配 token 时仅在 `SameUserAuto` 放行（兼容 /status 基础探活）；
        // 一旦显式设置 token（含现有鉴权单测），回环同样要求匹配 Bearer/query token。
        return match trust_mode {
            TailscaleTrustMode::SameUserAuto => {
                if !has_token || tokens_match(expected_token, provided_token) {
                    AuthOutcome::Allowed
                } else {
                    AuthOutcome::Unauthorized("missing or invalid bearer token")
                }
            }
            TailscaleTrustMode::SameUserPlusToken | TailscaleTrustMode::TokenOnly => {
                if tokens_match(expected_token, provided_token) {
                    AuthOutcome::Allowed
                } else {
                    AuthOutcome::Unauthorized("missing or invalid bearer token")
                }
            }
        };
    }

    // 来自真实 Tailscale IP（100.64.0.0/10 或 fd7a:115c:a1e0::/48）：执行 `tailscale whois` 校验。
    let Some(expected_uid) = self_user_id else {
        return AuthOutcome::Forbidden(
            "tailscale self user_id unavailable for whois verification".into(),
        );
    };
    let whois = match verify_same_user_peer(peer_ip, expected_uid).await {
        Ok(info) => info,
        Err(reason) => return AuthOutcome::Forbidden(reason),
    };
    tracing::debug!(
        peer = %peer_ip,
        node = %whois.node_name,
        user_id = ?whois.user_id,
        "tailscale whois matched same account"
    );

    match trust_mode {
        TailscaleTrustMode::SameUserAuto => AuthOutcome::Allowed,
        TailscaleTrustMode::SameUserPlusToken | TailscaleTrustMode::TokenOnly => {
            if tokens_match(expected_token, provided_token) {
                AuthOutcome::Allowed
            } else {
                AuthOutcome::Unauthorized(
                    "tailscale user matched but bearer token missing or invalid",
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn extract_token_reads_bearer_and_query_percent_encoded() {
        let headers = vec![("Authorization".to_string(), "Bearer abc-123".to_string())];
        assert_eq!(
            extract_request_token(&headers, Some("token=wrong")).as_deref(),
            Some("abc-123")
        );
        assert_eq!(
            extract_request_token(&[], Some("a=1&token=hello%20world")).as_deref(),
            Some("hello world")
        );
    }

    #[tokio::test]
    async fn auth_blocks_non_tailscale_lan_ips_when_tailscale_mode_active() {
        let lan = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50));
        let out = authorize_request(
            lan,
            TailscaleTrustMode::SameUserAuto,
            Some("sekrit"),
            Some(42),
            Some("sekrit"),
        )
        .await;
        assert!(matches!(out, AuthOutcome::Forbidden(_)));
    }

    #[tokio::test]
    async fn token_only_allows_valid_token_from_any_ip_and_rejects_empty() {
        let lan = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50));
        assert_eq!(
            authorize_request(
                lan,
                TailscaleTrustMode::TokenOnly,
                Some("s3cr3t"),
                None,
                Some("s3cr3t")
            )
            .await,
            AuthOutcome::Allowed
        );
        assert!(matches!(
            authorize_request(
                lan,
                TailscaleTrustMode::TokenOnly,
                Some("s3cr3t"),
                None,
                None
            )
            .await,
            AuthOutcome::Unauthorized(_)
        ));
    }

    #[tokio::test]
    async fn loopback_with_token_requires_token_even_in_same_user_auto() {
        let lo = IpAddr::V4(Ipv4Addr::LOCALHOST);
        assert!(matches!(
            authorize_request(
                lo,
                TailscaleTrustMode::SameUserAuto,
                Some("sekrit"),
                Some(7),
                None
            )
            .await,
            AuthOutcome::Unauthorized(_)
        ));
        assert_eq!(
            authorize_request(
                lo,
                TailscaleTrustMode::SameUserAuto,
                Some("sekrit"),
                Some(7),
                Some("sekrit")
            )
            .await,
            AuthOutcome::Allowed
        );
    }
}
