//! SSH 远程操作 `known_hosts` 预检、用户确认写入及异步动作分发。

use gpui_kit::Context;
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::connect::{
    HostKeyCheckOutcome, RemoteConnectStage, RemoteHistorySession,
};

use super::known_hosts_dialog::{KnownHostsPrompt, PendingRemoteAction};
use super::remote_page::RemotePageView;
use crate::app::HostRuntime;
use crate::stores::ShellUiHandle;
use crate::ui::nav::NavController;
use crate::ui::primitives::{ToastDispatch, tr, tr_vars};

enum ActionOutput {
    Probe(String),
    Boot(String),
    Connected(String),
    Resumed { sid: String, open_chat: bool },
    History(Vec<RemoteHistorySession>),
}

enum PreflightResult {
    NeedsPrompt(KnownHostsPrompt),
    ActionErr(String),
    ActionOk(ActionOutput),
}

impl RemotePageView {
    /// 用户点击「信任并继续」后写入 `known_hosts` 并重放挂起的 SSH 操作。
    pub(super) fn confirm_trust_host_key(&mut self, cx: &mut Context<Self>) {
        let Some(prompt) = self.kh_prompt.take() else {
            return;
        };
        if prompt.mismatch {
            cx.notify();
            return;
        }
        let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let raw_lines: Vec<String> = prompt
            .fingerprints
            .into_iter()
            .map(|f| f.raw_line)
            .collect();
        let host_s = prompt.host.clone();
        let port_v = prompt.port;
        let action = prompt.action;
        cx.spawn(async move |weak, cx| {
            let res = rt
                .spawn_agent(move |agent| async move {
                    services::connect::trust_remote_host_key(
                        &agent,
                        host_s,
                        Some(port_v),
                        raw_lines,
                    )
                    .await
                })
                .await;
            let _ = weak.update(cx, |this, cx| match res {
                Ok(Ok(path)) => {
                    let msg = tr_vars("remote.ssh.keyTrusted", &[("path", path)], cx);
                    ToastDispatch::info(cx, msg);
                    cx.notify();
                    this.dispatch_pending_action(action, false, cx);
                }
                Ok(Err(e)) => {
                    ToastDispatch::error(cx, e.msg);
                    cx.notify();
                }
                Err(e) => {
                    ToastDispatch::error(cx, e.to_string());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn dispatch_pending_action(
        &self,
        action: PendingRemoteAction,
        check_host_key: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let hosts = self.hosts.clone();
        let custom_ssh = self.ssh_bin_in.read(cx).value().trim().to_string();
        let (stage_tx, mut stage_rx) = tokio::sync::mpsc::unbounded_channel::<RemoteConnectStage>();
        let weak_prog = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            while let Some(stage) = stage_rx.recv().await {
                if weak_prog
                    .update(cx, |this, cx| {
                        match stage {
                            RemoteConnectStage::InstallingCli { relay: false } => {
                                this.probe_msg = Some(tr("remote.ssh.autoInstalling", cx));
                            }
                            RemoteConnectStage::InstallingCli { relay: true } => {
                                this.probe_msg = Some(tr("remote.ssh.autoInstallingRelay", cx));
                            }
                            RemoteConnectStage::InstalledCli { version } => {
                                let msg = tr_vars(
                                    "sshWorkspace.autoInstalledToast",
                                    &[("version", version)],
                                    cx,
                                );
                                this.probe_msg = Some(msg.clone());
                                ToastDispatch::info(cx, msg);
                            }
                            _ => {}
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        cx.spawn(async move |weak, cx| {
            let outcome = rt
                .spawn_agent(|agent| async move {
                    if check_host_key {
                        let (h_name, host, port, ssh_bin) = match &action {
                            PendingRemoteAction::Test {
                                host_name,
                                host,
                                port,
                                ..
                            } => {
                                let bin = host_name
                                    .as_deref()
                                    .and_then(|n| hosts.iter().find(|h| h.name == n))
                                    .and_then(|h| h.ssh_bin.clone())
                                    .or_else(|| (!custom_ssh.is_empty()).then_some(custom_ssh));
                                (host_name.clone(), host.clone(), *port, bin)
                            }
                            PendingRemoteAction::Bootstrap { host_name, .. }
                            | PendingRemoteAction::Connect { host_name, .. }
                            | PendingRemoteAction::Resume { host_name, .. }
                            | PendingRemoteAction::History { host_name, .. } => {
                                if let Some(saved) = hosts.iter().find(|h| h.name == *host_name) {
                                    (
                                        Some(saved.name.clone()),
                                        saved.host.clone(),
                                        saved.port,
                                        saved.ssh_bin.clone(),
                                    )
                                } else {
                                    (Some(host_name.clone()), String::new(), 22, None)
                                }
                            }
                        };
                        if !host.is_empty() {
                            match services::connect::inspect_remote_host_key(
                                &agent,
                                h_name,
                                host.clone(),
                                Some(port),
                                ssh_bin,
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
                                    return PreflightResult::NeedsPrompt(KnownHostsPrompt {
                                        entry,
                                        host,
                                        port,
                                        known_hosts_path,
                                        fingerprints,
                                        mismatch: false,
                                        action,
                                    });
                                }
                                Ok(HostKeyCheckOutcome::Mismatch {
                                    entry,
                                    known_hosts_path,
                                    actual,
                                    ..
                                }) => {
                                    return PreflightResult::NeedsPrompt(KnownHostsPrompt {
                                        entry,
                                        host,
                                        port,
                                        known_hosts_path,
                                        fingerprints: actual,
                                        mismatch: true,
                                        action,
                                    });
                                }
                                Err(e) => return PreflightResult::ActionErr(e.msg),
                            }
                        }
                    }
                    run_action(&agent, action, Some(&stage_tx)).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                apply_action_outcome(this, outcome.map_err(|e| e.to_string()), cx)
            });
        })
        .detach();
    }
}

async fn run_action(
    agent: &zhuye_desktop_host::MinimalAgent,
    action: PendingRemoteAction,
    stage_tx: Option<&tokio::sync::mpsc::UnboundedSender<RemoteConnectStage>>,
) -> PreflightResult {
    match action {
        PendingRemoteAction::Test {
            host_name,
            host,
            port,
            user,
            password,
        } => {
            match services::connect::test_remote_host_with_password(
                agent,
                host_name,
                host,
                Some(port),
                user,
                password,
            )
            .await
            {
                Ok(v) => PreflightResult::ActionOk(ActionOutput::Probe(v)),
                Err(e) => PreflightResult::ActionErr(e.msg),
            }
        }
        PendingRemoteAction::Bootstrap {
            host_name,
            password,
        } => {
            match services::connect::bootstrap_remote_host_with_progress(
                agent, &host_name, password, stage_tx,
            )
            .await
            {
                Ok(v) => PreflightResult::ActionOk(ActionOutput::Boot(v)),
                Err(e) => PreflightResult::ActionErr(e.msg),
            }
        }
        PendingRemoteAction::Connect {
            host_name,
            cwd,
            password,
        } => {
            match services::connect::remote_connect_with_progress(
                agent, &host_name, &cwd, password, stage_tx,
            )
            .await
            {
                Ok(sid) => PreflightResult::ActionOk(ActionOutput::Connected(sid)),
                Err(e) => PreflightResult::ActionErr(e.msg),
            }
        }
        PendingRemoteAction::Resume {
            host_name,
            sid,
            cwd,
            password,
            open_chat,
        } => {
            match services::connect::remote_resume_with_progress(
                agent, host_name, sid, cwd, password, stage_tx,
            )
            .await
            {
                Ok(rsid) => PreflightResult::ActionOk(ActionOutput::Resumed {
                    sid: rsid,
                    open_chat,
                }),
                Err(e) => PreflightResult::ActionErr(e.msg),
            }
        }
        PendingRemoteAction::History {
            host_name,
            password,
        } => {
            match services::connect::list_remote_history_sessions(
                agent,
                &host_name,
                Some(20),
                password,
            )
            .await
            {
                Ok(list) => PreflightResult::ActionOk(ActionOutput::History(list)),
                Err(e) => PreflightResult::ActionErr(e.msg),
            }
        }
    }
}

fn apply_action_outcome(
    this: &mut RemotePageView,
    outcome: Result<PreflightResult, String>,
    cx: &mut Context<RemotePageView>,
) {
    match outcome {
        Ok(PreflightResult::NeedsPrompt(prompt)) => {
            this.kh_prompt = Some(prompt);
            cx.notify();
        }
        Ok(PreflightResult::ActionErr(msg)) => {
            this.probe_msg = Some(msg.clone());
            ToastDispatch::error(cx, msg);
            cx.notify();
        }
        Ok(PreflightResult::ActionOk(out)) => match out {
            ActionOutput::Probe(v) => {
                this.probe_msg = Some(tr_vars("remote.ssh.probeOk", &[("val", v)], cx));
                cx.notify();
            }
            ActionOutput::Boot(v) => {
                this.probe_msg = Some(tr_vars("remote.ssh.bootOk", &[("val", v)], cx));
                cx.notify();
            }
            ActionOutput::Connected(sid) => {
                let msg = tr_vars("remote.ssh.connectedSid", &[("sid", sid)], cx);
                ToastDispatch::info(cx, msg);
                this.refresh(cx);
            }
            ActionOutput::Resumed { sid, open_chat } => {
                let msg = tr_vars("remote.ssh.resumedSid", &[("sid", sid.clone())], cx);
                ToastDispatch::info(cx, msg);
                this.refresh(cx);
                if open_chat {
                    if let Some(shell) = cx.try_global::<ShellUiHandle>().cloned() {
                        shell.0.update(cx, |s, cx| s.close_settings(cx));
                    }
                    NavController::open_session(sid, cx);
                }
            }
            ActionOutput::History(list) => {
                this.history = list;
                cx.notify();
            }
        },
        Err(e) => ToastDispatch::error(cx, e),
    }
}
