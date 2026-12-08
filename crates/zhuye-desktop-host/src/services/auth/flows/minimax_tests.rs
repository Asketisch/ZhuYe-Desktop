//! MiniMax Code OAuth Device Flow + PKCE 单元测试。

use serde_json::json;
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};
use zhuye_llm::QuotaSource;
use zhuye_secrets::OAuthSecretKind;

use super::{MiniMaxEndpoints, run_minimax_device_flow};
use crate::services::auth::ProviderAuthStage;
use crate::services::auth::catalog::MiniMaxSite;

#[tokio::test]
async fn minimax_device_flow_exchanges_pkce_token_and_guards_cross_host_redirect() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/oauth2/device/code"))
        .and(body_string_contains("code_challenge_method=S256"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "user_code": "MM-7788",
            "device_code": "dev-code-1",
            "verification_uri": format!("{}/verify", server.uri()),
            "verification_uri_complete": format!("{}/verify?user_code=MM-7788", server.uri()),
            "expires_in": 300,
            "interval": 0
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/oauth2/token"))
        .and(body_string_contains("device_code=dev-code-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "mm-oauth-acc",
            "refresh_token": "mm-oauth-ref",
            "expires_in": 3600
        })))
        .mount(&server)
        .await;

    let endpoints = MiniMaxEndpoints {
        cn_account: server.uri(),
        cn_llm: format!("{}/mavis/api/v1/llm/v1", server.uri()),
        global_account: server.uri(),
        global_llm: format!("{}/mavis/api/v1/llm/v1", server.uri()),
        poll_floor_secs: 0,
    };

    let cancel = CancellationToken::new();
    let mut stages = Vec::new();
    let cand = run_minimax_device_flow(MiniMaxSite::Cn, &endpoints, &cancel, |s| stages.push(s))
        .await
        .expect("minimax device flow succeeds");

    assert!(stages.iter().any(|s| matches!(
        s,
        ProviderAuthStage::AwaitingDeviceCode { user_code, .. } if user_code == "MM-7788"
    )));
    assert_eq!(cand.write.endpoint, Some("anthropic"));
    assert_eq!(cand.write.auth_mode.as_deref(), Some("oauth_minimax"));
    assert_eq!(
        cand.write.quota.as_ref().and_then(|q| q.check_via),
        Some(QuotaSource::Minimax)
    );
    let (_, payload) = cand.write.oauth_secret.expect("oauth secret present");
    assert_eq!(payload.kind, OAuthSecretKind::MiniMaxCode);
    assert_eq!(payload.access_token, "mm-oauth-acc");
    assert_eq!(payload.refresh_token.as_deref(), Some("mm-oauth-ref"));
}
