//! `services/config` 单元测试 —— 配额来源映射与模型切换写回层级验证。

use super::*;

#[test]
fn check_via_routes_to_provider_or_error() {
    for ok in ["kimi", "zhipu", "minimax", "zenmux"] {
        assert!(
            make_quota_provider(ok).is_ok(),
            "{ok} should map to a provider"
        );
    }
    for unsupported in ["volcengine", "anthropic_usage", "open_a_i_usage"] {
        let Err(err) = make_quota_provider(unsupported) else {
            panic!("{unsupported} should not map to a provider yet");
        };
        assert!(err.msg.contains("not implemented"), "{err:?}");
    }
    assert!(make_quota_provider("openai_usage").is_err());
    assert!(make_quota_provider("open_ai_usage").is_err());
    assert!(make_quota_provider("").is_err());
    assert!(make_quota_provider("nonsense").is_err());
}

#[test]
fn apply_model_switch_pins_credential_and_writes_entry_model() {
    let toml = r#"
        [[model_group]]
        id = "anthropic"
        endpoint = "anthropic"
        api_key = "sk-top"

        [[model_group.credentials]]
        label = "MiniMax"
        api_key = "sk-mm"

        [active]
        group = "anthropic"
    "#;
    let mut cfg = zhuye_config::load_from_str(toml).unwrap();
    apply_model_switch(&mut cfg, "anthropic", "MiniMax-M3", Some("MiniMax")).unwrap();
    assert_eq!(cfg.active.group.as_deref(), Some("anthropic"));
    assert_eq!(cfg.active.credential.as_deref(), Some("MiniMax"));
    let entry = cfg.model_group[0].credentials[0].model.as_deref();
    assert_eq!(entry, Some("MiniMax-M3"));
    assert_eq!(
        cfg.resolved_model_spec().as_deref(),
        Some("anthropic/MiniMax-M3")
    );
}

#[test]
fn apply_model_switch_default_label_falls_back_to_group_model() {
    let toml = r#"
        [[model_group]]
        id = "anthropic"
        endpoint = "anthropic"
        api_key = "sk-top"

        [active]
        group = "anthropic"
    "#;
    let mut cfg = zhuye_config::load_from_str(toml).unwrap();
    apply_model_switch(&mut cfg, "anthropic", "glm-4.6", Some("default")).unwrap();
    assert_eq!(cfg.active.credential.as_deref(), Some("default"));
    assert_eq!(cfg.model_group[0].model.as_deref(), Some("glm-4.6"));
    assert_eq!(
        cfg.resolved_model_spec().as_deref(),
        Some("anthropic/glm-4.6")
    );
}

#[test]
fn apply_model_switch_without_label_is_unpinned_group_model() {
    let toml = r#"
        [[model_group]]
        id = "openai"
        endpoint = "openai"

        [active]
        group = "openai"
    "#;
    let mut cfg = zhuye_config::load_from_str(toml).unwrap();
    apply_model_switch(&mut cfg, "openai", "gpt-4o", None).unwrap();
    assert_eq!(cfg.active.credential, None);
    assert_eq!(cfg.model_group[0].model.as_deref(), Some("gpt-4o"));
    assert_eq!(cfg.resolved_model_spec().as_deref(), Some("openai/gpt-4o"));
}

#[test]
fn apply_model_switch_rejects_unknown_label() {
    let toml = r#"
        [[model_group]]
        id = "anthropic"
        endpoint = "anthropic"
        api_key = "sk-top"

        [active]
        group = "anthropic"
    "#;
    let mut cfg = zhuye_config::load_from_str(toml).unwrap();
    let err = apply_model_switch(&mut cfg, "anthropic", "m", Some("ghost")).unwrap_err();
    assert!(err.msg.contains("ghost"), "{err:?}");
}

#[test]
fn apply_model_switch_empty_model_clears_override() {
    let toml = r#"
        [[model_group]]
        id = "anthropic"
        endpoint = "anthropic"

        [[model_group.credentials]]
        label = "MiniMax"
        api_key = "sk-mm"
        model = "old-model"

        [active]
        group = "anthropic"
        credential = "MiniMax"
    "#;
    let mut cfg = zhuye_config::load_from_str(toml).unwrap();
    apply_model_switch(&mut cfg, "anthropic", "  ", Some("MiniMax")).unwrap();
    assert_eq!(cfg.active.credential.as_deref(), Some("MiniMax"));
    assert_eq!(cfg.model_group[0].credentials[0].model, None);
    assert_eq!(cfg.resolved_model_spec(), None);
}

#[test]
fn apply_model_switch_group_writes_group_model() {
    let toml = r#"
        [[model_group]]
        id = "my-glm"
        endpoint = "openai"
        base_url = "https://open.bigmodel.cn/api/paas/v4"
    "#;
    let mut cfg = zhuye_config::load_from_str(toml).unwrap();
    apply_model_switch(&mut cfg, "my-glm", "GLM-5.3-Flash", None).unwrap();
    assert_eq!(cfg.active.group.as_deref(), Some("my-glm"));
    assert_eq!(cfg.active.credential, None);
    assert_eq!(cfg.model_group[0].model.as_deref(), Some("GLM-5.3-Flash"));
    assert_eq!(
        cfg.resolved_model_spec().as_deref(),
        Some("my-glm/GLM-5.3-Flash")
    );
}

#[test]
fn apply_model_switch_group_pins_credential_entry_model() {
    let toml = r#"
        [[model_group]]
        id = "my-glm"
        endpoint = "openai"

        [[model_group.credentials]]
        label = "backup"
        api_key = "sk-b"
    "#;
    let mut cfg = zhuye_config::load_from_str(toml).unwrap();
    apply_model_switch(&mut cfg, "my-glm", "GLM-5.3-Flash", Some("backup")).unwrap();
    assert_eq!(cfg.active.credential.as_deref(), Some("backup"));
    assert_eq!(
        cfg.model_group[0].credentials[0].model.as_deref(),
        Some("GLM-5.3-Flash")
    );
    assert_eq!(
        cfg.resolved_model_spec().as_deref(),
        Some("my-glm/GLM-5.3-Flash")
    );
}

#[test]
fn apply_model_switch_group_rejects_unknown_label() {
    let toml = r#"
        [[model_group]]
        id = "my-glm"
        endpoint = "openai"
    "#;
    let mut cfg = zhuye_config::load_from_str(toml).unwrap();
    let err = apply_model_switch(&mut cfg, "my-glm", "m", Some("ghost")).unwrap_err();
    assert!(
        err.msg.contains("ghost") && err.msg.contains("model group"),
        "{err:?}"
    );
}

#[test]
fn apply_model_switch_rejects_missing_group() {
    let toml = r#"
        [[model_group]]
        id = "my-glm"
        endpoint = "openai"
    "#;
    let mut cfg = zhuye_config::load_from_str(toml).unwrap();
    let err = apply_model_switch(&mut cfg, "no-such-group", "m", None).unwrap_err();
    assert!(err.msg.contains("no-such-group"), "{err:?}");
}

#[test]
fn apply_model_switch_group_empty_model_clears_override() {
    let toml = r#"
        [[model_group]]
        id = "my-glm"
        endpoint = "openai"
        model = "old-model"
    "#;
    let mut cfg = zhuye_config::load_from_str(toml).unwrap();
    apply_model_switch(&mut cfg, "my-glm", "  ", None).unwrap();
    assert_eq!(cfg.model_group[0].model, None);
    assert_eq!(cfg.resolved_model_spec(), None);
}

#[test]
fn apply_model_switch_clears_credential_pin_when_label_omitted() {
    let toml = r#"
        [[model_group]]
        id = "group-a"
        endpoint = "openai"

        [[model_group.credentials]]
        label = "plan-a"
        api_key = "sk-a"

        [[model_group]]
        id = "group-b"
        endpoint = "openai"

        [active]
        group = "group-a"
        credential = "plan-a"
    "#;
    let mut cfg = zhuye_config::load_from_str(toml).unwrap();
    apply_model_switch(&mut cfg, "group-b", "b-model", None).unwrap();
    assert_eq!(cfg.active.group.as_deref(), Some("group-b"));
    assert_eq!(cfg.active.credential, None, "切组不传 label → 不钉凭据");
    assert_eq!(cfg.model_group[1].model.as_deref(), Some("b-model"));
}
