//! `state/remote.rs` 单元测试（含密钥/密码参数与会话握手辅助）。

use super::*;

fn host(name: &str) -> RemoteHost {
    RemoteHost {
        name: name.to_string(),
        host: "example.invalid".to_string(),
        port: 22,
        user: None,
        has_password: false,
        ..Default::default()
    }
}

#[test]
fn ssh_argv_contains_batch_mode_and_login_shell_serve() {
    let argv = ssh_argv(&host("dev"), "/home/me/proj");
    let stem = std::path::Path::new(&argv[0])
        .file_stem()
        .and_then(|s| s.to_str());
    assert_eq!(stem, Some("ssh"));
    assert!(argv.windows(2).any(|w| w == ["-o", "BatchMode=yes"]));
    assert!(argv.windows(2).any(|w| w == ["-o", "ConnectTimeout=10"]));
    assert!(argv.contains(&"example.invalid".to_string()));
    // `--` 之后 = sh -lc 'exec zhuye serve --cwd …'(登录 shell:bootstrap
    // 把 zhuye 装到 ~/.local/bin,只有登录 shell 的 PATH 才带它)。
    let dd = argv.iter().position(|a| a == "--").unwrap();
    assert_eq!(
        &argv[dd + 1..dd + 3],
        &["sh".to_string(), "-lc".to_string()]
    );
    let script = &argv[dd + 3];
    assert!(script.contains("exec zhuye serve --cwd"), "{script}");
    assert!(script.contains("'/home/me/proj'"), "cwd 应带引号: {script}");
}

#[test]
fn ssh_argv_password_mode_disables_batch_mode() {
    let argv = ssh_argv_with_mode(&host("dev"), "exec zhuye --version", true);
    assert!(!argv.iter().any(|a| a == "BatchMode=yes"));
    assert!(
        argv.windows(2)
            .any(|w| w == ["-o", "NumberOfPasswordPrompts=1"])
    );
}

#[test]
fn ssh_argv_includes_user_and_nondefault_port() {
    let mut h = host("dev");
    h.user = Some("me".to_string());
    h.port = 2222;
    let argv = ssh_argv(&h, "/tmp");
    assert!(argv.contains(&"me@example.invalid".to_string()));
    assert!(argv.windows(2).any(|w| w == ["-p", "2222"]));
}

#[test]
fn ssh_argv_omits_port_flag_for_default() {
    let argv = ssh_argv(&host("dev"), "/tmp");
    assert!(!argv.iter().any(|a| a == "-p"));
}

#[test]
fn sh_quote_escapes_embedded_single_quotes() {
    assert_eq!(sh_quote("/opt/proj"), "'/opt/proj'");
    // 内嵌单引号按 POSIX 惯例转义为 '\''。
    assert_eq!(sh_quote("it's"), "'it'\\''s'");
}

#[test]
fn hosts_round_trip_through_json() {
    let dir = tempfile::tempdir().unwrap();
    // 直接测 serde 形态(文件路径经 paths 单测覆盖)。
    let hosts = vec![
        host("dev"),
        RemoteHost {
            port: 2200,
            has_password: true,
            ..host("box")
        },
    ];
    let json = serde_json::to_string(&hosts).unwrap();
    assert!(!json.contains("password\" :"), "不得持久化密码明文");
    let back: Vec<RemoteHost> = serde_json::from_str(&json).unwrap();
    assert_eq!(back, hosts);
    assert_eq!(back[1].port, 2200);
    assert!(back[1].has_password);
    drop(dir);
}

#[tokio::test]
async fn is_remote_session_false_for_unknown_sid() {
    let agent = MinimalAgent::new_empty();
    assert!(!is_remote_session(&agent, "00000000-0000-4000-8000-000000000001").await);
}

#[test]
fn find_tool_in_dirs_resolves_platform_binary() {
    let dir = tempfile::tempdir().unwrap();
    let name = if cfg!(target_os = "windows") {
        "ssh-keyscan.exe"
    } else {
        "ssh-keyscan"
    };
    let path = dir.path().join(name);
    std::fs::write(&path, b"").unwrap();
    assert_eq!(
        transport::find_tool_in_dirs("ssh-keyscan", &[dir.path().to_path_buf()]),
        Some(path)
    );
}

#[test]
fn ssh_argv_with_options_supports_strict_known_hosts_and_control_master() {
    let mut h = host("prod");
    h.ssh_bin = Some("C:\\OpenSSH\\ssh.exe".into());
    let opts = SshCommandOpts {
        use_password: false,
        known_hosts_file: Some("/tmp/kh".into()),
        strict_host_key: Some("yes"),
        control_path: Some("/tmp/cm-%C".into()),
    };
    let argv = transport::ssh_argv_with_options(&h, "echo ok", &opts);
    assert_eq!(argv[0], "C:\\OpenSSH\\ssh.exe");
    assert!(
        argv.windows(2)
            .any(|w| w == ["-o", "StrictHostKeyChecking=yes"])
    );
    assert!(
        argv.windows(2)
            .any(|w| w == ["-o", "UserKnownHostsFile=/tmp/kh"])
    );
    assert!(argv.windows(2).any(|w| w == ["-o", "ControlMaster=auto"]));
}

#[test]
fn config_sync_merges_all_model_groups_without_clobbering_remote_sections() {
    use zhuye_config::{CredentialConfig, ModelGroupSection, ZhuyeConfig};
    let mut local = ZhuyeConfig::default();
    local.active.group = Some("g-one".into());
    local.active.credential = Some("primary".into());
    local.model_group.push(ModelGroupSection {
        id: "g-one".into(),
        endpoint: "openai".into(),
        credentials: vec![CredentialConfig {
            label: "primary".into(),
            api_key: "secret://oauth/openai/abc".into(),
            model: Some("gpt-5".into()),
            ..Default::default()
        }],
        ..Default::default()
    });
    local.model_group.push(ModelGroupSection {
        id: "g-two".into(),
        endpoint: "anthropic".into(),
        api_key: Some("sk-ant-test".into()),
        model: Some("claude-sonnet".into()),
        ..Default::default()
    });

    let remote_existing = r#"
[active]
group = "old"
bundled_skills = true

[sandbox]
os_level = true

[mcp_servers.fs]
command = "npx"
"#;
    let merged = config_sync::build_synced_config_toml(&local, remote_existing).unwrap();
    let parsed: ZhuyeConfig = toml::from_str(&merged).unwrap();
    assert_eq!(parsed.active.group.as_deref(), Some("g-one"));
    assert_eq!(parsed.active.credential.as_deref(), Some("primary"));
    assert!(parsed.active.bundled_skills, "远端非模型开关应保留");
    assert_eq!(parsed.model_group.len(), 2, "应全量同步全部本地模型组");
    assert_eq!(
        config_sync::collect_referenced_secret_names(&local),
        vec!["oauth/openai/abc".to_string()]
    );
    assert!(merged.contains("[sandbox]"), "远端沙箱段应保留");
    assert!(merged.contains("mcp_servers"), "远端 MCP 段应保留");
}

#[test]
fn remote_history_parser_decodes_session_meta_and_user_title() {
    let tid = zhuye_protocol::ThreadId::new();
    let meta = serde_json::to_string(&zhuye_protocol::RolloutRecord::SessionMeta {
        session_id: tid,
        model: "openai/gpt-5".into(),
        started_at: chrono::Utc::now(),
        workspace: Some("/home/ubuntu/app".into()),
        parent_session_id: None,
    })
    .unwrap();
    let user = serde_json::to_string(&zhuye_protocol::RolloutRecord::Message {
        turn_id: zhuye_protocol::TurnId::new(),
        role: zhuye_protocol::MessageRole::User,
        content: serde_json::json!([{"type": "text", "text": "修复远端文件树并测试"}]),
    })
    .unwrap();
    let raw = format!("__ZHUYE_HIST__\t{tid}\t4\t\t{meta}\t{user}\n");
    let list = sessions::parse_remote_history_lines("pi", &raw);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].sid, tid.to_string());
    assert_eq!(list[0].cwd, "/home/ubuntu/app");
    assert_eq!(list[0].message_count, 3);
    assert_eq!(list[0].title.as_deref(), Some("修复远端文件树并测试"));
}

#[tokio::test]
async fn disconnected_remote_session_blocks_submission_instead_of_falling_back() {
    let agent = MinimalAgent::new_empty();
    let sid = "11111111-1111-4111-8111-111111111199".to_string();
    {
        let mut mgr = agent.inner.remote_manager.lock().await;
        mgr.sessions.insert(
            sid.clone(),
            Arc::new(RemoteSessionHandle {
                host_config: host("pi"),
                host: "pi".into(),
                cwd: parking_lot::Mutex::new("/home/ubuntu".into()),
                state: parking_lot::Mutex::new(RemoteConnState::Disconnected {
                    reason: Some("broken pipe".into()),
                    exit_code: Some(255),
                }),
                process: tokio::sync::Mutex::new(None),
            }),
        );
    }
    bind_foreground_remote(&agent, &sid).await;
    assert_eq!(
        agent.foreground_remote_workspace(),
        Some(("pi".to_string(), "/home/ubuntu".to_string()))
    );
    assert!(update_session_cwd(&agent, &sid, "/srv/app".into()).await);
    assert_eq!(
        agent.foreground_remote_workspace(),
        Some(("pi".to_string(), "/srv/app".to_string()))
    );
    assert!(is_remote_session(&agent, &sid).await);
    let sub = zhuye_protocol::Submission {
        id: "sub-1".into(),
        op: zhuye_protocol::Op::Interrupt { child_id: None },
        client_user_message_id: None,
        trace: None,
        workspace: None,
        source_command: None,
    };
    let err = submit_to_session(&agent, &sid, sub)
        .await
        .expect_err("断线态远端会话必须阻止提交并不得静默回落本地");
    assert!(err.to_string().contains("已断开"), "{err}");
}

#[test]
fn trust_host_key_writes_sanitized_normalized_entries() {
    let dir = tempfile::tempdir().unwrap();
    let kh = dir.path().join(".ssh").join("known_hosts");
    let h = RemoteHost {
        port: 2222,
        ..host("box")
    };
    let lines = vec!["192.0.2.10 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMockKey".to_string()];
    known_hosts::trust_host_key_lines_at(&kh, &h, &lines).unwrap();
    let saved = std::fs::read_to_string(&kh).unwrap();
    assert!(
        saved.contains("[example.invalid]:2222 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMockKey"),
        "{saved}"
    );
    // 重试写入相同公钥应幂等去重
    known_hosts::trust_host_key_lines_at(&kh, &h, &lines).unwrap();
    let saved2 = std::fs::read_to_string(&kh).unwrap();
    assert_eq!(saved, saved2);
}

#[test]
fn ssh_argv_quotes_paths_with_whitespace_only_when_needed() {
    let h = host("prod");
    let plain = SshCommandOpts {
        known_hosts_file: Some("/tmp/kh".into()),
        control_path: Some("/tmp/cm-%C".into()),
        ..Default::default()
    };
    let plain_argv = transport::ssh_argv_with_options(&h, "echo ok", &plain);
    assert!(
        plain_argv
            .windows(2)
            .any(|w| w == ["-o", "UserKnownHostsFile=/tmp/kh"])
    );
    assert!(
        plain_argv
            .windows(2)
            .any(|w| w == ["-o", "ControlPath=/tmp/cm-%C"])
    );

    let spaced = SshCommandOpts {
        known_hosts_file: Some("/Users/Alice Smith/.ssh/known_hosts".into()),
        control_path: Some("/Users/Alice Smith/.zhuye/cm/c-%C".into()),
        ..Default::default()
    };
    let spaced_argv = transport::ssh_argv_with_options(&h, "echo ok", &spaced);
    assert!(spaced_argv.windows(2).any(|w| w
        == [
            "-o",
            "UserKnownHostsFile=\"/Users/Alice Smith/.ssh/known_hosts\""
        ]));
    assert!(
        spaced_argv
            .windows(2)
            .any(|w| w == ["-o", "ControlPath=\"/Users/Alice Smith/.zhuye/cm/c-%C\""])
    );
}

#[cfg(unix)]
#[test]
fn unix_control_path_skips_macos_long_tmpdir_and_selects_short_fallback() {
    use std::os::unix::fs::PermissionsExt;

    let long_base = tempfile::Builder::new()
        .prefix("zcm-long-")
        .tempdir_in("/tmp")
        .unwrap();
    // 构造与 macOS `/var/folders/.../T/zcm` 等长的 52 字节目录（+ `/c-%C` = 57 字节，+ 55 = 112 >= 100）。
    let pad_len = 52usize.saturating_sub(long_base.path().as_os_str().len() + 1);
    let long_dir = long_base.path().join("x".repeat(pad_len));
    assert!(long_dir.join("c-%C").as_os_str().len() >= 57);

    let short_base = tempfile::Builder::new()
        .prefix("z")
        .tempdir_in("/tmp")
        .unwrap();
    let short_dir = short_base.path().join("cm");
    let selected =
        transport::select_unix_control_path(&[long_dir.clone(), short_dir.clone()], None)
            .expect("应跳过超长候选并选中短目录");
    assert_eq!(selected, short_dir.join("c-%C").to_string_lossy());
    assert!(!long_dir.exists(), "超长目录候选不得被创建");
    assert!(selected.len() + 38 + 17 < 100);
    let mode = std::fs::metadata(&short_dir).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700);
}

#[cfg(unix)]
#[test]
fn unix_control_path_respects_exact_44_byte_template_boundary() {
    let base = tempfile::Builder::new()
        .prefix("z")
        .tempdir_in("/tmp")
        .unwrap();
    let base_len = base.path().as_os_str().len();
    // `/c-%C` 占 5 字节：总模板 45 字节（45 + 38 + 17 = 100）被拒，44 字节（44 + 38 + 17 = 99）放行。
    let too_long_dir = base.path().join("a".repeat(40 - base_len - 1));
    let exact_ok_dir = base.path().join("b".repeat(39 - base_len - 1));
    assert_eq!(too_long_dir.join("c-%C").as_os_str().len(), 45);
    assert_eq!(exact_ok_dir.join("c-%C").as_os_str().len(), 44);

    let selected =
        transport::select_unix_control_path(&[too_long_dir.clone(), exact_ok_dir.clone()], None)
            .expect("44 字节边界模板应被放行");
    assert_eq!(selected, exact_ok_dir.join("c-%C").to_string_lossy());
    assert!(!too_long_dir.exists());
}

#[cfg(unix)]
#[test]
fn unix_control_path_rejects_symlink_file_and_unsafe_chars() {
    use std::os::unix::fs::MetadataExt;

    let base = tempfile::Builder::new()
        .prefix("z")
        .tempdir_in("/tmp")
        .unwrap();
    let space_dir = base.path().join("a b");
    let pct_dir = base.path().join("a%b");
    let file_path = base.path().join("f");
    std::fs::write(&file_path, b"not-a-dir").unwrap();
    let real_target = base.path().join("t");
    std::fs::create_dir(&real_target).unwrap();
    let symlink_dir = base.path().join("l");
    std::os::unix::fs::symlink(&real_target, &symlink_dir).unwrap();
    let valid_dir = base.path().join("ok");
    std::fs::create_dir(&valid_dir).unwrap();
    let actual_uid = std::fs::metadata(&valid_dir).unwrap().uid();

    assert_eq!(
        transport::select_unix_control_path(
            std::slice::from_ref(&valid_dir),
            Some(actual_uid.wrapping_add(1)),
        ),
        None,
        "UID 不匹配的目录必须拒绝"
    );

    let selected = transport::select_unix_control_path(
        &[
            space_dir.clone(),
            pct_dir.clone(),
            file_path,
            symlink_dir,
            valid_dir.clone(),
        ],
        Some(actual_uid),
    )
    .expect("应过滤不安全候选并选中有效目录");
    assert_eq!(selected, valid_dir.join("c-%C").to_string_lossy());
    assert!(!space_dir.exists());
    assert!(!pct_dir.exists());
}

#[cfg(unix)]
#[test]
fn unix_control_path_returns_valid_short_path_on_current_unix() {
    let cp = transport::unix_control_path().expect("Unix 下应能解析短 ControlPath");
    assert!(cp.ends_with("/c-%C"), "unexpected control path: {cp}");
    assert!(
        cp.len() + 38 + 17 < 100,
        "ControlPath 计入 %C(+38) 与 OpenSSH 临时后缀(+17) 后必须 < 100: {cp}"
    );
    assert!(
        !cp.starts_with("/var/folders/"),
        "macOS 不得选用超长的 /var/folders/... TMPDIR 路径: {cp}"
    );
}
