//! 小米 MiMo 长轮询网页登录流程单元测试。

use serde_json::json;
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};
use zhuye_secrets::OAuthSecretKind;

use super::{MimoEndpoints, run_mimo_flow};
use crate::services::auth::ProviderAuthStage;

#[tokio::test]
async fn mimo_long_poll_flow_exchanges_cookies_for_app_session() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/user/xiaomi/me"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({
                    "code": 0,
                    "data": { "userId": "88001122", "region": "SGP" }
                }))
                .insert_header("Set-Cookie", "serviceToken=st-secret; Path=/"),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/longPolling/loginUrl"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            "&&&START&&&{}",
            json!({
                "code": 0,
                "loginUrl": format!("{}/qr", server.uri()),
                "lp": format!("{}/lp", server.uri()),
                "timeout": 300
            })
        )))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/lp"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "userId": "88001122",
            "cUserId": "cu-1",
            "passToken": "pass-tok-1"
        })))
        .mount(&server)
        .await;

    let endpoints = MimoEndpoints {
        account_base: server.uri(),
        sgp_base: format!("{}/api", server.uri()),
        ru_base: format!("{}/api", server.uri()),
        in_base: format!("{}/api", server.uri()),
        platform_base: server.uri(),
        poll_interval_secs: 0,
    };

    let cancel = CancellationToken::new();
    let mut stages = Vec::new();
    let cands = run_mimo_flow(&endpoints, &cancel, |s| stages.push(s))
        .await
        .expect("mimo flow succeeds");

    assert!(stages.iter().any(|s| matches!(
        s,
        ProviderAuthStage::AwaitingBrowser { authorize_url, .. } if authorize_url.ends_with("/qr")
    )));
    assert_eq!(cands.len(), 1);
    assert_eq!(cands[0].write.auth_mode.as_deref(), Some("oauth_mimo"));
    let (_, payload) = cands[0].write.oauth_secret.clone().unwrap();
    assert_eq!(payload.kind, OAuthSecretKind::XiaomiMimo);
    assert!(payload.access_token.contains("serviceToken=st-secret"));
}
