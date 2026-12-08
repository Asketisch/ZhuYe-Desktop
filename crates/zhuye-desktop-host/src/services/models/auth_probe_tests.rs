//! `auth_probe` 单元测试：验证 OAuth / Direct Responses / Copilot / 团队请求头探测路径。

use std::collections::BTreeMap;

use serde_json::json;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};
use zhuye_config::{CredentialConfig, ModelGroupSection, QuotaConfig, ZhuyeConfig};
use zhuye_llm::QuotaSource;
use zhuye_secrets::{OAuthSecretKind, OAuthSecretPayload, SecretStore, format_secret_uri};

use super::{list_group_models, query_group_credential_quota, test_group_connection};
use crate::services::config;
use crate::services::models::{ApiFormat, ModelProvidersUiCatalog};
use crate::state::MinimalAgent;

#[tokio::test]
async fn copilot_and_openai_direct_probes_work_via_secret_store() {
    let agent = MinimalAgent::new_empty_isolated();
    let server = MockServer::start().await;

    let store = SecretStore::open(zhuye_config::default_secrets_dir()).expect("open secrets");
    store
        .set_oauth(
            "oauth/copilot/test1",
            &OAuthSecretPayload {
                kind: OAuthSecretKind::GitHubCopilot,
                access_token: "ghu_seed".into(),
                refresh_token: None,
                id_token: None,
                expires_at_unix: None,
                client_id: None,
                host_id: Some("github.com".into()),
                account_id: Some("octocat".into()),
                label: Some("octocat".into()),
                plan: None,
                scopes: vec![],
                endpoints: BTreeMap::from([
                    (
                        "token_url".into(),
                        format!("{}/copilot_internal/v2/token", server.uri()),
                    ),
                    ("api_base".into(), format!("{}/cp-api", server.uri())),
                ]),
                extra: BTreeMap::new(),
            },
        )
        .unwrap();

    store
        .set_oauth(
            "oauth/openai/test1",
            &OAuthSecretPayload {
                kind: OAuthSecretKind::OpenAIChatGpt,
                access_token: "at_chatgpt_direct".into(),
                refresh_token: Some("rt_chatgpt".into()),
                id_token: None,
                expires_at_unix: Some(chrono::Utc::now().timestamp() + 3600),
                client_id: Some("dyn-1".into()),
                host_id: None,
                account_id: Some("acc-direct-1".into()),
                label: Some("me@openai.com".into()),
                plan: Some("plus".into()),
                scopes: vec!["chatgpt.tokens.use.direct".into()],
                endpoints: BTreeMap::from([
                    ("token_url".into(), format!("{}/oauth/token", server.uri())),
                    ("api_base".into(), server.uri()),
                ]),
                extra: BTreeMap::new(),
            },
        )
        .unwrap();

    // Copilot token exchange + 无 `/v1` 路径的 /models 与 /chat/completions
    Mock::given(method("GET"))
        .and(path("/copilot_internal/v2/token"))
        .and(header("Authorization", "token ghu_seed"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "token": "cp-session-1",
            "expires_at": chrono::Utc::now().timestamp() + 1800,
            "endpoints": { "api": format!("{}/cp-api", server.uri()) }
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/cp-api/models"))
        .and(header("Authorization", "Bearer cp-session-1"))
        .and(header("Copilot-Integration-Id", "vscode-chat"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{ "id": "gpt-4.1" }]
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/cp-api/chat/completions"))
        .and(header("Authorization", "Bearer cp-session-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "choices": [{ "message": { "content": "hi copilot" } }]
        })))
        .mount(&server)
        .await;

    // OpenAI Direct `/v1/responses` SSE 测试（验证 store=false, stream=true, Bearer auth）
    Mock::given(method("POST"))
        .and(path("/v1/responses"))
        .and(header("Authorization", "Bearer at_chatgpt_direct"))
        .respond_with(|req: &wiremock::Request| {
            let v: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
            assert_eq!(v["store"], false);
            assert_eq!(v["stream"], true);
            ResponseTemplate::new(200).set_body_raw(
                "data: {\"type\":\"response.output_text.delta\",\"delta\":\"hello direct\"}\n\ndata: [DONE]\n\n",
                "text/event-stream",
            )
        })
        .mount(&server)
        .await;

    // 智谱团队 Coding Plan 配额探测携带 Bigmodel-Organization / Bigmodel-Project 与 ?type=2
    Mock::given(method("GET"))
        .and(path("/api/monitor/usage/quota/limit"))
        .and(query_param("type", "2"))
        .and(header("Bigmodel-Organization", "org-t"))
        .and(header("Bigmodel-Project", "proj-t"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "data": {
                "limits": [
                    { "type": "CREDIT_LIMIT", "percentage": 40 }
                ]
            }
        })))
        .mount(&server)
        .await;

    let mut cfg = ZhuyeConfig::default();
    cfg.model_group.push(ModelGroupSection {
        id: "github-copilot".into(),
        endpoint: "openai".into(),
        base_url: Some(format!("{}/cp-api", server.uri())),
        credentials: vec![CredentialConfig {
            label: "octocat".into(),
            api_key: format_secret_uri("oauth/copilot/test1"),
            auth_mode: Some("oauth_copilot".into()),
            ..Default::default()
        }],
        ..Default::default()
    });
    cfg.model_group.push(ModelGroupSection {
        id: "openai".into(),
        endpoint: "openai".into(),
        base_url: Some(server.uri()),
        responses_api: true,
        credentials: vec![CredentialConfig {
            label: "me@openai.com".into(),
            api_key: format_secret_uri("oauth/openai/test1"),
            auth_mode: Some("oauth_openai".into()),
            ..Default::default()
        }],
        ..Default::default()
    });
    cfg.model_group.push(ModelGroupSection {
        id: "zhipu".into(),
        endpoint: "openai".into(),
        base_url: Some(format!("{}/api/coding/paas/v4", server.uri())),
        credentials: vec![CredentialConfig {
            label: "team-seat".into(),
            api_key: "team-key.sec".into(),
            quota: Some(QuotaConfig {
                window_secs: 18000,
                max_tokens: 0,
                check_via: Some(QuotaSource::Zhipu),
            }),
            extra_headers: BTreeMap::from([
                ("Bigmodel-Organization".into(), "org-t".into()),
                ("Bigmodel-Project".into(), "proj-t".into()),
            ]),
            ..Default::default()
        }],
        ..Default::default()
    });
    config::save_config_and_catalog(&agent, cfg, ModelProvidersUiCatalog::default())
        .await
        .unwrap();

    let models = list_group_models(&agent, "github-copilot", "", "", ApiFormat::OpenAiChat)
        .await
        .expect("copilot list models");
    assert_eq!(models.models[0].id, "gpt-4.1");

    let cp_reply = test_group_connection(
        &agent,
        "github-copilot",
        "",
        "",
        ApiFormat::OpenAiChat,
        "gpt-4.1",
    )
    .await
    .expect("copilot chat test");
    assert_eq!(cp_reply.reply, "hi copilot");

    let direct_reply = test_group_connection(
        &agent,
        "openai",
        "",
        "",
        ApiFormat::OpenAiResponses,
        "gpt-5.4",
    )
    .await
    .expect("openai direct responses test");
    assert_eq!(direct_reply.reply, "hello direct");

    let quota = query_group_credential_quota(&agent, "zhipu", "team-seat")
        .await
        .expect("zhipu team quota query");
    assert!(quota.success);
    assert_eq!(quota.utilization, Some(40.0));
}

#[tokio::test]
async fn minimax_oauth_list_models_falls_back_anonymously_when_mavis_rejects_bearer() {
    let agent = MinimalAgent::new_empty_isolated();
    let server = MockServer::start().await;

    let store = SecretStore::open(zhuye_config::default_secrets_dir()).expect("open secrets");
    store
        .set_oauth(
            "oauth/minimax/test-1",
            &OAuthSecretPayload {
                kind: OAuthSecretKind::MiniMaxCode,
                access_token: "mm_tok_1".into(),
                refresh_token: Some("mm_ref_1".into()),
                id_token: None,
                expires_at_unix: Some(chrono::Utc::now().timestamp() + 3600),
                client_id: Some("mcode-public".into()),
                host_id: Some("cn".into()),
                account_id: Some("mm-u1".into()),
                label: Some("MiniMax 国内".into()),
                plan: Some("MiniMax Code".into()),
                scopes: vec![],
                endpoints: BTreeMap::from([("api_base".into(), server.uri())]),
                extra: BTreeMap::new(),
            },
        )
        .unwrap();

    // 携带 Bearer 令牌首次被拒 401，回退匿名请求成功返回 Mavis 模型目录
    Mock::given(method("GET"))
        .and(path("/mavis/api/v1/models"))
        .and(header("Authorization", "Bearer mm_tok_1"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/mavis/api/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "providers": [{
                "providerId": "minimax",
                "config": {
                    "models": {
                        "MiniMax-M3": {
                            "name": "M3",
                            "attachment": true,
                            "reasoning": true,
                            "limit": { "context": 512000, "output": 128000 }
                        },
                        "MiniMax-M4": {
                            "name": "M4",
                            "attachment": true,
                            "reasoning": true,
                            "limit": { "context": 1048536, "output": 262144 }
                        }
                    }
                }
            }]
        })))
        .mount(&server)
        .await;

    let mut cfg = ZhuyeConfig::default();
    cfg.model_group.push(ModelGroupSection {
        id: "minimax-m".into(),
        endpoint: "anthropic".into(),
        base_url: Some(format!("{}/mavis/api/v1/llm/v1", server.uri())),
        credentials: vec![CredentialConfig {
            label: "MiniMax 国内".into(),
            api_key: format_secret_uri("oauth/minimax/test-1"),
            auth_mode: Some("oauth_minimax".into()),
            ..Default::default()
        }],
        ..Default::default()
    });
    config::save_config_and_catalog(&agent, cfg, ModelProvidersUiCatalog::default())
        .await
        .unwrap();

    let res = list_group_models(&agent, "minimax-m", "", "", ApiFormat::AnthropicMessages)
        .await
        .expect("minimax list models succeeds");
    assert_eq!(res.endpoint, "anthropic");
    let ids: Vec<&str> = res.models.iter().map(|m| m.id.as_str()).collect();
    assert!(ids.contains(&"MiniMax-M3"), "ids={ids:?}");
    assert!(ids.contains(&"MiniMax-M4"), "ids={ids:?}");
}
