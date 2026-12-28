//! 配置脱敏辅助函数：敏感 Header/Env 识别、URL 密码/查询凭据脱敏与安全还原。

use std::collections::{BTreeMap, HashMap};

use crate::error::{HostError, HostResult};

/// 导出脱敏 TOML 时使用的统一占位符。
pub const REDACTED_SECRET_PLACEHOLDER: &str = "<redacted>";

const URL_ENCODED_PLACEHOLDER: &str = "%3Credacted%3E";

pub(super) fn is_redacted_marker(value: &str) -> bool {
    value == REDACTED_SECRET_PLACEHOLDER
}

pub(super) fn is_plain_secret(value: &str) -> bool {
    !value.is_empty() && !value.starts_with("secret://") && !is_redacted_marker(value)
}

pub(super) fn is_sensitive_header_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "authorization"
            | "proxy-authorization"
            | "auth"
            | "x-auth"
            | "proxy-auth"
            | "x-api-key"
            | "api-key"
            | "x-auth-token"
            | "x-access-key"
            | "private-key"
            | "session"
            | "cookie"
            | "set-cookie"
    ) || lower.contains("token")
        || lower.contains("secret")
        || lower.contains("api-key")
        || lower.contains("apikey")
        || lower.contains("private-key")
}

pub(super) fn is_sensitive_env_name(name: &str) -> bool {
    let upper = name.trim().to_ascii_uppercase();
    let segments: Vec<&str> = upper.split('_').collect();
    segments.iter().any(|s| {
        matches!(
            *s,
            "TOKEN"
                | "SECRET"
                | "PASSWORD"
                | "PASSWD"
                | "AUTHORIZATION"
                | "CREDENTIAL"
                | "BEARER"
                | "APIKEY"
        )
    }) || upper.ends_with("_KEY")
        || upper.ends_with("APIKEY")
        || upper.ends_with("SECRET_KEY")
        || upper.ends_with("PRIVATE_KEY")
        || upper.ends_with("ACCESS_KEY")
        || upper.ends_with("AUTH_KEY")
}

fn is_sensitive_query_param(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "token"
            | "access_token"
            | "refresh_token"
            | "auth"
            | "authorization"
            | "key"
            | "api_key"
            | "apikey"
            | "x-api-key"
            | "access_key"
            | "secret"
            | "pass"
            | "passwd"
            | "password"
            | "credential"
            | "sig"
            | "signature"
    ) || lower.contains("token")
        || lower.contains("secret")
        || lower.contains("apikey")
        || lower.contains("api_key")
        || lower.contains("access_key")
}

pub(super) fn redact_opt(slot: &mut Option<String>) {
    if let Some(val) = slot.as_mut()
        && is_plain_secret(val)
    {
        *val = REDACTED_SECRET_PLACEHOLDER.to_string();
    }
}

pub(super) fn redact_string(slot: &mut String) {
    if is_plain_secret(slot) {
        *slot = REDACTED_SECRET_PLACEHOLDER.to_string();
    }
}

pub(super) fn redact_btree_headers(headers: &mut BTreeMap<String, String>) {
    for (k, v) in headers.iter_mut() {
        if is_sensitive_header_name(k) {
            redact_string(v);
        }
    }
}

pub(super) fn redact_hash_headers(headers: &mut HashMap<String, String>) {
    for (k, v) in headers.iter_mut() {
        if is_sensitive_header_name(k) {
            redact_string(v);
        }
    }
}

pub(super) fn redact_hash_env(env: &mut HashMap<String, String>) {
    for (k, v) in env.iter_mut() {
        if is_sensitive_env_name(k) {
            redact_string(v);
        }
    }
}

/// 脱敏 URL userinfo 密码与敏感 query 参数值。
pub(super) fn redact_url_password(raw: &str) -> String {
    let mut out = redact_url_userinfo_password(raw);
    if let Some(q_idx) = out.find('?') {
        let frag_idx = out[q_idx + 1..].find('#').map(|i| q_idx + 1 + i);
        let q_end = frag_idx.unwrap_or(out.len());
        let query = &out[q_idx + 1..q_end];
        let mut changed = false;
        let parts: Vec<String> = query
            .split('&')
            .map(|pair| {
                if let Some((k, v)) = pair.split_once('=')
                    && is_sensitive_query_param(k)
                    && !v.is_empty()
                    && !is_redacted_marker(v)
                    && v != URL_ENCODED_PLACEHOLDER
                {
                    changed = true;
                    format!("{k}={REDACTED_SECRET_PLACEHOLDER}")
                } else {
                    pair.to_string()
                }
            })
            .collect();
        if changed {
            out = format!(
                "{}{}?{}{}",
                &out[..q_idx],
                "",
                parts.join("&"),
                &out[q_end..]
            );
        }
    }
    out
}

fn redact_url_userinfo_password(raw: &str) -> String {
    let Some(scheme_end) = raw.find("://") else {
        return raw.to_string();
    };
    let rest_start = scheme_end + 3;
    let rest = &raw[rest_start..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let Some(at_pos) = authority.rfind('@') else {
        return raw.to_string();
    };
    let userinfo = &authority[..at_pos];
    let Some(colon_pos) = userinfo.find(':') else {
        return raw.to_string();
    };
    let pass = &userinfo[colon_pos + 1..];
    if pass.is_empty() || is_redacted_marker(pass) || pass == URL_ENCODED_PLACEHOLDER {
        return raw.to_string();
    }
    let user = &userinfo[..colon_pos];
    let host_part = &authority[at_pos..];
    let tail = &rest[authority_end..];
    format!(
        "{}{user}:{REDACTED_SECRET_PLACEHOLDER}{host_part}{tail}",
        &raw[..rest_start]
    )
}

fn extract_url_password(raw: &str) -> Option<&str> {
    let scheme_end = raw.find("://")?;
    let rest = &raw[scheme_end + 3..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let at_pos = authority.rfind('@')?;
    let userinfo = &authority[..at_pos];
    let colon_pos = userinfo.find(':')?;
    Some(&userinfo[colon_pos + 1..])
}

/// 提取 URL 的 `(scheme, host_port)`（忽略 userinfo/path/query）用于防止变更目标主机后误还原密码。
fn extract_url_origin(raw: &str) -> Option<(String, String)> {
    let scheme_end = raw.find("://")?;
    let scheme = raw[..scheme_end].to_ascii_lowercase();
    let rest = &raw[scheme_end + 3..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let host_port = authority
        .rfind('@')
        .map_or(authority, |at| &authority[at + 1..]);
    Some((scheme, host_port.to_ascii_lowercase()))
}

pub(super) fn restore_url_password(
    slot: &mut Option<String>,
    current: Option<&str>,
    field: &str,
) -> HostResult<()> {
    let Some(val) = slot.as_mut() else {
        return Ok(());
    };
    let origin_matches = current
        .and_then(extract_url_origin)
        .is_some_and(|orig| extract_url_origin(val).as_ref() == Some(&orig));

    if let Some(pass) = extract_url_password(val)
        && (is_redacted_marker(pass) || pass == URL_ENCODED_PLACEHOLDER)
    {
        if !origin_matches {
            return Err(HostError {
                msg: format!("字段 {field} 的协议或主机/端口已变更，拒绝还原原密码"),
            });
        }
        let orig_pass = current
            .and_then(extract_url_password)
            .filter(|p| !p.is_empty() && !is_redacted_marker(p) && *p != URL_ENCODED_PLACEHOLDER)
            .ok_or_else(|| HostError {
                msg: format!("字段 {field} 包含脱敏占位符，但当前配置中无可还原的原密码"),
            })?;
        let scheme_end = val.find("://").unwrap_or(0);
        let rest_start = scheme_end + 3;
        let rest = &val[rest_start..];
        let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = &rest[..authority_end];
        let at_pos = authority.rfind('@').unwrap_or(0);
        let userinfo = &authority[..at_pos];
        let colon_pos = userinfo.find(':').unwrap_or(0);
        *val = format!(
            "{}{}:{orig_pass}{}{}",
            &val[..rest_start],
            &userinfo[..colon_pos],
            &authority[at_pos..],
            &rest[authority_end..]
        );
    }

    if let Some(q_idx) = val.find('?') {
        let frag_idx = val[q_idx + 1..].find('#').map(|i| q_idx + 1 + i);
        let q_end = frag_idx.unwrap_or(val.len());
        let query = val[q_idx + 1..q_end].to_string();
        let orig_query_pairs: Vec<(&str, &str)> = current
            .and_then(|c| {
                let cq = c.find('?')?;
                let ce = c[cq + 1..].find('#').map_or(c.len(), |i| cq + 1 + i);
                Some(&c[cq + 1..ce])
            })
            .map(|q| q.split('&').filter_map(|p| p.split_once('=')).collect())
            .unwrap_or_default();
        // 按参数名记录出现序号，防止如 ?token=a&token=b 的重复键互相覆盖。
        let mut seen_counts: HashMap<&str, usize> = HashMap::new();
        let mut out_parts = Vec::new();
        for pair in query.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                let occ = seen_counts.entry(k).or_insert(0);
                let idx = *occ;
                *occ += 1;
                if is_sensitive_query_param(k)
                    && (is_redacted_marker(v) || v == URL_ENCODED_PLACEHOLDER)
                {
                    if !origin_matches {
                        return Err(HostError {
                            msg: format!(
                                "字段 {field} 的协议或主机/端口已变更，拒绝还原查询凭据 {k}"
                            ),
                        });
                    }
                    let orig_v = orig_query_pairs
                        .iter()
                        .filter(|(ok, _)| *ok == k)
                        .nth(idx)
                        .map(|(_, ov)| *ov)
                        .filter(|s| {
                            !s.is_empty() && !is_redacted_marker(s) && *s != URL_ENCODED_PLACEHOLDER
                        })
                        .ok_or_else(|| HostError {
                            msg: format!("字段 {field} 参数 {k} 包含脱敏占位符，但无可还原原值"),
                        })?;
                    out_parts.push(format!("{k}={orig_v}"));
                } else {
                    out_parts.push(pair.to_string());
                }
            } else {
                out_parts.push(pair.to_string());
            }
        }
        *val = format!("{}?{}{}", &val[..q_idx], out_parts.join("&"), &val[q_end..]);
    }
    Ok(())
}

pub(super) fn restore_opt(
    slot: &mut Option<String>,
    current: Option<&str>,
    field: &str,
) -> HostResult<()> {
    let Some(val) = slot.as_mut() else {
        return Ok(());
    };
    if !is_redacted_marker(val) {
        return Ok(());
    }
    let orig = current
        .filter(|s| !s.is_empty() && !is_redacted_marker(s))
        .ok_or_else(|| HostError {
            msg: format!("字段 {field} 包含脱敏占位符，但当前配置中无可还原的原值"),
        })?;
    *val = orig.to_string();
    Ok(())
}

pub(super) fn restore_string(
    slot: &mut String,
    current: Option<&str>,
    field: &str,
) -> HostResult<()> {
    if !is_redacted_marker(slot) {
        return Ok(());
    }
    let orig = current
        .filter(|s| !s.is_empty() && !is_redacted_marker(s))
        .ok_or_else(|| HostError {
            msg: format!("字段 {field} 包含脱敏占位符，但当前配置中无可还原的原值"),
        })?;
    *slot = orig.to_string();
    Ok(())
}
