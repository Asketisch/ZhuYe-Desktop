//! 配置导出脱敏与占位符无损回写还原。
//!
//! 对外读取 `config.toml`（`get_config` / 设置页高级编辑器 / 无头桥接）时，
//! 一律以 `<redacted>` 替换非空明文敏感字段（保留空串与 `secret://` 引用），
//! 防止明文密钥泄漏至前端编辑器或诊断日志；保存回写时按实体标识从当前配置
//! 还原占位符原值，若占位符无匹配原值或目标端点已变更则拒绝落盘，避免误覆写或跨源泄漏。

use zhuye_config::{CredentialConfig, ZhuyeConfig};

use crate::error::HostResult;

#[path = "redact_url.rs"]
mod redact_url;

pub use redact_url::REDACTED_SECRET_PLACEHOLDER;
use redact_url::{
    redact_btree_headers, redact_hash_env, redact_hash_headers, redact_opt, redact_string,
    redact_url_password, restore_opt, restore_string, restore_url_password,
};

fn redact_credentials(creds: &mut [CredentialConfig]) {
    for cred in creds {
        redact_string(&mut cred.api_key);
        redact_btree_headers(&mut cred.extra_headers);
    }
}

/// 生成供外部读取或前端编辑器展示的脱敏配置副本。
pub fn redact_config(cfg: &ZhuyeConfig) -> ZhuyeConfig {
    let mut out = cfg.clone();
    for group in &mut out.model_group {
        redact_opt(&mut group.api_key);
        redact_credentials(&mut group.credentials);
    }
    for server in out.mcp_servers.servers.values_mut() {
        if let Some(url) = server.url.as_mut() {
            *url = redact_url_password(url);
        }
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
        if let Some(proxy) = ws.proxy.as_mut() {
            *proxy = redact_url_password(proxy);
        }
        for backend in &mut ws.backends {
            redact_opt(&mut backend.api_key);
        }
    }
    if let Some(notif) = out.notifications.as_mut()
        && let Some(url) = notif.webhook_url.as_mut()
    {
        // Webhook URL 常含签发令牌或密钥路径参数，统一按 URL 规则脱敏。
        *url = redact_url_password(url);
    }
    for mkt in out.plugins.marketplaces.values_mut() {
        if let Some(url) = mkt.url.as_mut() {
            *url = redact_url_password(url);
        }
        if let Some(headers) = mkt.headers.as_mut() {
            redact_hash_headers(headers);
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

fn restore_credentials(
    parsed: &mut [CredentialConfig],
    current: &[CredentialConfig],
    prefix: &str,
) -> HostResult<()> {
    for cred in parsed {
        // 修复原因/依据：空标签或重名标签无法唯一定位凭据，拒绝回填以防错串或泄露其他凭据密钥。
        let orig = if cred.label.trim().is_empty() {
            None
        } else {
            let mut matches = current.iter().filter(|c| c.label == cred.label);
            match (matches.next(), matches.next()) {
                (Some(only), None) => Some(only),
                _ => None,
            }
        };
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
        restore_url_password(
            &mut server.url,
            orig.and_then(|s| s.url.as_deref()),
            &format!("mcp_servers.{name}.url"),
        )?;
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
        restore_url_password(
            &mut ws.proxy,
            orig_ws.and_then(|w| w.proxy.as_deref()),
            "web_search.proxy",
        )?;
        for (idx, backend) in ws.backends.iter_mut().enumerate() {
            // 修复原因/依据：endpoint 变更后不得回填旧后端密钥，防止密钥被重导向新端点。
            let orig_key = orig_ws
                .and_then(|w| {
                    let mut matches = w
                        .backends
                        .iter()
                        .filter(|b| b.backend == backend.backend && b.endpoint == backend.endpoint);
                    match (matches.next(), matches.next()) {
                        (Some(only), None) => Some(only),
                        _ => None,
                    }
                })
                .and_then(|b| b.api_key.as_deref());
            restore_opt(
                &mut backend.api_key,
                orig_key,
                &format!("web_search.backends[{idx}].api_key"),
            )?;
        }
    }
    if let Some(notif) = parsed.notifications.as_mut() {
        restore_url_password(
            &mut notif.webhook_url,
            current
                .notifications
                .as_ref()
                .and_then(|n| n.webhook_url.as_deref()),
            "notifications.webhook_url",
        )?;
    }
    for (name, mkt) in parsed.plugins.marketplaces.iter_mut() {
        let orig = current.plugins.marketplaces.get(name);
        restore_url_password(
            &mut mkt.url,
            orig.and_then(|m| m.url.as_deref()),
            &format!("plugins.marketplaces.{name}.url"),
        )?;
        if let Some(headers) = mkt.headers.as_mut() {
            let orig_headers = orig.and_then(|m| m.headers.as_ref());
            for (k, v) in headers.iter_mut() {
                restore_string(
                    v,
                    orig_headers.and_then(|h| h.get(k).map(String::as_str)),
                    &format!("plugins.marketplaces.{name}.headers.{k}"),
                )?;
            }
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
