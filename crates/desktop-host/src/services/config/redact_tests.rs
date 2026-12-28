//! `services::config::redact` 单元测试：验证导出脱敏、保留引用/空串及回写还原与拒写守卫。

use super::*;
use zhuye_config::load_from_str;

#[test]
fn redact_and_restore_roundtrip_all_secret_fields() {
    let raw = r#"
[active]
group = "gw"

[[model_group]]
id = "gw"
endpoint = "openai"
api_key = "sk-group-plain"

[[model_group.credentials]]
label = "primary"
api_key = "sk-cred-plain"
[model_group.credentials.extra_headers]
Authorization = "Bearer hdr-secret"
X-Custom-Label = "keep-me"

[[model_group.credentials]]
label = "vault"
api_key = "secret://oauth/openai/vault"

[[model_group.credentials]]
label = "nokey"
api_key = ""

[mcp_servers.demo]
type = "http"
url = "https://mcp.example.com"
headers = { Authorization = "Bearer mcp-tok", X-Env = "prod" }
env = { GITHUB_TOKEN = "ghp_secret", API_KEY = "ak-env", APP_MODE = "hello" }

[mcp_servers.demo.oauth]
token = "oauth-tok"
client_secret = "oauth-cs"
refresh_token = "oauth-rt"

[lsp_servers.rs]
command = "rust-analyzer"
env = { MY_SECRET = "lsp-secret", RUST_LOG = "info" }

[web_search]
api_key = "brave-key"
tavily_api_key = "tvly-key"

[[web_search.backends]]
backend = "brave"
api_key = "bk-1"

[hooks.langfuse_tracker]
enabled = true
secret_key = "sk-lf-secret"

[analytics]
enabled = true
headers = { Authorization = "Bearer otel-secret", X-Team = "core" }

[subagent_models.openai]
api_key = "sk-sub-openai"

[postgres_session]
database_url = "postgres://admin:pgpass123@127.0.0.1:5432/zhuye"

[sse_redis]
redis_url = "redis://user:redispw@127.0.0.1:6379/0"
"#;
    let orig = load_from_str(raw).expect("parse fixture config");
    let redacted = redact_config(&orig);
    let dumped = toml::to_string_pretty(&redacted).expect("serialize redacted");

    for leaked in [
        "sk-group-plain",
        "sk-cred-plain",
        "hdr-secret",
        "mcp-tok",
        "ghp_secret",
        "ak-env",
        "oauth-tok",
        "oauth-cs",
        "oauth-rt",
        "lsp-secret",
        "brave-key",
        "tvly-key",
        "bk-1",
        "sk-lf-secret",
        "otel-secret",
        "sk-sub-openai",
        "pgpass123",
        "redispw",
    ] {
        assert!(!dumped.contains(leaked), "脱敏后仍泄露明文: {leaked}");
    }
    // 保留空串、secret:// 引用与非敏感配置值。
    assert!(dumped.contains("secret://oauth/openai/vault"));
    assert!(dumped.contains("keep-me"));
    assert!(dumped.contains("prod"));
    assert!(dumped.contains("hello"));
    assert!(dumped.contains("info"));
    assert!(dumped.contains("core"));
    assert!(dumped.contains("postgres://admin:<redacted>@127.0.0.1:5432/zhuye"));
    assert!(dumped.contains("redis://user:<redacted>@127.0.0.1:6379/0"));

    // 模拟用户在脱敏 TOML 上修改非敏感项后回写：所有原密钥应无损还原。
    let mut edited = load_from_str(&dumped).expect("parse redacted");
    edited.sandbox.allow_network = true;
    restore_redacted_secrets(&mut edited, &orig).expect("restore secrets");
    let mut expected = orig.clone();
    expected.sandbox.allow_network = true;
    assert_eq!(edited, expected);
}

#[test]
fn restore_rejects_unmatched_redacted_placeholder() {
    let current = ZhuyeConfig::default();
    let incoming_raw = r#"
[[model_group]]
id = "new-group"
endpoint = "openai"
api_key = "<redacted>"
"#;
    let mut parsed = load_from_str(incoming_raw).expect("parse incoming");
    let err = restore_redacted_secrets(&mut parsed, &current)
        .expect_err("无匹配原值时必须拒绝写入占位符");
    assert!(err.msg.contains("new-group"), "错误信息应指明字段: {err:?}");
}

#[test]
fn restore_allows_explicitly_replacing_secret_with_new_value() {
    let orig = load_from_str(
        r#"
[[model_group]]
id = "gw"
endpoint = "openai"
api_key = "sk-old"
"#,
    )
    .unwrap();
    let mut parsed = load_from_str(
        r#"
[[model_group]]
id = "gw"
endpoint = "openai"
api_key = "sk-new-explicit"
"#,
    )
    .unwrap();
    restore_redacted_secrets(&mut parsed, &orig).unwrap();
    assert_eq!(
        parsed.model_group[0].api_key.as_deref(),
        Some("sk-new-explicit")
    );
}

#[test]
fn redact_and_restore_covers_webhook_marketplace_proxy_and_dup_query() {
    let raw = r#"
[web_search]
proxy = "http://proxyuser:proxypw@127.0.0.1:8080"

[notifications]
webhook_url = "https://hooks.example.com/notify?token=tok-first&token=tok-second&x-api-key=qk1&passwd=pw1&mode=fast"

[plugins.marketplaces.corp]
type = "url"
url = "https://corp-user:corppw@plugins.example.com/index.json?access_key=ak1&credential=cr1"
headers = { X-Auth = "xa-secret", Proxy-Auth = "pa-secret", Private-Key = "pk-secret", Session = "sess-secret", X-Env = "keep" }
"#;
    let orig = load_from_str(raw).expect("parse extended fixture");
    let redacted = redact_config(&orig);
    let dumped = toml::to_string_pretty(&redacted).expect("serialize redacted");

    for leaked in [
        "proxypw",
        "tok-first",
        "tok-second",
        "qk1",
        "pw1",
        "corppw",
        "ak1",
        "cr1",
        "xa-secret",
        "pa-secret",
        "pk-secret",
        "sess-secret",
    ] {
        assert!(!dumped.contains(leaked), "脱敏后仍泄露明文: {leaked}");
    }
    assert!(dumped.contains("mode=fast"));
    assert!(dumped.contains("keep"));

    let mut edited = load_from_str(&dumped).expect("parse redacted");
    restore_redacted_secrets(&mut edited, &orig).expect("restore extended secrets");
    assert_eq!(edited, orig);
}
