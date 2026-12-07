use super::*;

#[test]
fn base64_decode_known_vectors() {
    assert_eq!(base64_decode("SGVsbG8="), Some(b"Hello".to_vec()));
    assert_eq!(base64_decode(""), Some(Vec::new()));
    assert_eq!(base64_decode("!!!"), None);
}

#[test]
fn base64_decode_matches_encoder() {
    let bytes = "图片图片".as_bytes();
    let encoded = base64_encode(bytes);
    assert_eq!(base64_decode(&encoded), Some(bytes.to_vec()));
}

#[test]
fn normalize_converts_data_url_to_bytes() {
    let v = serde_json::json!({
        "op": { "type": "user_input", "items": [
            { "type": "text", "text": "看图" },
            { "type": "image", "data": "data:image/png;base64,SGVsbG8=", "mime_type": "image/png" },
            { "type": "image", "data": "QQ==", "mime_type": "image/jpeg" }
        ]}
    });
    let out = normalize_image_data(v).unwrap();
    let items = out["op"]["items"].as_array().unwrap();
    assert_eq!(
        items[1]["data"],
        serde_json::json!([72u8, 101, 108, 108, 111])
    );
    assert_eq!(items[2]["data"], serde_json::json!([65u8]));
    assert_eq!(items[0]["text"], "看图");
}

#[test]
fn normalize_rejects_bad_base64() {
    let v = serde_json::json!({ "type": "image", "data": "!!not-base64!!" });
    assert!(normalize_image_data(v).is_err());
}

#[test]
fn parse_permission_mode_round_trip() {
    assert_eq!(parse_permission_mode("auto").unwrap(), PermissionMode::Auto);
    assert_eq!(
        parse_permission_mode("prompt").unwrap(),
        PermissionMode::Prompt
    );
    assert_eq!(parse_permission_mode("deny").unwrap(), PermissionMode::Deny);
    assert_eq!(parse_permission_mode("plan").unwrap(), PermissionMode::Plan);
    assert_eq!(
        parse_permission_mode("accept_edits").unwrap(),
        PermissionMode::AcceptEdits
    );
    assert_eq!(
        parse_permission_mode("bubble").unwrap(),
        PermissionMode::Bubble
    );
    assert_eq!(
        parse_permission_mode("bypass").unwrap(),
        PermissionMode::Bypass
    );
    assert!(parse_permission_mode("wat").is_err());
}

#[test]
fn parse_steering_priority_round_trip() {
    assert_eq!(
        parse_steering_priority("now").unwrap(),
        SteeringPriorityMirror::Now
    );
    assert_eq!(
        parse_steering_priority("Attachment").unwrap(),
        SteeringPriorityMirror::Attachment
    );
    assert!(parse_steering_priority("urgent").is_err());
}

#[test]
fn review_decision_serde_round_trip() {
    let approve = serde_json::from_str::<ReviewDecision>("\"approve\"").unwrap();
    assert!(matches!(approve, ReviewDecision::Approve));
    let deny =
        serde_json::from_str::<ReviewDecision>(r#"{"deny":{"reason":"too risky"}}"#).unwrap();
    assert!(matches!(deny, ReviewDecision::Deny { .. }));
    assert!(serde_json::from_str::<ReviewDecision>("\"Approve\"").is_err());
}

#[test]
fn submission_requires_full_access_network_only_for_full_access_policy() {
    use zhuye_protocol::{ApprovalPolicy, ThreadSettingsOverrides};
    let mk = |policy: Option<ApprovalPolicy>| Submission {
        id: "sub-1".into(),
        op: Op::UserInput {
            items: vec![UserInputItem::Text { text: "hi".into() }],
            thread_settings: ThreadSettingsOverrides {
                approval_policy: policy,
                ..ThreadSettingsOverrides::default()
            },
        },
        client_user_message_id: None,
        trace: None,
        workspace: None,
        source_command: None,
    };
    assert!(!submission_requires_full_access_network(&mk(None)));
    assert!(!submission_requires_full_access_network(&mk(Some(
        ApprovalPolicy::Auto,
    ))));
    assert!(submission_requires_full_access_network(&mk(Some(
        ApprovalPolicy::FullAccess,
    ))));
}

#[tokio::test]
async fn prepare_and_submit_turn_preserves_goal_after_full_access_network_enable() {
    use zhuye_config::ZhuyeConfig;
    use zhuye_config::schema::ModelGroupSection;
    use zhuye_protocol::{ApprovalPolicy, ThreadId, ThreadSettingsOverrides};

    let agent = MinimalAgent::new_empty_isolated();
    let mut cfg = ZhuyeConfig::default();
    cfg.active.group = Some("g1".into());
    cfg.model_group.push(ModelGroupSection {
        id: "g1".into(),
        endpoint: "openai".into(),
        api_key: Some("sk-1".into()),
        model: Some("gpt-4o".into()),
        ..Default::default()
    });
    agent.set_cfg_for_test(cfg);
    agent.install_agent_thread().await;
    assert!(
        agent.model_registry_ready(),
        "配置完整模型组后 registry 应就绪"
    );
    assert!(!agent.read_cfg(|c| c.sandbox.allow_network));

    let tid = ThreadId::new();
    let res = prepare_and_submit_turn(
        &agent,
        PreparedTurnSpec {
            target_session_id: Some(tid.to_string()),
            permission_mode: None,
            prompt_selection: None,
            sync_prefs_even_if_bound: false,
            pre_submit_goal: Some("Verify single bind preserves goal".into()),
            submission: Submission {
                id: "sub-goal-full".into(),
                op: Op::UserInput {
                    items: vec![UserInputItem::Text {
                        text: "start".into(),
                    }],
                    thread_settings: ThreadSettingsOverrides {
                        approval_policy: Some(ApprovalPolicy::FullAccess),
                        ..ThreadSettingsOverrides::default()
                    },
                },
                client_user_message_id: None,
                trace: None,
                workspace: None,
                source_command: None,
            },
        },
    )
    .await;

    assert!(res.is_ok(), "prepare_and_submit_turn failed: {res:?}");
    assert!(
        agent.read_cfg(|c| c.sandbox.allow_network),
        "FullAccess 必须开启 allow_network"
    );
    assert_eq!(agent.bound_session_id(), Some(tid));

    let mut snap = agent.goal_snapshot();
    for _ in 0..30 {
        if snap.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        snap = agent.goal_snapshot();
    }
    let snap = snap.expect("FullAccess + Goal 单次绑定后 GoalController 状态不得丢失");
    assert_eq!(snap.goal, "Verify single bind preserves goal");
    assert_eq!(
        agent.effective_pinned_approval_policy(Some(tid)),
        Some(ApprovalPolicy::FullAccess),
        "FullAccess 必须同步固定在宿主机每会话缓存中"
    );
    assert_eq!(
        agent
            .current_thread()
            .and_then(|t| t.config().current_approval_policy()),
        Some(ApprovalPolicy::FullAccess),
        "FullAccess 必须同步固定在当前 AgentThread::config 上供续跑/后台唤醒沿用"
    );
}

#[tokio::test]
async fn prepare_and_submit_turn_rejects_invalid_session_id() {
    use zhuye_protocol::ThreadSettingsOverrides;
    let agent = MinimalAgent::new_empty_isolated();
    agent.set_cfg_for_test(zhuye_config::ZhuyeConfig::default());
    agent.install_agent_thread().await;
    let err = prepare_and_submit_turn(
        &agent,
        PreparedTurnSpec {
            target_session_id: Some("not-a-uuid".into()),
            permission_mode: None,
            prompt_selection: None,
            sync_prefs_even_if_bound: false,
            pre_submit_goal: None,
            submission: Submission {
                id: "sub-bad".into(),
                op: Op::UserInput {
                    items: vec![],
                    thread_settings: ThreadSettingsOverrides::default(),
                },
                client_user_message_id: None,
                trace: None,
                workspace: None,
                source_command: None,
            },
        },
    )
    .await
    .unwrap_err();
    assert!(err.msg.contains("会话 ID 无效"), "unexpected: {}", err.msg);
}
