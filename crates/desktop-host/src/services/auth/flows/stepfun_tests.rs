//! 阶跃星辰（StepFun / StepCode）网页登录授权单元测试。

use serde_json::json;
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{header, header_regex, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};
use zhuye_llm::QuotaSource;

use super::{StepFunEndpoints, run_stepfun_flow};
use crate::services::auth::ProviderAuthStage;
use crate::services::auth::catalog::StepFunSite;

#[tokio::test]
async fn stepfun_cn_browser_flow_exchanges_step_plan_key_with_client_headers() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/stdhttp/v1/cli-login/init"))
        .and(header_regex("Authorization", r"^Bearer [0-9a-f]{64}$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "flow_id": "step-flow-1",
            "poll_interval_sec": 0,
            "expires_at": 1999999999u64
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/stdhttp/v1/cli-login/poll/step-flow-1"))
        .and(header_regex("Authorization", r"^Bearer [0-9a-f]{64}$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "state": "ready",
            "uid": "u-step-88",
            "credential": { "api_key": "step-live-key" }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/step_plan/v1/usage"))
        .and(header("Authorization", "Bearer step-live-key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "plan": { "family": "step_plan", "name": "Step Plan Pro" },
            "quota": { "allowed": true }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/v1/accounts"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;

    let endpoints = StepFunEndpoints {
        cn_auth_base: server.uri(),
        cn_plan_base: format!("{}/step_plan/v1", server.uri()),
        cn_payg_base: format!("{}/v1", server.uri()),
        global_auth_base: server.uri(),
        global_plan_base: format!("{}/step_plan/v1", server.uri()),
        global_payg_base: format!("{}/v1", server.uri()),
        poll_floor_secs: 0,
    };

    let cancel = CancellationToken::new();
    let mut stages = Vec::new();
    let cands = run_stepfun_flow(StepFunSite::Cn, &endpoints, &cancel, |s| stages.push(s))
        .await
        .expect("stepfun flow succeeds");

    assert!(stages.iter().any(|s| matches!(
        s,
        ProviderAuthStage::AwaitingBrowser { authorize_url, .. }
            if authorize_url.ends_with("/cli-login-remote?flow_id=step-flow-1")
    )));
    assert_eq!(cands.len(), 1);
    assert_eq!(cands[0].write.api_key, "step-live-key");
    assert_eq!(cands[0].write.label, "u-step-88");
    assert_eq!(
        cands[0]
            .write
            .extra_headers
            .get("x-step-client")
            .map(String::as_str),
        Some("stepcode-desktop")
    );
    assert_eq!(
        cands[0].write.quota.as_ref().and_then(|q| q.check_via),
        Some(QuotaSource::Stepfun)
    );
}
