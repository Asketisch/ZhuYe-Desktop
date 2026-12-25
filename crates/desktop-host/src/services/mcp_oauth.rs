//! HTTP MCP Server 的 Authorization Code + PKCE 浏览器授权登录与令牌吊销服务。

use std::time::Duration;

use serde::{Deserialize, Serialize};
use zhuye_mcp::protocol_ext::oauth::{
    LoopbackAuthServer, OAuthToken, build_pkce_authorization_url, delete_oauth_token,
    generate_pkce_challenge, load_oauth_token, save_oauth_token,
};

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

/// 发起 MCP OAuth PKCE 登录时的可选覆写参数（缺失字段自动回退配置或 RFC 9728 发现）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpOAuthStartParams {
    pub server_name: String,
    pub authorization_url: Option<String>,
    pub token_url: Option<String>,
    pub client_id: Option<String>,
    pub client_secret: Option<String>,
    pub scope: Option<String>,
}

/// 已就绪的本地回环 OAuth 授权会话（UI 调用 `open_url(&authorize_url)` 后等待 `finish_mcp_oauth_login`）。
pub struct PendingMcpOAuthLogin {
    pub server_name: String,
    pub authorize_url: String,
    token_url: String,
    client_id: String,
    client_secret: Option<String>,
    redirect_uri: String,
    code_verifier: String,
    loopback: LoopbackAuthServer,
    http: reqwest::Client,
}

#[derive(Deserialize)]
struct ProtectedResourceMeta {
    #[serde(default)]
    authorization_servers: Vec<String>,
    #[serde(default)]
    scopes_supported: Vec<String>,
}

#[derive(Deserialize)]
struct AuthServerMeta {
    authorization_endpoint: Option<String>,
    token_endpoint: Option<String>,
    #[serde(default)]
    scopes_supported: Vec<String>,
}

/// 检查 `zhuye-secrets` 中是否已为指定 MCP 服务加密保存 OAuth 令牌。
pub fn has_mcp_oauth_token(server_name: &str) -> bool {
    load_oauth_token(&zhuye_session::default_secrets_dir(), server_name)
        .ok()
        .flatten()
        .is_some()
}

/// 绑定临时回环回调并构造 PKCE S256 授权 URL，返回可打开浏览器的登录句柄。
pub async fn start_mcp_oauth_login(
    agent: &MinimalAgent,
    params: McpOAuthStartParams,
) -> HostResult<PendingMcpOAuthLogin> {
    super::mcp::validate_name(&params.server_name)?;
    let (server_url, cfg_oauth) = agent.read_cfg(|cfg| {
        let entry = cfg.mcp_servers.servers.get(&params.server_name);
        (
            entry.and_then(|e| e.url.clone()),
            entry.and_then(|e| e.oauth.clone()),
        )
    });

    let http = crate::http_client::no_redirect_20s().clone();

    let mut auth_url = params
        .authorization_url
        .filter(|s| !s.trim().is_empty())
        .or_else(|| cfg_oauth.as_ref().and_then(|o| o.authorization_url.clone()));
    let mut token_url = params
        .token_url
        .filter(|s| !s.trim().is_empty())
        .or_else(|| cfg_oauth.as_ref().and_then(|o| o.token_url.clone()));
    let mut scope = params
        .scope
        .filter(|s| !s.trim().is_empty())
        .or_else(|| cfg_oauth.as_ref().and_then(|o| o.scope.clone()));

    if (auth_url.is_none() || token_url.is_none())
        && let Some(ref url) = server_url
        && let Some((disc_auth, disc_tok, disc_scopes)) = discover_oauth(&http, url).await
    {
        if auth_url.is_none() {
            auth_url = disc_auth;
        }
        if token_url.is_none() {
            token_url = disc_tok;
        }
        if scope.is_none() && !disc_scopes.is_empty() {
            scope = Some(disc_scopes.join(" "));
        }
    }

    let authorization_url = auth_url
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| HostError {
            msg: "未能解析 MCP OAuth authorization_url（请先配置或在登录弹窗填写）".into(),
        })?;
    validate_oauth_endpoint_url(&authorization_url).map_err(|msg| HostError { msg })?;
    let token_url = token_url
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| HostError {
            msg: "未能解析 MCP OAuth token_url（请先配置或在登录弹窗填写）".into(),
        })?;
    validate_oauth_endpoint_url(&token_url).map_err(|msg| HostError { msg })?;
    let client_id = params
        .client_id
        .filter(|s| !s.trim().is_empty())
        .or_else(|| cfg_oauth.as_ref().and_then(|o| o.client_id.clone()))
        .unwrap_or_else(|| "zhuye-desktop".to_string());
    let client_secret = params
        .client_secret
        .filter(|s| !s.trim().is_empty())
        .or_else(|| cfg_oauth.as_ref().and_then(|o| o.client_secret.clone()));

    let state = uuid::Uuid::new_v4().simple().to_string();
    let pkce = generate_pkce_challenge();
    let loopback = LoopbackAuthServer::bind(state.clone())
        .await
        .map_err(|e| HostError {
            msg: format!("绑定本地 OAuth 回环回调端口失败: {e}"),
        })?;
    let redirect_uri = loopback.redirect_uri.clone();
    let authorize_url = build_pkce_authorization_url(
        &authorization_url,
        &client_id,
        &redirect_uri,
        &state,
        scope.as_deref(),
        &pkce,
    );

    Ok(PendingMcpOAuthLogin {
        server_name: params.server_name,
        authorize_url,
        token_url,
        client_id,
        client_secret,
        redirect_uri,
        code_verifier: pkce.verifier,
        loopback,
        http,
    })
}

/// 等待浏览器回环授权码回调，换取 token 并加密存储到 `zhuye-secrets`。
pub async fn finish_mcp_oauth_login(
    agent: &MinimalAgent,
    pending: PendingMcpOAuthLogin,
) -> HostResult<()> {
    let code = pending
        .loopback
        .wait_for_code(Duration::from_secs(180))
        .await
        .map_err(|e| HostError { msg: e.to_string() })?;
    let mut pairs = vec![
        ("grant_type", "authorization_code".to_string()),
        ("client_id", pending.client_id),
        ("code", code),
        ("redirect_uri", pending.redirect_uri),
        ("code_verifier", pending.code_verifier),
    ];
    if let Some(secret) = pending.client_secret {
        pairs.push(("client_secret", secret));
    }
    let body = pairs
        .into_iter()
        .map(|(k, v)| {
            format!(
                "{}={}",
                url::form_urlencoded::byte_serialize(k.as_bytes()).collect::<String>(),
                url::form_urlencoded::byte_serialize(v.as_bytes()).collect::<String>()
            )
        })
        .collect::<Vec<_>>()
        .join("&");
    let resp = pending
        .http
        .post(&pending.token_url)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .map_err(|e| HostError {
            msg: format!("MCP OAuth token 请求失败: {e}"),
        })?;
    if !resp.status().is_success() {
        let status = resp.status();
        let text = read_bounded_bytes(resp, 16 * 1024)
            .await
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        return Err(HostError {
            msg: format!("MCP OAuth token 请求被拒: HTTP {status} {text}"),
        });
    }
    let bytes = read_bounded_bytes(resp, 1024 * 1024)
        .await
        .map_err(|msg| HostError { msg })?;
    let token: OAuthToken = serde_json::from_slice(&bytes).map_err(|e| HostError {
        msg: format!("解析 MCP OAuth token 响应失败: {e}"),
    })?;
    let secrets_dir = zhuye_session::default_secrets_dir();
    save_oauth_token(&secrets_dir, &pending.server_name, &token)
        .map_err(|e| HostError { msg: e.to_string() })?;
    restart_configured_server(agent, &pending.server_name).await;
    Ok(())
}

/// 清除已加密保存的 MCP OAuth 令牌并重启对应服务实例。
pub async fn logout_mcp_oauth(agent: &MinimalAgent, server_name: &str) -> HostResult<bool> {
    super::mcp::validate_name(server_name)?;
    let secrets_dir = zhuye_session::default_secrets_dir();
    let deleted = delete_oauth_token(&secrets_dir, server_name)
        .map_err(|e| HostError { msg: e.to_string() })?;
    if deleted {
        restart_configured_server(agent, server_name).await;
    }
    Ok(deleted)
}

async fn discover_oauth(
    http: &reqwest::Client,
    resource_url: &str,
) -> Option<(Option<String>, Option<String>, Vec<String>)> {
    let parsed = validate_oauth_endpoint_url(resource_url).ok()?;
    let origin = format!(
        "{}://{}{}",
        parsed.scheme(),
        parsed.host_str()?,
        parsed.port().map_or(String::new(), |p| format!(":{p}"))
    );
    let path = parsed.path().trim_end_matches('/');
    let pr_url = format!("{origin}/.well-known/oauth-protected-resource{path}");
    let pr_resp = http.get(pr_url).send().await.ok()?;
    let pr_bytes = read_bounded_bytes(pr_resp, 1024 * 1024).await.ok()?;
    let pr: ProtectedResourceMeta = serde_json::from_slice(&pr_bytes).ok()?;
    let issuer = pr.authorization_servers.first()?;
    let iss_parsed = validate_oauth_endpoint_url(issuer).ok()?;
    let iss_origin = format!(
        "{}://{}{}",
        iss_parsed.scheme(),
        iss_parsed.host_str()?,
        iss_parsed.port().map_or(String::new(), |p| format!(":{p}"))
    );
    let iss_path = iss_parsed.path().trim_end_matches('/');
    let as_url = format!("{iss_origin}/.well-known/oauth-authorization-server{iss_path}");
    let meta_resp = http.get(as_url).send().await.ok()?;
    let meta_bytes = read_bounded_bytes(meta_resp, 1024 * 1024).await.ok()?;
    let meta: AuthServerMeta = serde_json::from_slice(&meta_bytes).ok()?;
    Some((
        meta.authorization_endpoint,
        meta.token_endpoint,
        if pr.scopes_supported.is_empty() {
            meta.scopes_supported
        } else {
            pr.scopes_supported
        },
    ))
}

async fn read_bounded_bytes(
    mut resp: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    if let Some(len) = resp.content_length()
        && len > max_bytes as u64
    {
        return Err(format!("OAuth 响应体超过上限 ({len} > {max_bytes} bytes)"));
    }
    // 修复原因/依据：逐块读取并在超限时立即中止，避免无 Content-Length 的大响应打爆内存。
    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("读取 OAuth 响应失败: {e}"))?
    {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!(
                "OAuth 响应体超过上限 ({} > {max_bytes} bytes)",
                buf.len().saturating_add(chunk.len())
            ));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

fn validate_oauth_endpoint_url(raw: &str) -> Result<url::Url, String> {
    let parsed = url::Url::parse(raw.trim()).map_err(|e| format!("OAuth URL 解析失败: {e}"))?;
    let scheme = parsed.scheme().to_ascii_lowercase();
    let Some(host) = parsed.host() else {
        return Err("OAuth URL 缺少主机名".to_string());
    };
    let is_loopback = match &host {
        url::Host::Domain(d) => d.eq_ignore_ascii_case("localhost") || d.ends_with(".localhost"),
        url::Host::Ipv4(v4) => v4.is_loopback(),
        url::Host::Ipv6(v6) => {
            v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
    };
    if scheme != "https" && !(scheme == "http" && is_loopback) {
        return Err(format!(
            "OAuth 端点仅允许 HTTPS（本机回环允许 HTTP）: {raw}"
        ));
    }
    if !is_loopback && crate::domain::browser::policy::is_private_non_loopback_host(&host) {
        return Err(format!(
            "安全策略禁止 OAuth 发现或令牌请求访问私有内网地址: {raw}"
        ));
    }
    Ok(parsed)
}

async fn restart_configured_server(agent: &MinimalAgent, server_name: &str) {
    let Some(mgr) = agent.inner.mcp_manager.lock().clone() else {
        return;
    };
    let cfg_shape = agent.read_cfg(|cfg| {
        cfg.mcp_server_configs()
            .ok()
            .and_then(|list| list.into_iter().find(|s| s.name == server_name))
    });
    if let Some(shape) = cfg_shape {
        crate::mcp::stop_one_server(&mgr, &agent.tools(), &agent.inner.mcp_tools, server_name)
            .await;
        let mut mcp_cfg = zhuye_mcp::McpServerConfig::from(shape);
        crate::shell_env::inject_effective_path(&mut mcp_cfg.env);
        if let Err(error) = crate::mcp::start_one_server(&mgr, mcp_cfg).await {
            tracing::warn!(server = %server_name, %error, "OAuth 完成后重启 MCP 服务失败");
        }
    }
}
