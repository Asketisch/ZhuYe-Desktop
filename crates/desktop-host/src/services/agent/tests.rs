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

#[cfg(unix)]
#[tokio::test]
async fn prepare_and_submit_turn_lazy_connects_unbound_remote_workspace() {
    use std::os::unix::fs::PermissionsExt;
    use zhuye_protocol::{ApprovalPolicy, ThreadSettingsOverrides};

    let agent = MinimalAgent::new_empty_isolated();
    crate::remote_ext::stage_dev_extension_for_test(&agent);
    let tmp = tempfile::tempdir().unwrap();
    let ssh_stub = tmp.path().join("ssh");
    let sid = zhuye_protocol::ThreadId::parse_str("55555555-5555-4555-8555-555555555555").unwrap();
    let init_ev = zhuye_protocol::Event::new(
        "",
        zhuye_protocol::EventMsg::SessionConfigured(zhuye_protocol::item::SessionConfiguredEvent {
            session_id: sid,
            model: "stub/lazy-remote".into(),
            provider: "stub".into(),
            approval_policy: ApprovalPolicy::Auto,
            sandbox_policy: zhuye_protocol::SandboxPolicy::WorkspaceOnly,
            context_window_size: None,
            protocol_version: 0,
            capabilities: Vec::new(),
        }),
    );
    let init_json = serde_json::to_string(&init_ev).unwrap();
    let seen_cwd_flag = tmp.path().join("seen_cwd");
    let seen_stdin = tmp.path().join("seen_stdin.jsonl");
    std::fs::write(
        &ssh_stub,
        format!(
            "#!/bin/sh\n\
             cmd=\"$*\"\n\
             case \"$cmd\" in\n\
               *pwd*) echo '/home/spark-ai/Code'; exit 0 ;;\n\
               *serve*)\n\
                 case \"$cmd\" in *'/home/spark-ai/Code'*) touch '{cwd_flag}' ;; esac\n\
                 printf '%s\\n' '{init_json}'\n\
                 IFS= read -r first_line || true\n\
                 printf '%s\\n' \"$first_line\" > '{stdin_file}'\n\
                 sleep 1\n\
                 exit 0 ;;\n\
               *) exit 0 ;;\n\
             esac\n",
            cwd_flag = seen_cwd_flag.display(),
            stdin_file = seen_stdin.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&ssh_stub, std::fs::Permissions::from_mode(0o755)).unwrap();
    // 修复原因：remote-host 生产路径已移除缺少 ssh-keyscan 时静默跳过校验的逻辑，
    // 测试须显式提供匹配的同目录桩工具与隔离 known_hosts 以验证严格主机密钥流程。
    let fake_key = "stub.remote.local ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAITestDummyKeyForUnitTestsOnly00000000000000";
    let keyscan_stub = tmp.path().join("ssh-keyscan");
    std::fs::write(&keyscan_stub, format!("#!/bin/sh\necho '{fake_key}'\n")).unwrap();
    std::fs::set_permissions(&keyscan_stub, std::fs::Permissions::from_mode(0o755)).unwrap();
    let kh_file = tmp.path().join("known_hosts");
    std::fs::write(&kh_file, format!("{fake_key}\n")).unwrap();
    let keygen_stub = tmp.path().join("ssh-keygen");
    std::fs::write(
        &keygen_stub,
        format!(
            "#!/bin/sh\ncase \"$*\" in\n  *-F*) grep -F 'stub.remote.local' '{}' 2>/dev/null || exit 1 ;;\n  *) echo '256 SHA256:stubfp stub.remote.local (ED25519)' ;;\nesac\n",
            kh_file.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&keygen_stub, std::fs::Permissions::from_mode(0o755)).unwrap();
    struct KnownHostsGuard(Option<std::ffi::OsString>);
    impl Drop for KnownHostsGuard {
        fn drop(&mut self) {
            unsafe {
                match self.0.take() {
                    Some(v) => std::env::set_var("ZHUYE_REMOTE_KNOWN_HOSTS", v),
                    None => std::env::remove_var("ZHUYE_REMOTE_KNOWN_HOSTS"),
                }
            }
        }
    }
    let _kh_guard = KnownHostsGuard(std::env::var_os("ZHUYE_REMOTE_KNOWN_HOSTS"));
    unsafe {
        std::env::set_var("ZHUYE_REMOTE_KNOWN_HOSTS", &kh_file);
    }

    let alias = format!(
        "lazy-ssh-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    );
    crate::services::connect::save_remote_host_options(
        &agent,
        alias.clone(),
        "stub.remote.local".into(),
        Some(22),
        None,
        None,
        false,
        None,
        Some(ssh_stub.to_string_lossy().into_owned()),
    )
    .await
    .expect("save stub host");
    crate::services::workspaces::set_remote_workspace(
        &agent,
        alias.clone(),
        "/home/spark-ai/Code".into(),
        Some(true),
    )
    .await
    .expect("set remote workspace");

    let res = prepare_and_submit_turn_with_result(
        &agent,
        PreparedTurnSpec {
            target_session_id: None,
            permission_mode: None,
            prompt_selection: None,
            sync_prefs_even_if_bound: false,
            pre_submit_goal: None,
            submission: Submission {
                id: "sub-lazy-1".into(),
                op: Op::UserInput {
                    items: vec![UserInputItem::Text {
                        text: "hello remote".into(),
                    }],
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
    .expect("lazy remote connect and submit should succeed");

    assert_eq!(
        res.bound_session_id.as_deref(),
        Some(sid.to_string().as_str())
    );
    assert_eq!(res.remote_host.as_deref(), Some(alias.as_str()));
    assert_eq!(res.remote_cwd.as_deref(), Some("/home/spark-ai/Code"));
    assert_eq!(
        agent.foreground_remote_session().as_deref(),
        Some(sid.to_string().as_str())
    );
    assert!(
        seen_cwd_flag.exists(),
        "远端 zhuye serve 必须锚定在目标目录"
    );
    let mut stdin_line = String::new();
    for _ in 0..30 {
        if let Ok(content) = std::fs::read_to_string(&seen_stdin)
            && !content.trim().is_empty()
        {
            stdin_line = content;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(
        stdin_line.contains("\"/home/spark-ai/Code\""),
        "stdin payload should include remote workspace: {stdin_line:?}"
    );
    assert!(
        agent
            .remote_session_summaries()
            .iter()
            .any(|s| s.session_id == sid.to_string()
                && s.workspace.as_deref() == Some("/home/spark-ai/Code")
                && s.message_count >= 1),
        "宿主进程内远端会话摘要应登记工作目录与消息计数"
    );

    // 模拟在远程工作区点击「新建会话」解绑前台会话：仅清除 session 槽，保留激活远程工作区目标
    crate::services::sessions::unbind_foreground(&agent)
        .await
        .expect("unbind foreground remote session");
    assert!(agent.foreground_remote_session().is_none());
    assert_eq!(
        agent.foreground_remote_workspace(),
        Some((alias.clone(), "/home/spark-ai/Code".to_string()))
    );
    assert!(agent.is_foreground_remote());

    let _ = crate::services::connect::remote_disconnect(&agent, &sid.to_string()).await;
    let _ = crate::services::connect::remove_remote_host(&agent, &alias).await;
}
