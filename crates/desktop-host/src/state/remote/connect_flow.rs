//! SSH 远程 `zhuye serve` 建连与 `--resume` 恢复流程（含缺失自动 bootstrap 与实时阶段推送）。

use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex as ParkingMutex;
use tokio::io::BufReader;
use tokio::sync::Mutex;
use tokio::sync::mpsc::UnboundedSender;
use tokio_util::sync::CancellationToken;
use zhuye_protocol::ThreadId;

use super::bootstrap;
use super::bootstrap_relay::{RemoteConnectStage, is_zhuye_not_found_error};
use super::config_sync;
use super::known_hosts;
use super::pump;
use super::sessions::{self, RemoteConnState, RemoteProcess, RemoteSessionHandle};
use super::transport::{
    REMOTE_PATH_PRELUDE, SshCommandOpts, prepare_ssh_command_with_opts, sh_quote,
    spawn_error_message,
};
use super::{HANDSHAKE_TIMEOUT, MinimalAgent, RemoteHost};

/// 构造远端 `zhuye serve` 启动脚本（注入 `~/.local/bin` PATH 前导）。
pub fn build_serve_script(cwd: &str, resume_sid: Option<&str>) -> String {
    match resume_sid {
        Some(rsid) => format!(
            "{REMOTE_PATH_PRELUDE}; exec zhuye serve --cwd {} --resume {}",
            sh_quote(cwd),
            sh_quote(rsid)
        ),
        None => format!(
            "{REMOTE_PATH_PRELUDE}; exec zhuye serve --cwd {}",
            sh_quote(cwd)
        ),
    }
}

fn emit_stage(tx: Option<&UnboundedSender<RemoteConnectStage>>, stage: RemoteConnectStage) {
    if let Some(sender) = tx {
        let _ = sender.send(stage);
    }
}

async fn try_collect_early_exit_code(child: &mut tokio::process::Child) -> Option<i32> {
    tokio::time::timeout(Duration::from_millis(200), child.wait())
        .await
        .ok()
        .and_then(Result::ok)
        .and_then(|st| st.code())
}

fn should_auto_bootstrap(err: &str, exit_code: Option<i32>) -> bool {
    if is_zhuye_not_found_error(err) {
        return true;
    }
    let lower = err.to_ascii_lowercase();
    exit_code == Some(127)
        && !lower.contains("permission denied")
        && !lower.contains("authentication failed")
}

/// 建连或 `--resume` 恢复远程会话；若远端缺失 `zhuye`，自动经 `gh-proxy.com` 下载安装后重试。
pub async fn connect_or_resume_with_progress(
    agent: &MinimalAgent,
    host: &RemoteHost,
    cwd: &str,
    password: Option<&str>,
    resume_sid: Option<&str>,
    progress_tx: Option<&UnboundedSender<RemoteConnectStage>>,
) -> Result<String, String> {
    emit_stage(progress_tx, RemoteConnectStage::Connecting);
    let kh = known_hosts::ensure_host_trusted_for_cli(host).await?;
    let resolved_cwd = sessions::resolve_remote_cwd(host, password, kh.clone(), cwd).await?;
    let clean_resume = match resume_sid.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            let tid =
                ThreadId::parse_str(raw).map_err(|_| format!("无效的恢复会话 UUID: {raw}"))?;
            Some(tid.to_string())
        }
        None => None,
    };

    let mut bootstrapped = false;
    // 建连前同步全量本地模型组与加密凭据至远端 `$HOME/.zhuye/`。
    emit_stage(progress_tx, RemoteConnectStage::SyncingConfig);
    if let Err(err) =
        config_sync::sync_local_models_to_remote(agent, host, password, kh.clone()).await
    {
        if is_zhuye_not_found_error(&err) {
            let installed_ver =
                bootstrap::run_with_password_and_progress(agent, host, password, progress_tx)
                    .await?;
            bootstrapped = true;
            emit_stage(
                progress_tx,
                RemoteConnectStage::InstalledCli {
                    version: installed_ver,
                },
            );
            emit_stage(progress_tx, RemoteConnectStage::SyncingConfig);
            config_sync::sync_local_models_to_remote(agent, host, password, kh.clone()).await?;
        } else {
            return Err(err);
        }
    }

    // 如果是恢复远端会话且本地尚未缓存 Rollout 记录，先从远端读取供桌面界面重放。
    if let Some(ref rsid) = clean_resume {
        let need_fetch = {
            let manager = agent.inner.remote_manager.lock().await;
            !manager.rollout_cache.contains_key(rsid)
        };
        if need_fetch
            && let Ok(recs) =
                sessions::fetch_remote_rollout_records(host, password, kh.clone(), rsid).await
            && !recs.is_empty()
        {
            let mut manager = agent.inner.remote_manager.lock().await;
            manager.rollout_cache.insert(rsid.clone(), recs);
        }
    }

    let script = build_serve_script(&resolved_cwd, clean_resume.as_deref());
    let (child, stdin, reader, stderr_opt, sid_str, pre_events) = loop {
        emit_stage(progress_tx, RemoteConnectStage::StartingServe);
        let opts = SshCommandOpts {
            known_hosts_file: kh.clone(),
            strict_host_key: kh.as_ref().map(|_| "yes"),
            ..Default::default()
        };
        let (mut command, bin, askpass_guard) =
            prepare_ssh_command_with_opts(host, &script, password, opts)?;
        let mut child = command.spawn().map_err(|e| spawn_error_message(&bin, e))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "ssh 子进程无 stdin".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "ssh 子进程无 stdout".to_string())?;
        let mut stderr_opt = child.stderr.take();

        let mut reader = BufReader::new(stdout);
        let handshake = super::askpass::read_handshake_session_id(
            &mut reader,
            &mut stderr_opt,
            HANDSHAKE_TIMEOUT,
        )
        .await;
        drop(askpass_guard);
        match handshake {
            Ok((sid_str, pre_events)) => {
                break (child, stdin, reader, stderr_opt, sid_str, pre_events);
            }
            Err(e) => {
                let code = try_collect_early_exit_code(&mut child).await;
                let _ = child.kill().await;
                if !bootstrapped && should_auto_bootstrap(&e, code) {
                    tracing::info!(
                        target: "zhuye_remote",
                        host = %host.name,
                        %e,
                        "远端缺失 zhuye，触发自动 bootstrap 安装后重试"
                    );
                    let installed_ver = bootstrap::run_with_password_and_progress(
                        agent,
                        host,
                        password,
                        progress_tx,
                    )
                    .await?;
                    bootstrapped = true;
                    emit_stage(
                        progress_tx,
                        RemoteConnectStage::InstalledCli {
                            version: installed_ver,
                        },
                    );
                    emit_stage(progress_tx, RemoteConnectStage::SyncingConfig);
                    let _ =
                        config_sync::sync_local_models_to_remote(agent, host, password, kh.clone())
                            .await?;
                    continue;
                }
                return Err(e);
            }
        }
    };

    let cancel = CancellationToken::new();
    let proc_arc = Arc::new(RemoteProcess {
        child: Mutex::new(child),
        stdin: Mutex::new(stdin),
        cancel: cancel.clone(),
    });
    let (handle, rollout_meta) = {
        let mut manager = agent.inner.remote_manager.lock().await;
        let rollout_meta = manager
            .rollout_cache
            .get(&sid_str)
            .map(|recs| crate::state::session_coordinator::remote_meta::summary_from_rollout(recs));
        let h = if let Some(existing) = manager.sessions.get(&sid_str).cloned() {
            if let Some(old_proc) = existing.process.lock().await.take() {
                old_proc.cancel.cancel();
                let _ = old_proc.child.lock().await.kill().await;
            }
            *existing.cwd.lock() = resolved_cwd.clone();
            *existing.state.lock() = RemoteConnState::Connected;
            *existing.process.lock().await = Some(proc_arc.clone());
            existing
        } else {
            let h = Arc::new(RemoteSessionHandle {
                host_config: host.clone(),
                host: host.name.clone(),
                cwd: ParkingMutex::new(resolved_cwd.clone()),
                state: ParkingMutex::new(RemoteConnState::Connected),
                process: Mutex::new(Some(proc_arc.clone())),
            });
            manager.sessions.insert(sid_str.clone(), h.clone());
            h
        };
        (h, rollout_meta)
    };

    let norm_cwd = crate::workspace::normalize_remote_path(&resolved_cwd);
    if !norm_cwd.is_empty() {
        agent
            .inner
            .host_workspace
            .record_remote_workspace_used(&host.name, &norm_cwd, true);
    }
    let event_model =
        crate::state::session_coordinator::remote_meta::extract_model_from_events(&pre_events);
    let rec_meta = rollout_meta.unwrap_or_default();
    let meta_ws = if norm_cwd.is_empty() {
        rec_meta
            .workspace
            .map(|w| crate::workspace::normalize_remote_path(&w))
    } else {
        Some(norm_cwd)
    };
    agent
        .sessions()
        .upsert_remote_session_meta(crate::state::RemoteSessionSummary {
            session_id: sid_str.clone(),
            model: if !event_model.is_empty() {
                event_model
            } else {
                rec_meta.model.unwrap_or_default()
            },
            started_at: rec_meta.started_at.unwrap_or_else(chrono::Utc::now),
            message_count: rec_meta.message_count,
            title: rec_meta.title,
            workspace: meta_ws,
            host: host.name.clone(),
        });

    for ev in pre_events {
        pump::route_remote_event(agent, &sid_str, ev);
    }

    pump::spawn_remote_pumps(
        agent,
        pump::RemotePumpArgs {
            sid_str: sid_str.clone(),
            host_name: host.name.clone(),
            cwd: resolved_cwd,
            reader,
            stderr_opt,
            handle,
            cancel,
        },
    );

    Ok(sid_str)
}

#[cfg(test)]
mod tests {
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
}
