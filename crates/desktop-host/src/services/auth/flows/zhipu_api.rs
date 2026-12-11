//! 智谱 AI（BigModel / Z.ai）开放平台与业务 API 协议模型及 HTTP 封装。

use reqwest::StatusCode;
use serde::Deserialize;
use serde_json::Value;

pub(super) const CLIENT_USER_AGENT: &str = "ZCode/3.14.3";

/// 智谱网页授权流程所需上游端点（测试可覆写）。
#[derive(Debug, Clone)]
pub struct ZhipuEndpoints {
    pub zcode_api: String,
    pub bigmodel_biz_api: String,
    pub zai_biz_api: String,
    pub bigmodel_coding_url: String,
    pub bigmodel_api_url: String,
    pub zai_coding_url: String,
    pub zai_api_url: String,
    pub poll_floor_secs: u64,
}

impl Default for ZhipuEndpoints {
    fn default() -> Self {
        Self {
            zcode_api: "https://zcode.z.ai".into(),
            bigmodel_biz_api: "https://bigmodel.cn".into(),
            zai_biz_api: "https://api.z.ai".into(),
            bigmodel_coding_url: "https://open.bigmodel.cn/api/coding/paas/v4".into(),
            bigmodel_api_url: "https://open.bigmodel.cn/api/paas/v4".into(),
            zai_coding_url: "https://api.z.ai/api/coding/paas/v4".into(),
            zai_api_url: "https://api.z.ai/api/paas/v4".into(),
            poll_floor_secs: 2,
        }
    }
}

#[derive(Deserialize)]
struct Envelope {
    #[serde(default)]
    code: Value,
    #[serde(default)]
    msg: String,
    #[serde(default)]
    data: Value,
}

#[derive(Deserialize)]
pub(super) struct CliInitData {
    pub flow_id: String,
    pub authorize_url: String,
    #[serde(default)]
    pub poll_interval_sec: u64,
}

#[derive(Deserialize)]
pub(super) struct CliPollUser {
    #[serde(default)]
    pub user_id: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub name: String,
}

#[derive(Deserialize)]
pub(super) struct CliPollSiteToken {
    #[serde(default, rename = "accessToken", alias = "access_token")]
    pub access_token: String,
}

#[derive(Deserialize)]
pub(super) struct CliPollData {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub bigmodel: Option<CliPollSiteToken>,
    #[serde(default)]
    pub zai: Option<CliPollSiteToken>,
    #[serde(default)]
    pub user: Option<CliPollUser>,
}

#[derive(Deserialize)]
pub(super) struct CustomerProject {
    #[serde(default, rename = "projectId")]
    pub project_id: String,
    #[serde(default, rename = "projectName")]
    pub project_name: String,
    #[serde(default, rename = "projectType")]
    pub project_type: Value,
}

#[derive(Deserialize)]
pub(super) struct CustomerOrg {
    #[serde(default, rename = "organizationId")]
    pub organization_id: String,
    #[serde(default, rename = "organizationName")]
    pub organization_name: String,
    #[serde(default)]
    pub projects: Vec<CustomerProject>,
}

#[derive(Deserialize)]
pub(super) struct CustomerInfoData {
    #[serde(default)]
    pub organizations: Vec<CustomerOrg>,
}

#[derive(Deserialize)]
struct ApiKeyEntry {
    #[serde(default)]
    name: String,
    #[serde(default, rename = "apiKey")]
    api_key: String,
    #[serde(default, rename = "keyType")]
    key_type: Option<i64>,
    #[serde(default, rename = "secretKey")]
    secret_key: Option<String>,
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn ensure_project_api_key(
    http: &reqwest::Client,
    biz_api: &str,
    auth_header: &str,
    org_id: &str,
    proj_id: &str,
    preferred_name: &str,
    key_type: Option<i64>,
    extra_hdrs: &[(&str, &str)],
) -> Result<String, String> {
    let list_url =
        format!("{biz_api}/api/biz/v1/organization/{org_id}/projects/{proj_id}/api_keys");
    let list_val = call_envelope(
        http,
        reqwest::Method::GET,
        &list_url,
        Some(auth_header),
        None,
        extra_hdrs,
        None,
    )
    .await?;
    let mut entries: Vec<ApiKeyEntry> = serde_json::from_value(list_val).unwrap_or_default();

    let match_entry = |list: &[ApiKeyEntry]| -> Option<ApiKeyEntry> {
        list.iter()
            .find(|e| {
                !e.api_key.is_empty()
                    && e.name == preferred_name
                    && key_type.is_none_or(|kt| e.key_type == Some(kt))
            })
            .or_else(|| {
                key_type.and_then(|kt| {
                    list.iter()
                        .find(|e| !e.api_key.is_empty() && e.key_type == Some(kt))
                })
            })
            .or_else(|| list.iter().find(|e| !e.api_key.is_empty()))
            .map(|e| ApiKeyEntry {
                name: e.name.clone(),
                api_key: e.api_key.clone(),
                key_type: e.key_type,
                secret_key: e.secret_key.clone(),
            })
    };

    let target = match match_entry(&entries) {
        Some(found) => found,
        None => {
            let mut body = serde_json::json!({
                "name": preferred_name,
                "usageScene": 1,
            });
            if let Some(kt) = key_type {
                body["keyType"] = serde_json::json!(kt);
            }
            let created_val = call_envelope(
                http,
                reqwest::Method::POST,
                &list_url,
                Some(auth_header),
                None,
                extra_hdrs,
                Some(body),
            )
            .await?;
            if let Ok(created) = serde_json::from_value::<ApiKeyEntry>(created_val)
                && !created.api_key.is_empty()
            {
                created
            } else {
                let re_val = call_envelope(
                    http,
                    reqwest::Method::GET,
                    &list_url,
                    Some(auth_header),
                    None,
                    extra_hdrs,
                    None,
                )
                .await?;
                entries = serde_json::from_value(re_val).unwrap_or_default();
                match_entry(&entries)
                    .ok_or_else(|| "创建智谱项目 API Key 后未在列表找到密钥".to_string())?
            }
        }
    };

    if let Some(secret) = target.secret_key.filter(|s| !s.trim().is_empty()) {
        return Ok(format!("{}.{}", target.api_key, secret.trim()));
    }
    let copy_url = format!(
        "{biz_api}/api/biz/v1/organization/{org_id}/projects/{proj_id}/api_keys/copy/{}",
        target.api_key
    );
    let copy_val = call_envelope(
        http,
        reqwest::Method::GET,
        &copy_url,
        Some(auth_header),
        None,
        extra_hdrs,
        None,
    )
    .await?;
    let secret = copy_val
        .get("secretKey")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            "智谱控制台拒绝复制项目密钥 Secret（请检查账号安全设置或手动粘贴 Key）".to_string()
        })?;
    Ok(format!("{}.{}", target.api_key, secret))
}

pub(super) async fn check_personal_coding_plan(
    http: &reqwest::Client,
    biz_api: &str,
    api_key: &str,
) -> bool {
    let sub_url = format!("{biz_api}/api/biz/subscription/list");
    let Ok(val) = call_envelope(
        http,
        reqwest::Method::GET,
        &sub_url,
        Some(api_key),
        None,
        &[],
        None,
    )
    .await
    else {
        return false;
    };
    val.as_array().is_some_and(|arr| {
        arr.iter().any(|item| {
            item.get("status")
                .and_then(Value::as_str)
                .is_some_and(|s| s.eq_ignore_ascii_case("VALID"))
        })
    })
}

pub(super) async fn call_envelope(
    http: &reqwest::Client,
    method: reqwest::Method,
    url: &str,
    auth: Option<&str>,
    device_mid: Option<&str>,
    extra_hdrs: &[(&str, &str)],
    body: Option<Value>,
) -> Result<Value, String> {
    let mut req = http
        .request(method, url)
        .header("Accept", "application/json")
        .header("Content-Type", "application/json")
        .header("User-Agent", CLIENT_USER_AGENT);
    if let Some(a) = auth {
        req = req.header("Authorization", a);
    }
    if let Some(mid) = device_mid {
        req = req.header("X-Device-Mid", mid);
    }
    for (k, v) in extra_hdrs {
        req = req.header(*k, *v);
    }
    if let Some(b) = body {
        req = req.json(&b);
    }
    let resp = req.send().await.map_err(|e| format!("网络请求失败: {e}"))?;
    let status = resp.status();
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("读取响应失败: {e}"))?;
    if !status.is_success() {
        if let Ok(env) = serde_json::from_slice::<Envelope>(&bytes)
            && !env.msg.trim().is_empty()
        {
            return Err(format!("{} (HTTP {})", env.msg.trim(), status.as_u16()));
        }
        if status == StatusCode::FORBIDDEN {
            return Err("访问被拒绝 (HTTP 403)：当前 IP 或账号策略限制读取密钥".into());
        }
        return Err(format!("服务端返回错误 HTTP {}", status.as_u16()));
    }
    let env: Envelope =
        serde_json::from_slice(&bytes).map_err(|e| format!("JSON 解析失败: {e}"))?;
    let code_str = match &env.code {
        Value::Null => String::new(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.trim().to_string(),
        other => other.to_string(),
    };
    if !code_str.is_empty() && code_str != "0" && code_str != "200" {
        let msg = if env.msg.trim().is_empty() {
            format!("错误码 {code_str}")
        } else {
            env.msg.trim().to_string()
        };
        return Err(msg);
    }
    Ok(env.data)
}

/// 解析 URL 源地址（`scheme://host[:port]`），供订阅查询复用对应开放平台网关。
pub(super) fn origin_of_url(raw: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(raw.trim()).ok()?;
    let host = parsed.host_str()?;
    Some(match parsed.port() {
        Some(port) => format!("{}://{host}:{port}", parsed.scheme()),
        None => format!("{}://{host}", parsed.scheme()),
    })
}

/// 校验并规范化 `authorize_url`：保留上游自带的 HTTPS CLI 回调（避免跳转 `zcode://` 深链）。
pub(super) fn rewrite_authorize_url(
    raw_authorize_url: &str,
    zcode_api: &str,
    provider_name: &str,
) -> Result<String, String> {
    let mut auth_url = reqwest::Url::parse(raw_authorize_url)
        .map_err(|e| format!("智谱 authorize_url 格式无效: {e}"))?;
    let param_key = if provider_name == "bigmodel" {
        "redirect"
    } else {
        "redirect_uri"
    };
    let already_has_cli_callback = auth_url
        .query_pairs()
        .any(|(k, v)| k.as_ref() == param_key && v.contains("/api/v1/oauth/cli/callback/"));
    if already_has_cli_callback {
        return Ok(auth_url.to_string());
    }

    let callback_url = format!(
        "{}/api/v1/oauth/cli/callback/{provider_name}",
        zcode_api.trim_end_matches('/')
    );
    let existing: Vec<(String, String)> = auth_url
        .query_pairs()
        .filter(|(k, _)| k.as_ref() != param_key)
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    {
        let mut qp = auth_url.query_pairs_mut();
        qp.clear();
        for (k, v) in existing {
            qp.append_pair(&k, &v);
        }
        qp.append_pair(param_key, &callback_url);
    }
    Ok(auth_url.to_string())
}

/// 判断轮询阶段的 HTTP/网络错误是否可重试（400/401/403/404 等客户端错误立即终止）。
pub(super) fn is_retryable_poll_error(err: &str) -> bool {
    if err.contains("HTTP 408") || err.contains("HTTP 429") || err.contains("HTTP 5") {
        return true;
    }
    !err.contains("HTTP 4")
}
