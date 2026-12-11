//! 浏览器登录授权目录、密库提交、回调处理与 OAuth/Device Flow 集成测试。

use std::collections::BTreeMap;

use serde_json::json;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};
use zhuye_config::{ModelGroupSection, ZhuyeConfig};
use zhuye_secrets::{OAuthSecretKind, SECRET_URI_PREFIX};

use super::ProviderAuthStage;
use super::catalog::{AuthMethodKind, MiniMaxSite, StepFunSite, ZhipuSite, auth_methods_for_group};
use super::commit::{AuthorizedCredentialWrite, apply_authorized_credential_to_config};
use super::flows::openai_oauth::{OpenAIOAuthEndpoints, run_openai_oauth_flow};
use super::pkce::base64url_encode;
use crate::services::models::{ModelProvidersUiCatalog, PresetRegion};

fn make_jwt(claims: &serde_json::Value) -> String {
    let hdr = base64url_encode(br#"{"alg":"none","typ":"JWT"}"#);
    let body = base64url_encode(&serde_json::to_vec(claims).unwrap());
    format!("{hdr}.{body}.sig")
}

#[test]
fn catalog_detects_supported_providers_and_region_preference() {
    let mut zhipu = ModelGroupSection {
        id: "zhipu-cn".into(),
        base_url: Some("https://open.bigmodel.cn/api/coding/paas/v4".into()),
        ..Default::default()
    };
    let cn_opts = auth_methods_for_group(
        &zhipu,
        Some("bigmodel-coding-plan"),
        Some(PresetRegion::Domestic),
    );
    assert_eq!(cn_opts.len(), 2);
    assert_eq!(
        cn_opts[0].method,
        AuthMethodKind::ZhipuBrowser {
            site: ZhipuSite::BigModel
        }
    );

    zhipu.base_url = Some("https://api.z.ai/api/coding/paas/v4".into());
    let global_opts = auth_methods_for_group(
        &zhipu,
        Some("zai-coding-plan"),
        Some(PresetRegion::Overseas),
    );
    assert_eq!(
        global_opts[0].method,
        AuthMethodKind::ZhipuBrowser {
            site: ZhipuSite::Zai
        }
    );

    let gh = ModelGroupSection {
        id: "github-copilot".into(),
        base_url: Some("https://api.githubcopilot.com".into()),
        ..Default::default()
    };
    let gh_opts = auth_methods_for_group(&gh, Some("github-copilot"), None);
    assert_eq!(gh_opts.len(), 1);
    assert_eq!(gh_opts[0].method, AuthMethodKind::GitHubCopilotDevice);
    assert!(gh_opts[0].supports_custom_host);

    let step = ModelGroupSection {
        id: "stepfun".into(),
        base_url: Some("https://api.stepfun.ai/step_plan/v1".into()),
        ..Default::default()
    };
    let step_opts = auth_methods_for_group(
        &step,
        Some("stepfun-plan-global"),
        Some(PresetRegion::Overseas),
    );
    assert_eq!(step_opts.len(), 2);
    assert_eq!(
        step_opts[0].method,
        AuthMethodKind::StepFunBrowser {
            site: StepFunSite::Global
        }
    );

    let mm = ModelGroupSection {
        id: "minimax".into(),
        base_url: Some("https://api.minimax.cn/anthropic".into()),
        ..Default::default()
    };
    let mm_opts = auth_methods_for_group(&mm, Some("minimax-m-cn"), Some(PresetRegion::Domestic));
    assert_eq!(mm_opts.len(), 2);
    assert_eq!(
        mm_opts[0].method,
        AuthMethodKind::MiniMaxDevice {
            site: MiniMaxSite::Cn
        }
    );

    let mimo = ModelGroupSection {
        id: "xiaomi-mimo".into(),
        base_url: Some("https://api.xiaomimimo.com/v1".into()),
        ..Default::default()
    };
    let mimo_opts = auth_methods_for_group(&mimo, Some("xiaomi-mimo"), None);
    assert_eq!(mimo_opts.len(), 1);
    assert_eq!(mimo_opts[0].method, AuthMethodKind::XiaomiMimoBrowser);

    let cur = ModelGroupSection {
        id: "cursor".into(),
        endpoint: "cursor".into(),
        base_url: Some("https://api2.cursor.sh".into()),
        ..Default::default()
    };
    let cur_opts = auth_methods_for_group(&cur, Some("cursor"), None);
    assert_eq!(cur_opts.len(), 1);
    assert_eq!(cur_opts[0].method, AuthMethodKind::CursorBrowser);
}

#[test]
fn legacy_api_key_migrates_to_default_and_reauth_upserts_in_place() {
    let mut cfg = ZhuyeConfig::default();
    cfg.model_group.push(ModelGroupSection {
        id: "zhipu-1".into(),
        api_key: Some("manual-old-key".into()),
        base_url: Some("https://open.bigmodel.cn/api/paas/v4".into()),
        ..Default::default()
    });
    let mut catalog = ModelProvidersUiCatalog::default();

    let write = AuthorizedCredentialWrite {
        label: "dev@example.com".into(),
        api_key: "new-id.new-sec".into(),
        base_url: Some("https://open.bigmodel.cn/api/coding/paas/v4".into()),
        endpoint: Some("openai"),
        responses_api: None,
        model: None,
        auth_mode: None,
        quota: None,
        extra_headers: BTreeMap::new(),
        oauth_secret: None,
        group_base_url_override: Some("https://open.bigmodel.cn/api/coding/paas/v4".into()),
    };

    let (gid, label, old_secret) = apply_authorized_credential_to_config(
        &mut cfg,
        &mut catalog,
        "zhipu-1",
        None,
        &write,
        true,
    )
    .expect("first upsert");
    assert_eq!(gid, "zhipu-1");
    assert_eq!(label, "dev@example.com");
    assert!(old_secret.is_none());

    let grp = &cfg.model_group[0];
    assert_eq!(grp.credentials.len(), 2);
    assert_eq!(grp.credentials[0].label, "default");
    assert_eq!(grp.credentials[0].api_key, "manual-old-key");
    assert_eq!(grp.credentials[1].label, "dev@example.com");

    // 同一账号再次授权原地覆盖，不重复追加
    let mut updated = write.clone();
    updated.api_key = "refreshed.sec".into();
    apply_authorized_credential_to_config(&mut cfg, &mut catalog, "zhipu-1", None, &updated, true)
        .expect("re-auth upsert");
    assert_eq!(cfg.model_group[0].credentials.len(), 2);
    assert_eq!(cfg.model_group[0].credentials[1].api_key, "refreshed.sec");
}

#[tokio::test]
async fn openai_oauth_flow_succeeds_and_rejects_missing_direct_scope() {
    // 为确保 nonce 与 authorize_url 一致，先捕获阶段再发回调和动态响应用 mock
    let server2 = MockServer::start().await;
    let endpoints = OpenAIOAuthEndpoints {
        issuer: server2.uri(),
        authorize_url: format!("{}/authorize", server2.uri()),
        token_url: format!("{}/oauth/token", server2.uri()),
        api_base: format!("{}/v1", server2.uri()),
        preferred_ports: vec![],
    };

    let (url_tx, url_rx) = oneshot::channel::<String>();
    let url_tx = std::sync::Mutex::new(Some(url_tx));
    let issuer = server2.uri();

    let server_for_driver = server2;
    let cancel = CancellationToken::new();
    let cancel_flow = cancel.clone();

    let flow_handle = tokio::spawn(async move {
        run_openai_oauth_flow(
            &endpoints,
            &cancel_flow,
            move |st| {
                if let ProviderAuthStage::AwaitingBrowser { authorize_url, .. } = st
                    && let Some(tx) = url_tx.lock().unwrap().take()
                {
                    let _ = tx.send(authorize_url);
                }
            },
            |_| {},
        )
        .await
    });

    let auth_url = url_rx.await.expect("receive authorize_url");
    let parsed = url::Url::parse(&auth_url).unwrap();
    let mut redirect_uri = String::new();
    let mut state = String::new();
    let mut nonce = String::new();
    for (k, v) in parsed.query_pairs() {
        match k.as_ref() {
            "redirect_uri" => redirect_uri = v.into_owned(),
            "state" => state = v.into_owned(),
            "nonce" => nonce = v.into_owned(),
            _ => {}
        }
    }

    let id_token = make_jwt(&json!({
        "iss": issuer,
        "nonce": nonce,
        "sub": "user-123",
        "email": "pro@openai.example",
        "https://api.openai.com/auth": { "chatgpt_plan_type": "plus" }
    }));

    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "at-ok",
            "refresh_token": "rt-ok",
            "id_token": id_token,
            "expires_in": 3600,
            "scope": "openid email offline_access chatgpt.tokens.use.direct"
        })))
        .mount(&server_for_driver)
        .await;

    let cb = format!("{redirect_uri}?code=code-abc&state={state}&client_id=dyn-1");
    let resp = reqwest::get(&cb).await.expect("loopback callback");
    assert!(resp.status().is_success());

    let cand = flow_handle.await.unwrap().expect("openai oauth succeeds");
    assert_eq!(cand.label, "pro@openai.example");
    assert!(cand.write.api_key.starts_with(SECRET_URI_PREFIX));
    assert_eq!(cand.write.auth_mode.as_deref(), Some("oauth_openai"));
    assert_eq!(cand.write.responses_api, Some(true));
    let (key, payload) = cand.write.oauth_secret.expect("oauth payload");
    assert!(key.starts_with("oauth/openai/"));
    assert_eq!(payload.kind, OAuthSecretKind::OpenAIChatGpt);
    assert_eq!(payload.refresh_token.as_deref(), Some("rt-ok"));

    // 缺少 direct scope 时给出清晰中文错误
    let server3 = MockServer::start().await;
    let endpoints3 = OpenAIOAuthEndpoints {
        issuer: server3.uri(),
        authorize_url: format!("{}/authorize", server3.uri()),
        token_url: format!("{}/oauth/token", server3.uri()),
        api_base: server3.uri(),
        preferred_ports: vec![],
    };
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "at",
            "refresh_token": "rt",
            "id_token": make_jwt(&json!({ "iss": server3.uri(), "nonce": "n" })),
            "scope": "openid profile email offline_access"
        })))
        .mount(&server3)
        .await;
    let (tx3, rx3) = oneshot::channel();
    let tx3 = std::sync::Mutex::new(Some(tx3));
    let cancel3 = CancellationToken::new();
    let h3 = tokio::spawn(async move {
        run_openai_oauth_flow(
            &endpoints3,
            &cancel3,
            move |st| {
                if let ProviderAuthStage::AwaitingBrowser { authorize_url, .. } = st
                    && let Some(t) = tx3.lock().unwrap().take()
                {
                    let _ = t.send(authorize_url);
                }
            },
            |_| {},
        )
        .await
    });
    let au3 = rx3.await.unwrap();
    let p3 = url::Url::parse(&au3).unwrap();
    let r3 = p3
        .query_pairs()
        .find(|(k, _)| k == "redirect_uri")
        .unwrap()
        .1;
    let s3 = p3.query_pairs().find(|(k, _)| k == "state").unwrap().1;
    let _ = reqwest::get(&format!("{r3}?code=c&state={s3}&client_id=dyn-2")).await;
    let err3 = h3.await.unwrap().expect_err("missing direct scope fails");
    assert!(err3.contains("chatgpt.tokens.use.direct"), "err={err3}");
}
