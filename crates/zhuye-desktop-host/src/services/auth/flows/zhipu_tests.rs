//! 智谱（BigModel / Z.ai）网页授权与个人/团队套餐探测单元测试。

use serde_json::json;
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{header, header_regex, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};
use zhuye_llm::QuotaSource;

use super::{ZhipuEndpoints, run_zhipu_flow};
use crate::services::auth::ProviderAuthStage;
use crate::services::auth::catalog::ZhipuSite;

fn mock_endpoints(uri: &str) -> ZhipuEndpoints {
    ZhipuEndpoints {
        zcode_api: uri.into(),
        bigmodel_biz_api: uri.into(),
        zai_biz_api: uri.into(),
        bigmodel_coding_url: format!("{uri}/coding/cn"),
        bigmodel_api_url: format!("{uri}/paas/cn"),
        zai_coding_url: format!("{uri}/coding/global"),
        zai_api_url: format!("{uri}/paas/global"),
        poll_floor_secs: 0,
    }
}

#[tokio::test]
async fn zai_flow_exchanges_login_and_prefers_team_and_personal_coding_plans() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/v1/oauth/cli/init"))
        .and(header_regex("Authorization", r"^Bearer [0-9a-f]{64}$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 0,
            "data": {
                "flow_id": "flow-z-1",
                "authorize_url": "https://chat.z.ai/api/oauth/authorize?redirect_uri=https://zcode.z.ai/api/v1/oauth/cli/callback/zai&state=s1",
                "poll_interval_sec": 0
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v1/oauth/cli/poll/flow-z-1"))
        .and(header_regex("Authorization", r"^Bearer [0-9a-f]{64}$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "data": {
                "status": "ready",
                "token": "zcode-sess-tok",
                "user": { "email": "alice@example.com" }
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/auth/z/login"))
        .and(header("Authorization", "Bearer zcode-sess-tok"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "data": { "accessToken": "zai-biz-tok" }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/biz/customer/getCustomerInfo"))
        .and(header("Authorization", "Bearer zai-biz-tok"))
        .and(header("Set-Language", "en"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "data": {
                "organizations": [
                    {
                        "organizationId": "org-p",
                        "organizationName": "Personal",
                        "projects": [{ "projectId": "proj-p", "projectName": "Default", "projectType": 1 }]
                    },
                    {
                        "organizationId": "org-t",
                        "organizationName": "Acme Corp",
                        "projects": [{ "projectId": "proj-t", "projectName": "Core Team", "projectType": 2 }]
                    }
                ]
            }
        })))
        .mount(&server)
        .await;

    // 团队订阅详情与密钥
    Mock::given(method("GET"))
        .and(path("/api/biz/team/subscribe/product/querySubscribeDetail"))
        .and(header("Bigmodel-Organization", "org-t"))
        .and(header("Bigmodel-Project", "proj-t"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "data": {
                "status": "EFFECTIVE",
                "memberGrantStatus": "VALID",
                "productName": "GLM Coding Team Pro"
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path(
            "/api/biz/v1/organization/org-t/projects/proj-t/api_keys",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "data": [{ "name": "zcode-team-api-key", "apiKey": "teamid", "keyType": 2 }]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path(
            "/api/biz/v1/organization/org-t/projects/proj-t/api_keys/copy/teamid",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "data": { "secretKey": "teamsec" }
        })))
        .mount(&server)
        .await;

    // 个人密钥（按量计费，无个人 Coding Plan；因为团队有 Coding Plan，个人按量会被过滤收敛）
    Mock::given(method("GET"))
        .and(path(
            "/api/biz/v1/organization/org-p/projects/proj-p/api_keys",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "data": [{ "name": "zcode-api-key", "apiKey": "persid", "secretKey": "perssec" }]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/biz/subscription/list"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "data": []
        })))
        .mount(&server)
        .await;

    let cancel = CancellationToken::new();
    let mut stages = Vec::new();
    let cands = run_zhipu_flow(
        ZhipuSite::Zai,
        &mock_endpoints(&server.uri()),
        &cancel,
        |s| stages.push(s),
    )
    .await
    .expect("zai flow succeeds");

    assert!(stages.iter().any(|s| matches!(
        s,
        ProviderAuthStage::AwaitingBrowser { authorize_url, .. }
            if authorize_url.starts_with("https://chat.z.ai/api/oauth/authorize?")
                && authorize_url.contains("cli/callback/zai")
                && !authorize_url.contains("zcode://")
    )));
    assert_eq!(cands.len(), 1);
    let team = &cands[0];
    assert!(team.is_team_plan);
    assert_eq!(team.label, "alice@example.com · Core Team");
    assert_eq!(team.write.api_key, "teamid.teamsec");
    assert_eq!(
        team.write
            .extra_headers
            .get("Bigmodel-Organization")
            .map(String::as_str),
        Some("org-t")
    );
    assert_eq!(
        team.write.quota.as_ref().and_then(|q| q.check_via),
        Some(QuotaSource::Zhipu)
    );
}

#[tokio::test]
async fn bigmodel_personal_payg_falls_back_to_balance_and_surfaces_403_copy_error() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/v1/oauth/cli/init"))
        .and(header_regex("Authorization", r"^Bearer [0-9a-f]{64}$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 0,
            "data": { "flow_id": "bm-1", "authorize_url": "https://bigmodel.cn/auth", "poll_interval_sec": 0 }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v1/oauth/cli/poll/bm-1"))
        .and(header_regex("Authorization", r"^Bearer [0-9a-f]{64}$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 0,
            "data": {
                "status": "completed",
                "bigmodel": { "accessToken": "bm-token" },
                "user": { "email": "13800001234@phone.local" }
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/biz/customer/getCustomerInfo"))
        .and(header("Authorization", "bm-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "data": {
                "organizations": [{
                    "organizationId": "org-1",
                    "projects": [{ "projectId": "proj-1", "projectType": 1 }]
                }]
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path(
            "/api/biz/v1/organization/org-1/projects/proj-1/api_keys",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "data": [{ "name": "zcode-api-key", "apiKey": "only-id" }]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path(
            "/api/biz/v1/organization/org-1/projects/proj-1/api_keys/copy/only-id",
        ))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;

    let cancel = CancellationToken::new();
    let err = run_zhipu_flow(
        ZhipuSite::BigModel,
        &mock_endpoints(&server.uri()),
        &cancel,
        |_| {},
    )
    .await
    .expect_err("403 copy must fail with Chinese message");
    assert!(err.contains("403"), "err={err}");

    // 将 copy 替换为正常返回并校验按量余额路径
    let server2 = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/oauth/cli/init"))
        .and(header_regex("Authorization", r"^Bearer [0-9a-f]{64}$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 0,
            "data": { "flow_id": "bm-2", "authorize_url": "https://bigmodel.cn/auth", "poll_interval_sec": 0 }
        })))
        .mount(&server2)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/oauth/cli/poll/bm-2"))
        .and(header_regex("Authorization", r"^Bearer [0-9a-f]{64}$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 0,
            "data": {
                "status": "ready",
                "bigmodel": { "access_token": "bm-tok-2" },
                "user": { "email": "13800001234@phone.local" }
            }
        })))
        .mount(&server2)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/biz/customer/getCustomerInfo"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "data": { "organizations": [{ "organizationId": "o1", "projects": [{ "projectId": "p1", "projectType": 1 }] }] }
        })))
        .mount(&server2)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/biz/v1/organization/o1/projects/p1/api_keys"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "data": []
        })))
        .mount(&server2)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/biz/v1/organization/o1/projects/p1/api_keys"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "data": { "name": "zcode-api-key", "apiKey": "newid", "secretKey": "newsec" }
        })))
        .mount(&server2)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/biz/subscription/list"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "data": []
        })))
        .mount(&server2)
        .await;

    let mut stages2 = Vec::new();
    let cands = run_zhipu_flow(
        ZhipuSite::BigModel,
        &mock_endpoints(&server2.uri()),
        &cancel,
        |s| stages2.push(s),
    )
    .await
    .expect("create payg key succeeds");
    assert!(stages2.iter().any(|s| matches!(
        s,
        ProviderAuthStage::AwaitingBrowser { authorize_url, .. }
            if authorize_url.starts_with("https://bigmodel.cn/auth?redirect=")
                && authorize_url.contains("cli%2Fcallback%2Fbigmodel")
                && !authorize_url.contains("zcode://")
    )));
    assert_eq!(cands.len(), 1);
    assert_eq!(cands[0].label, "13800001234");
    assert!(!cands[0].is_coding_plan);
    assert!(cands[0].write.group_base_url_override.is_none());
    assert_eq!(
        cands[0].write.quota.as_ref().and_then(|q| q.check_via),
        Some(QuotaSource::ZhipuBalance)
    );
}

#[tokio::test]
async fn zhipu_poll_400_fails_fast_without_retrying() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/oauth/cli/init"))
        .and(header_regex("Authorization", r"^Bearer [0-9a-f]{64}$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 0,
            "data": { "flow_id": "bad-flow", "authorize_url": "https://bigmodel.cn/auth", "poll_interval_sec": 0 }
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/oauth/cli/poll/bad-flow"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "code": 3004,
            "msg": "invalid_flow"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let cancel = CancellationToken::new();
    let err = run_zhipu_flow(
        ZhipuSite::BigModel,
        &mock_endpoints(&server.uri()),
        &cancel,
        |_| {},
    )
    .await
    .expect_err("400 invalid_flow must fail immediately");
    assert!(
        err.contains("invalid_flow") && err.contains("400"),
        "err={err}"
    );
}
