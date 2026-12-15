//! SSH 远程工作区建连弹窗的异步宿主机任务（主机密钥核验、远端目录浏览与工作区建连绑定）。

use gpui_kit::Context;
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::connect::{
    HostKeyCheckOutcome, RemoteConnectStage, RemoteDirBrowseListing, RemoteHost,
};

use super::ssh_workspace_state::SshWorkspaceDialogState;
use crate::app::HostRuntime;
use crate::ui::connect::known_hosts_dialog::{KnownHostsPrompt, PendingRemoteAction};

/// 异步建连 / 目录浏览前置结果。
pub(super) enum ConnectOutcome {
    NeedsTrust(KnownHostsPrompt),
    Browsed {
        host: RemoteHost,
        password: Option<String>,
        listing: RemoteDirBrowseListing,
    },
    Connected {
        sid: String,
    },
    Err(String),
}

/// 后台执行主机密钥核验（可选）并拉取远端目录列表，回流到弹窗状态机。
pub(super) fn spawn_browse_task(
    state: &mut SshWorkspaceDialogState,
    host_cfg: RemoteHost,
    initial_path: String,
    password: Option<String>,
    check_host_key: bool,
    cx: &mut Context<SshWorkspaceDialogState>,
) {
    let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
        return;
    };
    state.connecting = true;
    state.error = None;
    state.kh_prompt = None;
    let win_handle = state.window_handle;
    cx.notify();

    cx.spawn(async move |weak, cx| {
        let outcome = rt
            .spawn(async move {
                if check_host_key {
                    match services::connect::inspect_remote_host_key(
                        Some(host_cfg.name.clone()),
                        host_cfg.host.clone(),
                        Some(host_cfg.port),
                        host_cfg.ssh_bin.clone(),
                    )
                    .await
                    {
                        Ok(HostKeyCheckOutcome::Trusted { .. }) => {}
                        Ok(HostKeyCheckOutcome::Untrusted {
                            entry,
                            host,
                            port,
                            known_hosts_path,
                            fingerprints,
                        }) => {
                            return ConnectOutcome::NeedsTrust(KnownHostsPrompt {
                                entry,
                                host,
                                port,
                                known_hosts_path,
                                fingerprints,
                                mismatch: false,
                                action: PendingRemoteAction::Connect {
                                    host_name: host_cfg.name,
                                    cwd: initial_path,
                                    password,
                                },
                            });
                        }
                        Ok(HostKeyCheckOutcome::Mismatch {
                            entry,
                            known_hosts_path,
                            actual,
                            ..
                        }) => {
                            return ConnectOutcome::NeedsTrust(KnownHostsPrompt {
                                entry,
                                host: host_cfg.host,
                                port: host_cfg.port,
                                known_hosts_path,
                                fingerprints: actual,
                                mismatch: true,
                                action: PendingRemoteAction::Connect {
                                    host_name: host_cfg.name,
                                    cwd: initial_path,
                                    password,
                                },
                            });
                        }
                        Err(e) => return ConnectOutcome::Err(e.msg),
                    }
                }

                let req = (!initial_path.trim().is_empty()).then_some(initial_path);
                match services::connect::browse_remote_dirs(&host_cfg.name, req, password.clone())
                    .await
                {
                    Ok(listing) => ConnectOutcome::Browsed {
                        host: host_cfg,
                        password,
                        listing,
                    },
                    Err(e) => ConnectOutcome::Err(e.msg),
                }
            })
            .await
            .unwrap_or_else(|e| ConnectOutcome::Err(e.to_string()));

        let _ = win_handle.update(cx, |_, window, cx| {
            let _ = weak.update(cx, |this, cx| {
                this.handle_async_outcome(outcome, window, cx);
            });
        });
    })
    .detach();
}

/// 后台将已选远端目录写回主机默认路径，建立并绑定 SSH 远端工作区会话。
pub(super) fn spawn_open_workspace_task(
    state: &mut SshWorkspaceDialogState,
    host_cfg: RemoteHost,
    cwd: String,
    password: Option<String>,
    cx: &mut Context<SshWorkspaceDialogState>,
) {
    let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
        return;
    };
    state.connecting = true;
    state.connect_stage = Some(RemoteConnectStage::Connecting);
    state.installed_cli_version = None;
    state.error = None;
    let win_handle = state.window_handle;
    cx.notify();

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<RemoteConnectStage>();
    let weak_prog = cx.entity().downgrade();
    cx.spawn(async move |_, cx| {
        while let Some(stage) = rx.recv().await {
            let _ = win_handle.update(cx, |_, _, cx| {
                let _ = weak_prog.update(cx, |this, cx| {
                    if let RemoteConnectStage::InstalledCli { ref version } = stage {
                        this.installed_cli_version = Some(version.clone());
                    }
                    this.connect_stage = Some(stage);
                    cx.notify();
                });
                cx.refresh_windows();
            });
        }
    })
    .detach();

    cx.spawn(async move |weak, cx| {
        let outcome = rt
            .spawn_agent(|agent| async move {
                let _ = services::connect::update_remote_host_default_cwd(&host_cfg.name, &cwd);
                let sid = match services::connect::remote_connect_with_progress(
                    &agent,
                    &host_cfg.name,
                    &cwd,
                    password,
                    Some(&tx),
                )
                .await
                {
                    Ok(s) => s,
                    Err(e) => return ConnectOutcome::Err(e.msg),
                };
                if let Err(e) = services::connect::remote_bind(&agent, &sid).await {
                    return ConnectOutcome::Err(e.msg);
                }
                ConnectOutcome::Connected { sid }
            })
            .await
            .unwrap_or_else(|e| ConnectOutcome::Err(e.to_string()));

        let _ = win_handle.update(cx, |_, window, cx| {
            let _ = weak.update(cx, |this, cx| {
                this.handle_async_outcome(outcome, window, cx);
            });
        });
    })
    .detach();
}
