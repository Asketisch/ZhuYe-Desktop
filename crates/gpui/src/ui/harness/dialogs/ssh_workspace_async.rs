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

/// 后台加载已保存的 SSH 主机列表并回填弹窗下拉选项。
pub(super) fn spawn_load_hosts_task(
    win_h: gpui_kit::AnyWindowHandle,
    cx: &mut Context<SshWorkspaceDialogState>,
) {
    let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
        return;
    };
    cx.spawn(async move |weak, cx| {
        let hosts = rt
            .spawn_agent(|agent| async move {
                services::connect::list_remote_hosts(&agent)
                    .await
                    .unwrap_or_default()
            })
            .await
            .unwrap_or_default();
        let _ = win_h.update(cx, |_, window, cx| {
            let _ = weak.update(cx, |this, cx| {
                this.apply_loaded_hosts(hosts, window, cx);
            });
        });
    })
    .detach();
}

/// 后台保存新主机配置并在需要时核验主机密钥、拉取远端目录树。
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_save_and_browse_task(
    state: &mut SshWorkspaceDialogState,
    alias: String,
    host_addr: String,
    port: Option<u16>,
    user: Option<String>,
    password: Option<String>,
    default_cwd: Option<String>,
    resolved_cwd: String,
    cx: &mut Context<SshWorkspaceDialogState>,
) {
    let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
        return;
    };
    state.connecting = true;
    state.connect_stage = Some(RemoteConnectStage::Connecting);
    state.error = None;
    state.kh_prompt = None;
    let win_handle = state.window_handle;
    cx.notify();

    cx.spawn(async move |weak, cx| {
        let save_res = rt
            .spawn_agent(|agent| async move {
                services::connect::save_remote_host_options(
                    &agent,
                    alias.clone(),
                    host_addr,
                    port,
                    user,
                    password.clone(),
                    true,
                    default_cwd,
                    None,
                )
                .await
                .map(|updated| (updated, alias, password))
            })
            .await;

        let _ = win_handle.update(cx, |_, window, cx| {
            let _ = weak.update(cx, |this, cx| match save_res {
                Ok(Ok((updated, alias, password))) => {
                    let target = updated.iter().find(|h| h.name == alias).cloned();
                    this.hosts = updated;
                    this.selected_host = Some(alias);
                    this.creating_new = false;
                    if let Some(host_cfg) = target {
                        this.connecting = false;
                        spawn_browse_task(this, host_cfg, resolved_cwd, password, true, cx);
                    } else {
                        this.connecting = false;
                        this.connect_stage = None;
                        cx.notify();
                    }
                }
                Ok(Err(e)) => {
                    this.connecting = false;
                    this.connect_stage = None;
                    this.error = Some(e.msg);
                    cx.notify();
                }
                Err(e) => {
                    this.connecting = false;
                    this.connect_stage = None;
                    this.error = Some(e.to_string());
                    cx.notify();
                }
            });
            let _ = window;
        });
    })
    .detach();
}

/// 信任主机公钥后延续目录浏览的参数包。
pub(super) struct TrustAndBrowseReq {
    pub(super) host: String,
    pub(super) port: u16,
    pub(super) raw_lines: Vec<String>,
    pub(super) host_cfg: RemoteHost,
    pub(super) cwd: String,
    pub(super) password: Option<String>,
}

/// 后台写入受信任的主机公钥指纹并继续浏览远端目录。
pub(super) fn spawn_trust_and_browse_task(
    state: &mut SshWorkspaceDialogState,
    req: TrustAndBrowseReq,
    cx: &mut Context<SshWorkspaceDialogState>,
) {
    let TrustAndBrowseReq {
        host,
        port,
        raw_lines,
        host_cfg,
        cwd,
        password,
    } = req;
    let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
        return;
    };
    state.connecting = true;
    state.error = None;
    let win_handle = state.window_handle;
    cx.notify();

    cx.spawn(async move |weak, cx| {
        let trust_res = rt
            .spawn_agent(|agent| async move {
                services::connect::trust_remote_host_key(&agent, host, Some(port), raw_lines).await
            })
            .await;

        let _ = win_handle.update(cx, |_, window, cx| {
            let _ = weak.update(cx, |this, cx| {
                this.connecting = false;
                match trust_res {
                    Ok(Ok(path)) => {
                        let msg = crate::ui::primitives::tr_vars(
                            "remote.ssh.keyTrusted",
                            &[("path", path)],
                            cx,
                        );
                        crate::ui::primitives::ToastDispatch::info(cx, msg);
                        spawn_browse_task(this, host_cfg, cwd, password, false, cx);
                    }
                    Ok(Err(e)) => {
                        this.error = Some(e.msg);
                        cx.notify();
                    }
                    Err(e) => {
                        this.error = Some(e.to_string());
                        cx.notify();
                    }
                }
            });
            let _ = window;
        });
    })
    .detach();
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
            .spawn_agent(|agent| async move {
                if check_host_key {
                    match services::connect::inspect_remote_host_key(
                        &agent,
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
                match services::connect::browse_remote_dirs(
                    &agent,
                    &host_cfg.name,
                    req,
                    password.clone(),
                )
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
                let _ =
                    services::connect::update_remote_host_default_cwd(&agent, &host_cfg.name, &cwd)
                        .await;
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
