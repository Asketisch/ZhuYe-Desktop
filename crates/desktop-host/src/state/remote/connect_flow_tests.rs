//! `connect_flow` 单元测试：验证缺失自动 bootstrap、旧版自动升级与桌面端 `gh-proxy` 中继兜底。

use super::*;

#[test]
fn serve_script_includes_local_bin_path_prelude() {
    let script = build_serve_script("/home/spark-ai/Code", None);
    assert!(script.contains("$HOME/.local/bin"));
    assert!(script.contains("exec zhuye serve --cwd '/home/spark-ai/Code'"));
}

#[cfg(unix)]
#[tokio::test]
async fn connect_auto_bootstraps_when_remote_zhuye_is_missing() {
    use std::os::unix::fs::PermissionsExt;

    let agent = MinimalAgent::new_empty_isolated();
    let tmp = tempfile::tempdir().unwrap();
    let installed_flag = tmp.path().join("zhuye_installed");
    let saw_gh_proxy_flag = tmp.path().join("saw_gh_proxy");
    let ssh_stub = tmp.path().join("ssh");

    let sid = ThreadId::parse_str("44444444-4444-4444-8444-444444444444").unwrap();
    let init_ev = zhuye_protocol::Event::new(
        "",
        zhuye_protocol::EventMsg::SessionConfigured(
            zhuye_protocol::item::SessionConfiguredEvent {
                session_id: sid,
                model: "stub/model".into(),
                provider: "stub".into(),
                approval_policy: zhuye_protocol::ApprovalPolicy::Auto,
                sandbox_policy: zhuye_protocol::SandboxPolicy::WorkspaceOnly,
                context_window_size: None,
                protocol_version: 0,
                capabilities: Vec::new(),
            },
        ),
    );
    let init_json = serde_json::to_string(&init_ev).unwrap();

    std::fs::write(
        &ssh_stub,
        format!(
            "#!/bin/sh\n\
             cmd=\"$*\"\n\
             case \"$cmd\" in\n\
               *'exec sh'*)\n\
                 payload=$(cat)\n\
                 case \"$payload\" in *gh-proxy.com*) touch '{proxy_flag}' ;; esac\n\
                 touch '{inst_flag}'\n\
                 echo 'zhuye 0.1.27'\n\
                 exit 0 ;;\n\
               *serve*)\n\
                 if [ ! -f '{inst_flag}' ]; then\n\
                   echo 'sh: 1: exec: zhuye: not found' >&2\n\
                   exit 127\n\
                 fi\n\
                 printf '%s\\n' '{init_json}'\n\
                 sleep 3\n\
                 exit 0 ;;\n\
               *) exit 0 ;;\n\
             esac\n",
            proxy_flag = saw_gh_proxy_flag.display(),
            inst_flag = installed_flag.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&ssh_stub, std::fs::Permissions::from_mode(0o755)).unwrap();

    let host = RemoteHost {
        name: "auto-boot-box".into(),
        host: "stub.auto.local".into(),
        port: 22,
        sync_local_models: false,
        ssh_bin: Some(ssh_stub.to_string_lossy().into_owned()),
        ..Default::default()
    };
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let got_sid = connect_or_resume_with_progress(
        &agent,
        &host,
        "/home/spark-ai/Code",
        None,
        None,
        Some(&tx),
    )
    .await
    .expect("missing zhuye should auto-bootstrap and connect");
    assert_eq!(got_sid, sid.to_string());
    assert!(installed_flag.exists(), "应自动执行远端安装");
    assert!(saw_gh_proxy_flag.exists(), "安装脚本应包含 gh-proxy.com");

    let mut stages = Vec::new();
    while let Ok(st) = rx.try_recv() {
        stages.push(st);
    }
    assert!(
        stages
            .iter()
            .any(|s| matches!(s, RemoteConnectStage::InstallingCli { relay: false })),
        "应广播 InstallingCli 进度阶段: {stages:?}"
    );
    assert!(
        stages
            .iter()
            .any(|s| matches!(s, RemoteConnectStage::InstalledCli { version } if version.contains("0.1.27"))),
        "应广播 InstalledCli 阶段: {stages:?}"
    );

    let _ = super::super::disconnect(&agent, &got_sid).await;
}

#[cfg(unix)]
#[tokio::test]
async fn connect_auto_upgrades_when_remote_zhuye_version_is_outdated() {
    use std::os::unix::fs::PermissionsExt;

    let agent = MinimalAgent::new_empty_isolated();
    let tmp = tempfile::tempdir().unwrap();
    let upgraded_flag = tmp.path().join("zhuye_upgraded");
    let ssh_stub = tmp.path().join("ssh");
    let sid = ThreadId::parse_str("66666666-6666-4666-8666-666666666666").unwrap();
    let init_ev = zhuye_protocol::Event::new(
        "",
        zhuye_protocol::EventMsg::SessionConfigured(
            zhuye_protocol::item::SessionConfiguredEvent {
                session_id: sid,
                model: "stub/model".into(),
                provider: "stub".into(),
                approval_policy: zhuye_protocol::ApprovalPolicy::Auto,
                sandbox_policy: zhuye_protocol::SandboxPolicy::WorkspaceOnly,
                context_window_size: None,
                protocol_version: 0,
                capabilities: Vec::new(),
            },
        ),
    );
    let init_json = serde_json::to_string(&init_ev).unwrap();
    let expect_ver = crate::domain::submodule_cli::upstream_submodule_version();

    std::fs::write(
        &ssh_stub,
        format!(
            "#!/bin/sh\n\
             cmd=\"$*\"\n\
             case \"$cmd\" in\n\
               *'zhuye --version'*)\n\
                 if [ -f '{upg}' ]; then echo 'zhuye {expect_ver}'; else echo 'zhuye 0.0.1'; fi\n\
                 exit 0 ;;\n\
               *'exec sh'*)\n\
                 cat >/dev/null\n\
                 touch '{upg}'\n\
                 echo 'zhuye {expect_ver}'\n\
                 exit 0 ;;\n\
               *serve*)\n\
                 printf '%s\\n' '{init_json}'\n\
                 sleep 3\n\
                 exit 0 ;;\n\
               *) exit 0 ;;\n\
             esac\n",
            upg = upgraded_flag.display(),
            expect_ver = expect_ver,
        ),
    )
    .unwrap();
    std::fs::set_permissions(&ssh_stub, std::fs::Permissions::from_mode(0o755)).unwrap();

    let host = RemoteHost {
        name: "upgrade-box".into(),
        host: "stub.upgrade.local".into(),
        port: 22,
        sync_local_models: false,
        ssh_bin: Some(ssh_stub.to_string_lossy().into_owned()),
        ..Default::default()
    };
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let got_sid = connect_or_resume_with_progress(
        &agent,
        &host,
        "/home/spark-ai/Code",
        None,
        None,
        Some(&tx),
    )
    .await
    .expect("outdated remote cli should auto-upgrade and connect");
    assert!(upgraded_flag.exists(), "应自动升级旧版 zhuye");
    let mut saw_upgrade = false;
    while let Ok(st) = rx.try_recv() {
        if matches!(
            st,
            RemoteConnectStage::UpgradingCli {
                ref from_version, ..
            } if from_version == "0.0.1"
        ) {
            saw_upgrade = true;
        }
    }
    assert!(saw_upgrade, "应广播 UpgradingCli 阶段");
    let _ = super::super::disconnect(&agent, &got_sid).await;
}

#[cfg(unix)]
#[tokio::test]
async fn bootstrap_falls_back_to_desktop_relay_when_remote_exits_6() {
    use sha2::{Digest, Sha256};
    use std::os::unix::fs::PermissionsExt;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let agent = MinimalAgent::new_empty_isolated();
    let tmp = tempfile::tempdir().unwrap();
    let pkg_dir = tmp.path().join("zhuye-0.1.27-x86_64-unknown-linux-gnu");
    std::fs::create_dir_all(&pkg_dir).unwrap();
    std::fs::write(
        pkg_dir.join("zhuye"),
        b"#!/bin/sh\necho 'zhuye 0.1.27-relay'\n",
    )
    .unwrap();
    let archive = tmp.path().join("relay.tar.gz");
    assert!(
        std::process::Command::new("tar")
            .args(["-czf"])
            .arg(&archive)
            .arg("-C")
            .arg(tmp.path())
            .arg("zhuye-0.1.27-x86_64-unknown-linux-gnu")
            .status()
            .unwrap()
            .success()
    );
    let bytes = std::fs::read(&archive).unwrap();
    let sha: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let asset = "zhuye-0.1.27-x86_64-unknown-linux-gnu.tar.gz";

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/SHA256SUMS.txt"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!("{sha}  {asset}\n")))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/{asset}")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes))
        .mount(&server)
        .await;

    let relayed_pkg = tmp.path().join("relayed.tar.gz");
    let ssh_stub = tmp.path().join("ssh");
    std::fs::write(
        &ssh_stub,
        format!(
            "#!/bin/sh\n\
             cmd=\"$*\"\n\
             case \"$cmd\" in\n\
               *'exec sh'*) cat >/dev/null; echo 'offline' >&2; exit 6 ;;\n\
               *'uname -s'*) printf 'Linux\\nx86_64\\n'; exit 0 ;;\n\
               *'zhuye-relay'*) cat > '{out}'; echo 'zhuye 0.1.27-relay'; exit 0 ;;\n\
               *) exit 0 ;;\n\
             esac\n",
            out = relayed_pkg.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&ssh_stub, std::fs::Permissions::from_mode(0o755)).unwrap();

    let host = RemoteHost {
        name: "relay-box".into(),
        host: "stub.relay.local".into(),
        port: 22,
        ssh_bin: Some(ssh_stub.to_string_lossy().into_owned()),
        ..Default::default()
    };
    let accel = crate::domain::download_mirrors::DownloadAccelerationOptions {
        mode: crate::domain::download_mirrors::MirrorMode::CustomOnly,
        custom_mirror: Some(server.uri()),
    };
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let ver = bootstrap::run_with_accel_and_progress(&agent, &host, None, &accel, Some(&tx))
        .await
        .expect("relay fallback should succeed when remote exits 6");
    assert_eq!(ver, "zhuye 0.1.27-relay");
    assert!(relayed_pkg.is_file() && std::fs::metadata(&relayed_pkg).unwrap().len() > 0);
    let mut saw_relay = false;
    while let Ok(st) = rx.try_recv() {
        if matches!(st, RemoteConnectStage::InstallingCli { relay: true }) {
            saw_relay = true;
        }
    }
    assert!(saw_relay, "应切换到 InstallingCli {{ relay: true }} 阶段");
}
