//! 小米 MiMo 重定向 Cookie 交换与开放平台 Token Plan 探测辅助。

use std::collections::BTreeMap;

use serde_json::Value;

pub(super) const MIMO_USER_AGENT: &str = "miNative PC/Normal Windows_NT/10.0.26100 SDKV/1.0.0 DEVT/PC DEVS/Windows APP/miaccount_desktop APPV/0.1.0";
pub(super) const MIMO_APP_VERSION: &str = "26.929.292248";

pub(super) async fn probe_service_sid(http: &reqwest::Client, base: &str) -> (String, String) {
    let fallback_cb = format!("{base}/sts");
    let Ok(resp) = http
        .get(format!("{base}/user/xiaomi/me"))
        .header("User-Agent", MIMO_USER_AGENT)
        .header("X-Client-Version", MIMO_APP_VERSION)
        .send()
        .await
    else {
        return ("mimosgp".into(), fallback_cb);
    };
    if let Some(loc) = resp
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        && let Ok(parsed) = url::Url::parse(loc)
    {
        let sid = parsed
            .query_pairs()
            .find(|(k, _)| k == "sid")
            .map(|(_, v)| v.into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "mimosgp".into());
        let cb = parsed
            .query_pairs()
            .find(|(k, _)| k == "callback")
            .map(|(_, v)| v.into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or(fallback_cb);
        return (sid, cb);
    }
    ("mimosgp".into(), fallback_cb)
}

pub(super) async fn establish_mimo_session(
    http: &reqwest::Client,
    base: &str,
    user_id: &str,
    c_user_id: &str,
    pass_token: &str,
    device_id: &str,
) -> Result<(String, Value), String> {
    let mut acct_cookies = initial_xiaomi_cookies(user_id, c_user_id, pass_token, device_id);
    let mut site_cookies: BTreeMap<String, String> = BTreeMap::new();
    let base_parsed = url::Url::parse(base).map_err(|e| format!("MiMo 域名无效: {e}"))?;
    let base_host = base_parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let mut current_url = format!("{}/user/xiaomi/me", base.trim_end_matches('/'));

    for _hop in 0..=10 {
        let u = url::Url::parse(&current_url).map_err(|e| format!("跳转 URL 无效: {e}"))?;
        let host = u.host_str().unwrap_or("").to_ascii_lowercase();
        let cookie_hdr = if host == "account.xiaomi.com" {
            join_cookies(&acct_cookies)
        } else {
            join_cookies(&site_cookies)
        };
        let mut req = http
            .get(u.clone())
            .header("User-Agent", MIMO_USER_AGENT)
            .header("X-Client-Version", MIMO_APP_VERSION);
        if !cookie_hdr.is_empty() {
            req = req.header("Cookie", cookie_hdr);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format!("交换 MiMo 会话失败: {e}"))?;
        let bag = if host == "account.xiaomi.com" {
            &mut acct_cookies
        } else {
            &mut site_cookies
        };
        collect_set_cookies(&resp, bag);

        let status = resp.status();
        let loc = resp
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        if status.is_redirection()
            && let Some(loc_str) = loc
        {
            let mut next = u
                .join(&loc_str)
                .map_err(|e| format!("解析 MiMo 重定向失败: {e}"))?;
            if next.scheme() == "http"
                && base_parsed.scheme() == "https"
                && next.host_str().map(str::to_ascii_lowercase).as_deref() == Some(&base_host)
            {
                let _ = next.set_scheme("https");
            }
            current_url = next.into();
            continue;
        }
        let body_text =
            crate::http_client::read_bounded_text(resp, crate::http_client::DEFAULT_JSON_MAX_BYTES)
                .await
                .unwrap_or_default();
        let me: Value = serde_json::from_str(&body_text).unwrap_or(Value::Null);
        let biz_code = me.get("code").and_then(Value::as_i64).unwrap_or(-1);
        if !status.is_success() || biz_code != 0 || site_cookies.is_empty() {
            return Err(format!(
                "建立 MiMo 会话失败 (HTTP {}): {body_text}",
                status.as_u16()
            ));
        }
        return Ok((
            join_cookies(&site_cookies),
            me.get("data").cloned().unwrap_or(Value::Null),
        ));
    }
    Err("建立 MiMo 会话重定向次数过多".into())
}

pub(super) async fn probe_token_plan(
    http: &reqwest::Client,
    platform_base: &str,
    user_id: &str,
    c_user_id: &str,
    pass_token: &str,
    device_id: &str,
) -> Option<(String, String, String)> {
    let detail_resp = http
        .get(format!("{platform_base}/api/v1/tokenPlan/detail"))
        .send()
        .await
        .ok()?;
    if detail_resp.status() != reqwest::StatusCode::UNAUTHORIZED {
        return None;
    }
    let detail_bytes = crate::http_client::read_bounded_bytes(
        detail_resp,
        crate::http_client::DEFAULT_JSON_MAX_BYTES,
    )
    .await
    .ok()?;
    let body: Value = serde_json::from_slice(&detail_bytes).ok()?;
    let login_url = body.get("loginUrl").and_then(Value::as_str)?;
    let mut jar = initial_xiaomi_cookies(user_id, c_user_id, pass_token, device_id);
    let mut plat_cookies: BTreeMap<String, String> = BTreeMap::new();
    let mut url = login_url.to_string();
    let mut detail_json = Value::Null;

    for _ in 0..=10 {
        let u = url::Url::parse(&url).ok()?;
        let host = u.host_str().unwrap_or("");
        let hdr = if host == "account.xiaomi.com" {
            join_cookies(&jar)
        } else {
            join_cookies(&plat_cookies)
        };
        let mut req = http.get(u.clone());
        if !hdr.is_empty() {
            req = req.header("Cookie", hdr);
        }
        let r = req.send().await.ok()?;
        let dst = if host == "account.xiaomi.com" {
            &mut jar
        } else {
            &mut plat_cookies
        };
        collect_set_cookies(&r, dst);
        if r.status().is_redirection()
            && let Some(loc) = r
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
        {
            url = u.join(loc).ok()?.into();
            continue;
        }
        if r.status().is_success() {
            let bytes = crate::http_client::read_bounded_bytes(
                r,
                crate::http_client::DEFAULT_JSON_MAX_BYTES,
            )
            .await
            .ok()?;
            detail_json = serde_json::from_slice(&bytes).ok()?;
        }
        break;
    }

    let detail = detail_json.get("data")?;
    let plan_name = detail
        .get("planName")
        .and_then(Value::as_str)?
        .trim()
        .to_string();
    if detail.get("expired").and_then(Value::as_bool) != Some(false) {
        return None;
    }
    let ch = join_cookies(&plat_cookies);
    let key_meta: Value = http
        .get(format!("{platform_base}/api/v1/tokenPlan/apiKey"))
        .header("Cookie", &ch)
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    let openai_base = key_meta
        .get("data")
        .and_then(|d| d.get("openaiBaseUrl"))
        .and_then(Value::as_str)?
        .trim_end_matches('/')
        .to_string();
    let raw_resp: Value = http
        .get(format!("{platform_base}/api/v1/tokenPlan/apiKey/raw"))
        .header("Cookie", &ch)
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    let raw_key = raw_resp
        .get("data")
        .and_then(Value::as_str)?
        .trim()
        .to_string();
    if !raw_key.starts_with("tp-") {
        return None;
    }
    Some((raw_key, openai_base, plan_name))
}

fn initial_xiaomi_cookies(
    user_id: &str,
    c_user_id: &str,
    pass_token: &str,
    device_id: &str,
) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    map.insert("userId".into(), user_id.into());
    map.insert("passToken".into(), pass_token.into());
    if !c_user_id.is_empty() {
        map.insert("cUserId".into(), c_user_id.into());
    }
    map.insert("deviceId".into(), device_id.into());
    map.insert("pass_ua".into(), "pc".into());
    map.insert("uLocale".into(), "zh_CN".into());
    map
}

fn collect_set_cookies(resp: &reqwest::Response, bag: &mut BTreeMap<String, String>) {
    for val in resp.headers().get_all(reqwest::header::SET_COOKIE) {
        if let Ok(s) = val.to_str()
            && let Some(pair) = s.split(';').next()
            && let Some((k, v)) = pair.split_once('=')
        {
            let key = k.trim();
            if !key.is_empty() {
                bag.insert(key.into(), v.trim().into());
            }
        }
    }
}

fn join_cookies(map: &BTreeMap<String, String>) -> String {
    map.iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("; ")
}
