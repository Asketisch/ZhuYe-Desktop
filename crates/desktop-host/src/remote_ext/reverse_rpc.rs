//! `HostReverseReq` 宿主反向 RPC 统一分发器。

use zhuye_remote_ipc::{CliArchiveKind, CliTargetPlatform, HostReverseReq, HostReverseResp};
use zhuye_secrets::SecretStore;

use super::hosted_pool::{HostedSessionPool, SidecarFrameTx};
use super::hosted_pty::HostedPtyPool;
use super::local_http_rpc::{collect_shared_local_workspaces, handle_local_http_rpc};
use super::model_sync::prepare_model_sync_payload;
use crate::domain::submodule_cli::upstream_submodule_version;
use crate::domain::submodule_cli_archive::download_relay_cli_for_platform;
use crate::state::MinimalAgent;

const SSH_PASS_PREFIX: &str = "remote-ssh-pass:";

fn ssh_secret_key(host_name: &str) -> String {
    format!("{SSH_PASS_PREFIX}{}", host_name.trim())
}

/// 分发单条来自 `zhuye-remote-host` Sidecar 的反向 RPC。
pub(crate) async fn handle_reverse_request(
    agent: &MinimalAgent,
    hosted_sessions: &HostedSessionPool,
    hosted_pty: &HostedPtyPool,
    sidecar_tx: &SidecarFrameTx,
    req: HostReverseReq,
) -> Result<HostReverseResp, String> {
    match req {
        HostReverseReq::GetHostStatus => {
            let status = agent.agent_status();
            let remote = agent.remote_config();
            let workspace = if remote.share_workspaces {
                status.workspace
            } else {
                String::new()
            };
            let session_id = if remote.share_workspaces {
                agent.bound_session_id().map(|s| s.to_string())
            } else {
                None
            };
            Ok(HostReverseResp::Json(serde_json::json!({
                "status": "ok",
                "ready": status.ready,
                "model": status.model,
                "workspace": workspace,
                "active_agent": agent.active_agent(),
                "session_id": session_id,
                "share_workspaces": remote.share_workspaces,
                "allow_remote_write": remote.allow_remote_write,
                "trust_mode": remote.trust_mode,
                "version": env!("CARGO_PKG_VERSION"),
                "submodule_version": upstream_submodule_version(),
            })))
        }
        HostReverseReq::ListLocalSharedWorkspaces => Ok(HostReverseResp::SharedWorkspaces(
            collect_shared_local_workspaces(agent),
        )),
        HostReverseReq::ListLiveSessions => Ok(HostReverseResp::LiveSessions(
            super::live_sessions::list_live_sessions(agent, hosted_sessions).await,
        )),
        HostReverseReq::GetSessionSnapshot { sid, workspace } => {
            let snap =
                super::live_sessions::session_snapshot(agent, &sid, workspace.as_deref()).await?;
            Ok(HostReverseResp::Json(snap))
        }
        HostReverseReq::GetSshSecret { host_name } => {
            let key = ssh_secret_key(&host_name);
            let val = tokio::task::spawn_blocking(move || -> Result<Option<String>, String> {
                let store = SecretStore::open(zhuye_config::default_secrets_dir())
                    .map_err(|e| format!("打开密钥库失败: {e}"))?;
                Ok(store.get(&key).ok().flatten())
            })
            .await
            .map_err(|e| format!("读取密钥任务异常: {e}"))??;
            Ok(HostReverseResp::OptionalString(val))
        }
        HostReverseReq::StoreSshSecret {
            host_name,
            password,
        } => {
            let trimmed_pw = password.trim_end_matches(['\r', '\n']).to_string();
            let key = ssh_secret_key(&host_name);
            tokio::task::spawn_blocking(move || -> Result<(), String> {
                let store = SecretStore::open(zhuye_config::default_secrets_dir())
                    .map_err(|e| format!("打开密钥库失败: {e}"))?;
                if trimmed_pw.is_empty() {
                    let _ = store.delete(&key);
                } else {
                    store
                        .set(&key, &trimmed_pw)
                        .map_err(|e| format!("写入 SSH 密钥失败: {e}"))?;
                }
                Ok(())
            })
            .await
            .map_err(|e| format!("写入密钥任务异常: {e}"))??;
            Ok(HostReverseResp::Unit)
        }
        HostReverseReq::DeleteSshSecret { host_name } => {
            let key = ssh_secret_key(&host_name);
            tokio::task::spawn_blocking(move || {
                if let Ok(store) = SecretStore::open(zhuye_config::default_secrets_dir()) {
                    let _ = store.delete(&key);
                }
            })
            .await
            .map_err(|e| format!("删除密钥任务异常: {e}"))?;
            Ok(HostReverseResp::Unit)
        }
        HostReverseReq::PrepareModelSync {
            remote_existing_toml,
        } => {
            let payload = prepare_model_sync_payload(agent, remote_existing_toml.as_deref())?;
            Ok(HostReverseResp::Json(payload))
        }
        HostReverseReq::LocalWorkspaceHttpRpc {
            method,
            path,
            query,
            body,
        } => {
            let (status, resp_body) =
                handle_local_http_rpc(agent, &method, &path, &query, &body).await;
            Ok(HostReverseResp::HttpReply {
                status,
                body: resp_body,
            })
        }
        HostReverseReq::HostedSessionOpen {
            stream_id,
            workspace,
            sid,
        } => {
            let (resolved_sid, plugins_ev, session_ev) = hosted_sessions
                .open_stream(agent, sidecar_tx, stream_id, &workspace, sid.as_deref())
                .await?;
            Ok(HostReverseResp::HostedSessionOpened {
                sid: resolved_sid,
                plugins_event: Box::new(plugins_ev),
                session_event: Box::new(session_ev),
            })
        }
        HostReverseReq::HostedSessionSubmit {
            stream_id,
            submission,
        } => {
            hosted_sessions
                .submit_stream(agent, sidecar_tx, stream_id, *submission)
                .await?;
            Ok(HostReverseResp::Unit)
        }
        HostReverseReq::HostedSessionClose { stream_id } => {
            hosted_sessions.close_stream(stream_id).await;
            Ok(HostReverseResp::Unit)
        }
        HostReverseReq::LocalPtyStart {
            id,
            cwd,
            cols,
            rows,
        } => {
            let pty = hosted_pty.clone();
            let agent_c = agent.clone();
            let tx_c = sidecar_tx.clone();
            tokio::task::spawn_blocking(move || pty.start(&agent_c, &tx_c, id, &cwd, cols, rows))
                .await
                .map_err(|e| format!("启动托管 PTY 任务异常: {e}"))??;
            Ok(HostReverseResp::Unit)
        }
        HostReverseReq::LocalPtyWrite { id, data_b64 } => {
            let pty = hosted_pty.clone();
            let agent_c = agent.clone();
            tokio::task::spawn_blocking(move || pty.write(&agent_c, &id, &data_b64))
                .await
                .map_err(|e| format!("写入托管 PTY 任务异常: {e}"))??;
            Ok(HostReverseResp::Unit)
        }
        HostReverseReq::LocalPtyResize { id, cols, rows } => {
            let pty = hosted_pty.clone();
            let agent_c = agent.clone();
            tokio::task::spawn_blocking(move || pty.resize(&agent_c, &id, cols, rows))
                .await
                .map_err(|e| format!("调整托管 PTY 尺寸任务异常: {e}"))??;
            Ok(HostReverseResp::Unit)
        }
        HostReverseReq::LocalPtyClose { id } => {
            let pty = hosted_pty.clone();
            tokio::task::spawn_blocking(move || pty.close(&id))
                .await
                .map_err(|e| format!("关闭托管 PTY 任务异常: {e}"))?;
            Ok(HostReverseResp::Unit)
        }
        HostReverseReq::PrepareSubmoduleCliRelay { os, arch } => {
            let platform = CliTargetPlatform::from_uname(&os, &arch).map_err(|(_, msg)| msg)?;
            let accel = crate::services::download::global_accel_options();
            let cache_dir = zhuye_config::paths::data_path_or_relative(&["cache", "remote-cli"]);
            let (archive_path, mirror, kind) =
                download_relay_cli_for_platform(&platform, &accel, &cache_dir).await?;
            let kind_str = match kind {
                CliArchiveKind::Dmg => "dmg",
                CliArchiveKind::Zip => "zip",
                CliArchiveKind::TarGz => "tar_gz",
            };
            Ok(HostReverseResp::Json(serde_json::json!({
                "archive_path": archive_path.display().to_string(),
                "mirror": mirror,
                "kind": kind_str,
            })))
        }
    }
}
