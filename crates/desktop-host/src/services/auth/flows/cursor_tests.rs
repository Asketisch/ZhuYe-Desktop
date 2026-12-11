//! Cursor 网页 PKCE 登录授权单元测试。

use serde_json::json;
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};
use zhuye_secrets::OAuthSecretKind;

use super::{CursorEndpoints, run_cursor_flow};
use crate::services::auth::ProviderAuthStage;

#[tokio::test]
async fn cursor_browser_pkce_flow_polls_token_and_fetches_account_info() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/auth/poll"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "accessToken": "cursor-jwt-acc",
            "refreshToken": "cursor-ref"
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/aiserver.v1.DashboardService/GetMe"))
        .and(header("Authorization", "Bearer cursor-jwt-acc"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "email": "dev@cursor.sh"
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/aiserver.v1.DashboardService/GetPlanInfo"))
        .and(header("Authorization", "Bearer cursor-jwt-acc"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "planInfo": { "planName": "Pro" }
        })))
        .mount(&server)
        .await;

    let endpoints = CursorEndpoints {
        website: server.uri(),
        api_base: server.uri(),
        poll_floor_secs: 0,
    };

    let cancel = CancellationToken::new();
    let mut stages = Vec::new();
    let cand = run_cursor_flow(&endpoints, &cancel, |s| stages.push(s))
        .await
        .expect("cursor flow succeeds");

    assert!(stages.iter().any(|s| matches!(
        s,
        ProviderAuthStage::AwaitingBrowser { authorize_url, .. }
            if authorize_url.contains("/loginDeepControl") && authorize_url.contains("redirectTarget=cli")
    )));
    assert_eq!(cand.label, "dev@cursor.sh");
    assert_eq!(cand.plan_name, "Pro");
    assert_eq!(cand.write.endpoint, Some("cursor"));
    assert_eq!(cand.write.auth_mode.as_deref(), Some("oauth_cursor"));
    let (_, payload) = cand.write.oauth_secret.expect("oauth secret present");
    assert_eq!(payload.kind, OAuthSecretKind::Cursor);
    assert_eq!(payload.access_token, "cursor-jwt-acc");
}
