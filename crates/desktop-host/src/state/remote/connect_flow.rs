//! SSH 远程 `zhuye serve` 建连与 `--resume` 恢复流程（含缺失安装、submodule 版本自动升级与阶段推送）。

use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex as ParkingMutex;
use tokio::io::BufReader;
use tokio::sync::Mutex;
use tokio::sync::mpsc::UnboundedSender;
use tokio_util::sync::CancellationToken;
use zhuye_protocol::ThreadId;

use crate::domain::submodule_cli::{
    is_cli_version_compatible, parse_cli_version_output, upstream_submodule_version,
};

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

/// 探测远端已安装的 `zhuye --version`（若远端为占位 stub 无输出则返回 `Ok(None)`，缺失则返回缺失标志）。
async fn probe_remote_cli_version_if_present(
    host: &RemoteHost,
    password: Option<&str>,
    kh: Option<String>,
) -> Result<Option<String>, String> {
    let opts = SshCommandOpts {
        known_hosts_file: kh.clone(),
        strict_host_key: kh.as_ref().map(|_| "yes"),
        control_path: super::transport::unix_control_path(),
        ..Default::default()
    };
    let script = format!("{REMOTE_PATH_PRELUDE}; zhuye --version");
    let (mut cmd, bin, guard) = prepare_ssh_command_with_opts(host, &script, password, opts)?;
    cmd.stdin(Stdio::null());
    let Ok(out_res) = tokio::time::timeout(Duration::from_secs(10), cmd.output()).await else {
        drop(guard);
        return Ok(None);
    };
    drop(guard);
    let out = out_res.map_err(|e| spawn_error_message(&bin, e))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        if out.status.code() == Some(127) || is_zhuye_not_found_error(&stderr) {
            return Err("zhuye: not found".to_string());
        }
        return Ok(None);
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    Ok(parse_cli_version_output(&stdout))
}

/// 建连或 `--resume` 恢复远程会话；远端缺失或版本与 submodule 不一致时自动经 `gh-proxy` 安装升级后重试。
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
    if host.auto_upgrade_cli {
        let expected_ver = upstream_submodule_version();
        match probe_remote_cli_version_if_present(host, password, kh.clone()).await {
            Ok(Some(remote_ver)) if !is_cli_version_compatible(&remote_ver, expected_ver) => {
                tracing::info!(
                    target: "zhuye_remote",
                    host = %host.name,
                    %remote_ver,
                    %expected_ver,
                    "远端 zhuye CLI 与 submodule 版本不一致，触发自动升级"
                );
                let upgraded_ver = bootstrap::run_upgrade_with_progress(
                    agent,
                    host,
                    password,
                    &remote_ver,
                    expected_ver,
                    progress_tx,
                )
                .await?;
                bootstrapped = true;
                emit_stage(
                    progress_tx,
                    RemoteConnectStage::InstalledCli {
                        version: upgraded_ver,
                    },
                );
            }
            Err(missing_err) if is_zhuye_not_found_error(&missing_err) => {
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
            }
            _ => {}
        }
    }

    // 建连前同步全量本地模型组与加密凭据至远端 `$HOME/.zhuye/`。
    emit_stage(progress_tx, RemoteConnectStage::SyncingConfig);
    if let Err(err) =
        config_sync::sync_local_models_to_remote(agent, host, password, kh.clone()).await
    {
        if !bootstrapped && is_zhuye_not_found_error(&err) {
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
#[path = "connect_flow_tests.rs"]
mod tests;
