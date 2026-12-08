//! GitHub Copilot Device Flow、OpenRouter PKCE 与多账号凭据池宿主集成测试。

use std::sync::Arc;

use serde_json::json;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};
use zhuye_config::{CredentialConfig, ModelGroupSection, ZhuyeConfig};
use zhuye_llm::QuotaSource;
use zhuye_secrets::{OAuthSecretKind, SECRET_URI_PREFIX};

use super::catalog::AuthMethodKind;
use super::flows::copilot::{CopilotEndpoints, run_copilot_device_flow};
use super::flows::openrouter::{OpenRouterEndpoints, run_openrouter_pkce_flow};
use super::{
    AUTH_FLOWS, AuthFlowEntry, ProviderAuthStage, ProviderAuthStatus, cancel_provider_auth,
    commit_authorized_credentials, confirm_provider_auth_candidates, poll_provider_auth,
    remove_group_credential, set_preferred_credential, submit_provider_auth_callback,
};
use crate::services::config;
use crate::services::models::ModelProvidersUiCatalog;
use crate::state::MinimalAgent;

#[tokio::test]
async fn copilot_device_flow_handles_slow_down_and_ghe_endpoints() {
    let ghe = CopilotEndpoints::for_host(Some("acme.ghe.com"));
    assert_eq!(
        ghe.device_code_url,
        "https://acme.ghe.com/login/device/code"
    );
    assert_eq!(ghe.default_api_base, "https://copilot-api.acme.ghe.com");

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/login/device/code"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "device_code": "dc-1",
            "user_code": "ABCD-1234",
            "verification_uri": "https://github.com/login/device",
            "expires_in": 900,
            "interval": 0
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/login/oauth/access_token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "error": "authorization_pending"
        })))
        .up_to_n_times(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/login/oauth/access_token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "ghu_copilot_test"
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/user"))
        .and(header("Authorization", "token ghu_copilot_test"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "login": "octocat" })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/copilot_internal/v2/token"))
        .and(header("Authorization", "token ghu_copilot_test"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "token": "tid=copilot-session",
            "endpoints": { "api": format!("{}/copilot-api", server.uri()) }
        })))
        .mount(&server)
        .await;

    let endpoints = CopilotEndpoints {
        host: "github.com".into(),
        device_code_url: format!("{}/login/device/code", server.uri()),
        access_token_url: format!("{}/login/oauth/access_token", server.uri()),
        user_url: format!("{}/user", server.uri()),
        copilot_token_url: format!("{}/copilot_internal/v2/token", server.uri()),
        default_api_base: server.uri(),
        poll_floor_secs: 0,
    };

    let mut saw_code = None;
    let cancel = CancellationToken::new();
    let cand = run_copilot_device_flow(&endpoints, &cancel, |st| {
        if let ProviderAuthStage::AwaitingDeviceCode { user_code, .. } = st {
            saw_code = Some(user_code);
        }
    })
    .await
    .expect("copilot device flow succeeds");

    assert_eq!(saw_code.as_deref(), Some("ABCD-1234"));
    assert_eq!(cand.label, "octocat");
    assert_eq!(cand.write.auth_mode.as_deref(), Some("oauth_copilot"));
    assert!(cand.write.api_key.starts_with(SECRET_URI_PREFIX));
    let (_, payload) = cand.write.oauth_secret.expect("copilot payload");
    assert_eq!(payload.kind, OAuthSecretKind::GitHubCopilot);
    assert_eq!(payload.access_token, "ghu_copilot_test");
}

#[tokio::test]
async fn openrouter_pkce_flow_and_host_credential_pool_actions() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/auth/keys"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "key": "sk-or-v1-abc" })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/auth/key"))
        .and(header("Authorization", "Bearer sk-or-v1-abc"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "data": { "label": "or-pro" } })),
        )
        .mount(&server)
        .await;

    let endpoints = OpenRouterEndpoints {
        auth_url: format!("{}/auth", server.uri()),
        exchange_url: format!("{}/api/v1/auth/keys", server.uri()),
        key_info_url: format!("{}/api/v1/auth/key", server.uri()),
        default_base_url: format!("{}/api/v1", server.uri()),
    };

    let (lb_tx, lb_rx) = oneshot::channel();
    let lb_tx = std::sync::Mutex::new(Some(lb_tx));
    let cancel = CancellationToken::new();
    let handle = tokio::spawn(async move {
        run_openrouter_pkce_flow(
            &endpoints,
            &cancel,
            |_| {},
            move |lb| {
                if let Some(tx) = lb_tx.lock().unwrap().take() {
                    let _ = tx.send(lb);
                }
            },
        )
        .await
    });

    let lb = lb_rx.await.unwrap();
    let flow_id = "test-flow-or-pasted".to_string();
    AUTH_FLOWS.write().insert(
        flow_id.clone(),
        Arc::new(AuthFlowEntry {
            group_id: "openrouter".into(),
            preset_id: None,
            zh_cn: true,
            cancel: CancellationToken::new(),
            status: parking_lot::Mutex::new(ProviderAuthStatus {
                flow_id: flow_id.clone(),
                group_id: "openrouter".into(),
                method: AuthMethodKind::OpenRouterPkce,
                state: ProviderAuthStage::Initializing,
            }),
            loopback: parking_lot::Mutex::new(Some(lb.clone())),
            pending_candidates: parking_lot::Mutex::new(Vec::new()),
        }),
    );

    submit_provider_auth_callback(&flow_id, &format!("{}?code=or-code-1", lb.redirect_uri()))
        .expect("submit pasted url succeeds");
    cancel_provider_auth(&flow_id);
    assert!(matches!(
        poll_provider_auth(&flow_id).unwrap().state,
        ProviderAuthStage::Canceled
    ));
    AUTH_FLOWS.write().remove(&flow_id);

    let cand = handle.await.unwrap().expect("openrouter flow succeeds");
    assert_eq!(cand.label, "or-pro");
    assert_eq!(cand.write.api_key, "sk-or-v1-abc");
    assert_eq!(
        cand.write.quota.as_ref().and_then(|q| q.check_via),
        Some(QuotaSource::Openrouter)
    );

    // 宿主层提交、设为优先与移除凭据全流程
    let agent = MinimalAgent::new_empty_isolated();
    let mut cfg = ZhuyeConfig::default();
    cfg.model_group.push(ModelGroupSection {
        id: "openrouter".into(),
        api_key: Some("legacy-or-key".into()),
        base_url: Some("https://openrouter.ai/api/v1".into()),
        endpoint: "openai".into(),
        model: Some("openai/gpt-4o".into()),
        ..Default::default()
    });
    config::save_config_and_catalog(&agent, cfg, ModelProvidersUiCatalog::default())
        .await
        .expect("save seed config");

    // 模拟多候选项手动确认写入
    let cand2 = {
        let mut c = cand.clone();
        c.candidate_id = "c2".into();
        c.write.label = "second@or".into();
        c.write.api_key = "sk-or-v1-second".into();
        c
    };
    let flow2 = "test-flow-confirm".to_string();
    AUTH_FLOWS.write().insert(
        flow2.clone(),
        Arc::new(AuthFlowEntry {
            group_id: "openrouter".into(),
            preset_id: None,
            zh_cn: true,
            cancel: CancellationToken::new(),
            status: parking_lot::Mutex::new(ProviderAuthStatus {
                flow_id: flow2.clone(),
                group_id: "openrouter".into(),
                method: AuthMethodKind::OpenRouterPkce,
                state: ProviderAuthStage::Initializing,
            }),
            loopback: parking_lot::Mutex::new(None),
            pending_candidates: parking_lot::Mutex::new(vec![cand2]),
        }),
    );
    let confirmed = confirm_provider_auth_candidates(&agent, &flow2, &["c2".into()])
        .await
        .expect("confirm candidate succeeds");
    AUTH_FLOWS.write().remove(&flow2);
    assert!(matches!(
        confirmed.state,
        ProviderAuthStage::Succeeded { .. }
    ));

    commit_authorized_credentials(&agent, "openrouter", None, &[cand.write], true)
        .await
        .expect("commit or-pro");

    set_preferred_credential(&agent, "openrouter", "or-pro")
        .await
        .expect("set preferred");
    let (loaded, _) = config::load_config_and_catalog(&agent);
    assert_eq!(loaded.active.group.as_deref(), Some("openrouter"));
    assert_eq!(loaded.active.credential.as_deref(), Some("or-pro"));
    let grp = loaded
        .model_group
        .iter()
        .find(|g| g.id == "openrouter")
        .unwrap();
    assert!(grp.credentials.iter().any(|c| c.label == "or-pro"));

    remove_group_credential(&agent, "openrouter", "default")
        .await
        .expect("remove default");
    let (loaded2, _) = config::load_config_and_catalog(&agent);
    let grp2 = loaded2
        .model_group
        .iter()
        .find(|g| g.id == "openrouter")
        .unwrap();
    assert!(grp2.credentials.iter().all(|c| c.label != "default"));
    // 校验 `CredentialConfig` 导出字段类型
    let _: fn(&CredentialConfig) -> &str = |c| c.label.as_str();
}
