//! 配置导出脱敏与占位符无损回写还原。
//!
//! 对外读取 `config.toml`（`get_config` / 设置页高级编辑器 / 无头桥接）时，
//! 一律以 `<redacted>` 替换非空明文敏感字段（保留空串与 `secret://` 引用），
//! 防止明文密钥泄漏至前端编辑器或诊断日志；保存回写时按实体标识从当前配置
//! 还原占位符原值，若占位符无匹配原值则拒绝落盘，避免误覆写真实密钥。

use std::collections::{BTreeMap, HashMap};

use zhuye_config::{CredentialConfig, ZhuyeConfig};

use crate::error::{HostError, HostResult};

/// 导出脱敏 TOML 时使用的统一占位符。
pub const REDACTED_SECRET_PLACEHOLDER: &str = "<redacted>";

const URL_ENCODED_PLACEHOLDER: &str = "%3Credacted%3E";

fn is_redacted_marker(value: &str) -> bool {
    value == REDACTED_SECRET_PLACEHOLDER
}

fn is_plain_secret(value: &str) -> bool {
    !value.is_empty() && !value.starts_with("secret://") && !is_redacted_marker(value)
}

fn is_sensitive_header_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "authorization" | "proxy-authorization" | "x-api-key" | "api-key" | "x-auth-token"
    ) || lower.contains("token")
        || lower.contains("secret")
        || lower.contains("api-key")
        || lower.contains("apikey")
}

fn is_sensitive_env_name(name: &str) -> bool {
    let upper = name.trim().to_ascii_uppercase();
    let segments: Vec<&str> = upper.split('_').collect();
    segments.iter().any(|s| {
        matches!(
            *s,
            "TOKEN" | "SECRET" | "PASSWORD" | "PASSWD" | "AUTHORIZATION" | "CREDENTIAL" | "BEARER"
        )
    }) || upper.ends_with("API_KEY")
        || upper.ends_with("SECRET_KEY")
        || upper.ends_with("PRIVATE_KEY")
        || upper.ends_with("ACCESS_KEY")
        || upper.ends_with("AUTH_KEY")
}

fn redact_opt(slot: &mut Option<String>) {
    if let Some(val) = slot.as_mut()
        && is_plain_secret(val)
    {
        *val = REDACTED_SECRET_PLACEHOLDER.to_string();
    }
}

fn redact_string(slot: &mut String) {
    if is_plain_secret(slot) {
        *slot = REDACTED_SECRET_PLACEHOLDER.to_string();
    }
}

fn redact_btree_headers(headers: &mut BTreeMap<String, String>) {
    for (k, v) in headers.iter_mut() {
        if is_sensitive_header_name(k) {
            redact_string(v);
        }
    }
}

fn redact_hash_headers(headers: &mut HashMap<String, String>) {
    for (k, v) in headers.iter_mut() {
        if is_sensitive_header_name(k) {
            redact_string(v);
        }
    }
}

fn redact_hash_env(env: &mut HashMap<String, String>) {
    for (k, v) in env.iter_mut() {
        if is_sensitive_env_name(k) {
            redact_string(v);
        }
    }
}

fn redact_credentials(creds: &mut [CredentialConfig]) {
    for cred in creds {
        redact_string(&mut cred.api_key);
        redact_btree_headers(&mut cred.extra_headers);
    }
}

/// 仅脱敏 URL userinfo 中的密码部分（保留 scheme / user / host / path / query）。
fn redact_url_password(raw: &str) -> String {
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

fn restore_url_password(
    slot: &mut Option<String>,
    current: Option<&str>,
    field: &str,
) -> HostResult<()> {
    let Some(val) = slot.as_mut() else {
        return Ok(());
    };
    let Some(pass) = extract_url_password(val) else {
        return Ok(());
    };
    if !is_redacted_marker(pass) && pass != URL_ENCODED_PLACEHOLDER {
        return Ok(());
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
    Ok(())
}

/// 生成供外部读取或前端编辑器展示的脱敏配置副本。
pub fn redact_config(cfg: &ZhuyeConfig) -> ZhuyeConfig {
    let mut out = cfg.clone();
    for group in &mut out.model_group {
        redact_opt(&mut group.api_key);
        redact_credentials(&mut group.credentials);
    }
    for server in out.mcp_servers.servers.values_mut() {
        if let Some(headers) = server.headers.as_mut() {
            redact_hash_headers(headers);
        }
        if let Some(env) = server.env.as_mut() {
            redact_hash_env(env);
        }
        if let Some(oauth) = server.oauth.as_mut() {
            redact_opt(&mut oauth.token);
            redact_opt(&mut oauth.client_secret);
            redact_opt(&mut oauth.refresh_token);
        }
    }
    for server in out.lsp_servers.servers.values_mut() {
        redact_hash_env(&mut server.env);
    }
    if let Some(ws) = out.web_search.as_mut() {
        redact_opt(&mut ws.api_key);
        redact_opt(&mut ws.tavily_api_key);
        for backend in &mut ws.backends {
            redact_opt(&mut backend.api_key);
        }
    }
    if let Some(lf) = out.hooks.langfuse_tracker.as_mut() {
        redact_opt(&mut lf.secret_key);
    }
    if let Some(analytics) = out.analytics.as_mut() {
        redact_btree_headers(&mut analytics.headers);
    }
    if let Some(sub) = out.subagent_models.as_mut() {
        if let Some(a) = sub.anthropic.as_mut() {
            redact_opt(&mut a.api_key);
            redact_credentials(&mut a.credentials);
        }
        if let Some(o) = sub.openai.as_mut() {
            redact_opt(&mut o.api_key);
            redact_credentials(&mut o.credentials);
        }
        if let Some(l) = sub.ollama.as_mut() {
            redact_opt(&mut l.api_key);
            redact_credentials(&mut l.credentials);
        }
    }
    if let Some(pg) = out.postgres_session.as_mut()
        && let Some(url) = pg.database_url.as_mut()
    {
        *url = redact_url_password(url);
    }
    if let Some(redis) = out.sse_redis.as_mut()
        && let Some(url) = redis.redis_url.as_mut()
    {
        *url = redact_url_password(url);
    }
    out
}

fn restore_opt(slot: &mut Option<String>, current: Option<&str>, field: &str) -> HostResult<()> {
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

fn restore_string(slot: &mut String, current: Option<&str>, field: &str) -> HostResult<()> {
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

fn restore_credentials(
    parsed: &mut [CredentialConfig],
    current: &[CredentialConfig],
    prefix: &str,
) -> HostResult<()> {
    for cred in parsed {
        let orig = current.iter().find(|c| c.label == cred.label);
        restore_string(
            &mut cred.api_key,
            orig.map(|c| c.api_key.as_str()),
            &format!("{prefix}.credentials[{}].api_key", cred.label),
        )?;
        for (k, v) in cred.extra_headers.iter_mut() {
            restore_string(
                v,
                orig.and_then(|c| c.extra_headers.get(k).map(String::as_str)),
                &format!("{prefix}.credentials[{}].extra_headers.{k}", cred.label),
            )?;
        }
    }
    Ok(())
}

/// 在保存原始 TOML 前，将 `<redacted>` 占位符按标识还原为当前配置中的真实密钥。
pub fn restore_redacted_secrets(parsed: &mut ZhuyeConfig, current: &ZhuyeConfig) -> HostResult<()> {
    for group in &mut parsed.model_group {
        let orig = current.model_group.iter().find(|g| g.id == group.id);
        let prefix = format!("model_group[{}]", group.id);
        restore_opt(
            &mut group.api_key,
            orig.and_then(|g| g.api_key.as_deref()),
            &format!("{prefix}.api_key"),
        )?;
        restore_credentials(
            &mut group.credentials,
            orig.map_or(&[], |g| g.credentials.as_slice()),
            &prefix,
        )?;
    }
    for (name, server) in parsed.mcp_servers.servers.iter_mut() {
        let orig = current.mcp_servers.servers.get(name);
        if let Some(headers) = server.headers.as_mut() {
            for (k, v) in headers.iter_mut() {
                restore_string(
                    v,
                    orig.and_then(|s| s.headers.as_ref())
                        .and_then(|h| h.get(k).map(String::as_str)),
                    &format!("mcp_servers.{name}.headers.{k}"),
                )?;
            }
        }
        if let Some(env) = server.env.as_mut() {
            for (k, v) in env.iter_mut() {
                restore_string(
                    v,
                    orig.and_then(|s| s.env.as_ref())
                        .and_then(|h| h.get(k).map(String::as_str)),
                    &format!("mcp_servers.{name}.env.{k}"),
                )?;
            }
        }
        if let Some(oauth) = server.oauth.as_mut() {
            let orig_oauth = orig.and_then(|s| s.oauth.as_ref());
            restore_opt(
                &mut oauth.token,
                orig_oauth.and_then(|o| o.token.as_deref()),
                &format!("mcp_servers.{name}.oauth.token"),
            )?;
            restore_opt(
                &mut oauth.client_secret,
                orig_oauth.and_then(|o| o.client_secret.as_deref()),
                &format!("mcp_servers.{name}.oauth.client_secret"),
            )?;
            restore_opt(
                &mut oauth.refresh_token,
                orig_oauth.and_then(|o| o.refresh_token.as_deref()),
                &format!("mcp_servers.{name}.oauth.refresh_token"),
            )?;
        }
    }
    for (name, server) in parsed.lsp_servers.servers.iter_mut() {
        let orig = current.lsp_servers.servers.get(name);
        for (k, v) in server.env.iter_mut() {
            restore_string(
                v,
                orig.and_then(|s| s.env.get(k).map(String::as_str)),
                &format!("lsp_servers.{name}.env.{k}"),
            )?;
        }
    }
    if let Some(ws) = parsed.web_search.as_mut() {
        let orig_ws = current.web_search.as_ref();
        restore_opt(
            &mut ws.api_key,
            orig_ws.and_then(|w| w.api_key.as_deref()),
            "web_search.api_key",
        )?;
        restore_opt(
            &mut ws.tavily_api_key,
            orig_ws.and_then(|w| w.tavily_api_key.as_deref()),
            "web_search.tavily_api_key",
        )?;
        for (idx, backend) in ws.backends.iter_mut().enumerate() {
            let orig_key = orig_ws
                .and_then(|w| {
                    w.backends
                        .iter()
                        .find(|b| b.backend == backend.backend && b.endpoint == backend.endpoint)
                        .or_else(|| w.backends.iter().find(|b| b.backend == backend.backend))
                })
                .and_then(|b| b.api_key.as_deref());
            restore_opt(
                &mut backend.api_key,
                orig_key,
                &format!("web_search.backends[{idx}].api_key"),
            )?;
        }
    }
    if let Some(lf) = parsed.hooks.langfuse_tracker.as_mut() {
        restore_opt(
            &mut lf.secret_key,
            current
                .hooks
                .langfuse_tracker
                .as_ref()
                .and_then(|o| o.secret_key.as_deref()),
            "hooks.langfuse_tracker.secret_key",
        )?;
    }
    if let Some(analytics) = parsed.analytics.as_mut() {
        let orig = current.analytics.as_ref();
        for (k, v) in analytics.headers.iter_mut() {
            restore_string(
                v,
                orig.and_then(|a| a.headers.get(k).map(String::as_str)),
                &format!("analytics.headers.{k}"),
            )?;
        }
    }
    if let Some(sub) = parsed.subagent_models.as_mut() {
        let orig_sub = current.subagent_models.as_ref();
        if let Some(a) = sub.anthropic.as_mut() {
            let orig_a = orig_sub.and_then(|s| s.anthropic.as_ref());
            restore_opt(
                &mut a.api_key,
                orig_a.and_then(|x| x.api_key.as_deref()),
                "subagent_models.anthropic.api_key",
            )?;
            restore_credentials(
                &mut a.credentials,
                orig_a.map_or(&[], |x| x.credentials.as_slice()),
                "subagent_models.anthropic",
            )?;
        }
        if let Some(o) = sub.openai.as_mut() {
            let orig_o = orig_sub.and_then(|s| s.openai.as_ref());
            restore_opt(
                &mut o.api_key,
                orig_o.and_then(|x| x.api_key.as_deref()),
                "subagent_models.openai.api_key",
            )?;
            restore_credentials(
                &mut o.credentials,
                orig_o.map_or(&[], |x| x.credentials.as_slice()),
                "subagent_models.openai",
            )?;
        }
        if let Some(l) = sub.ollama.as_mut() {
            let orig_l = orig_sub.and_then(|s| s.ollama.as_ref());
            restore_opt(
                &mut l.api_key,
                orig_l.and_then(|x| x.api_key.as_deref()),
                "subagent_models.ollama.api_key",
            )?;
            restore_credentials(
                &mut l.credentials,
                orig_l.map_or(&[], |x| x.credentials.as_slice()),
                "subagent_models.ollama",
            )?;
        }
    }
    if let Some(pg) = parsed.postgres_session.as_mut() {
        restore_url_password(
            &mut pg.database_url,
            current
                .postgres_session
                .as_ref()
                .and_then(|p| p.database_url.as_deref()),
            "postgres_session.database_url",
        )?;
    }
    if let Some(redis) = parsed.sse_redis.as_mut() {
        restore_url_password(
            &mut redis.redis_url,
            current
                .sse_redis
                .as_ref()
                .and_then(|r| r.redis_url.as_deref()),
            "sse_redis.redis_url",
        )?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "redact_tests.rs"]
mod tests;
