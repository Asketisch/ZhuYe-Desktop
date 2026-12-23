//! `ChatView` SSH 远程会话状态徽章、断线保持横幅、`--resume` 重连与 `known_hosts` 弹窗集成。

use gpui_kit::{
    AnyElement, App, Context, ParentElement as _, StatefulInteractiveElement as _, Styled, div, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::connect::{HostKeyCheckOutcome, RemoteSessionInfo};

use crate::app::HostRuntime;
use crate::stores::AgentStore;
use crate::theme::tokens::{RADIUS_MD, ZhuyeTheme};
use crate::ui::connect::known_hosts_dialog::{
    KnownHostsPrompt, PendingRemoteAction, render_known_hosts_modal,
};
use crate::ui::conversation::chat_goal::goal_resume_card_key;
use crate::ui::conversation::chat_view::{ChatChromeKey, ChatView};
use crate::ui::harness::todo_capsule::spawn_git_meta_refresh;
use crate::ui::nav::{ChatViewMode, NavState};
use crate::ui::primitives::{ToastDispatch, badge_pill, pill_btn, tr, tr_vars};

/// 计算 `ChatView` Chrome 重绘指纹（含 `remote_status_rev` 以响应 SSH 断线/恢复事件）。
pub(crate) fn compute_chat_chrome_key(
    view: &ChatView,
    nav: &NavState,
    store: &AgentStore,
) -> ChatChromeKey {
    let st = store.state();
    let include_traj = view.todo_pop_open || nav.view_mode == ChatViewMode::Trajectory;
    let extra = include_traj
        .then(|| st.turns().last().map(|t| t.items.len()))
        .flatten();
    let used = st.tokens().map(|tk| tk.current_context_input());
    (
        st.loaded_session_id().map(str::to_owned),
        st.turns().is_empty(),
        st.turns().len(),
        crate::stores::queue::select_is_turn_running(st),
        crate::stores::queue::select_has_blocking_form_takeover(st),
        st.goal_active(),
        st.todos().len(),
        extra,
        used,
        st.remote_status_rev(),
        goal_resume_card_key(st.recoverable_goal()),
        st.plan_failover()
            .map(|b| format!("{}:{}:{}:{}", b.from, b.to, b.temporary, b.at)),
    )
}

enum ReconnectOutcome {
    NeedsPrompt(KnownHostsPrompt),
    Resumed,
    Failed(String),
}

impl ChatView {
    /// 异步拉取与当前会话匹配（或未绑会话时的前台 SSH）远程会话状态。
    pub(crate) fn refresh_remote_status(&self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let bound_id = self.bound_session_id.clone();
        let is_fg = host.agent.is_foreground_remote();
        cx.spawn(async move |weak, cx| {
            let found = host
                .spawn_agent(|agent| async move {
                    let list = services::connect::list_remote_sessions(&agent).await;
                    list.into_iter().find(|s| {
                        bound_id.as_deref() == Some(s.sid.as_str()) || (is_fg && s.is_foreground)
                    })
                })
                .await
                .ok()
                .flatten();
            let _ = weak.update(cx, |this, cx| {
                this.remote_session = found;
                cx.notify();
            });
        })
        .detach();
    }

    /// 渲染标题栏左侧的 SSH 会话连接状态徽章。
    pub(crate) fn render_remote_header_badge(
        &self,
        t: &ZhuyeTheme,
        cx: &App,
    ) -> Option<AnyElement> {
        let rs = self.remote_session.as_ref()?;
        if rs.connected {
            let cwd = if rs.cwd.is_empty() { "~" } else { &rs.cwd };
            let badge_text =
                if let Some(node_id) = zhuye_desktop_host::parse_tailscale_peer_key(&rs.host) {
                    let short: String = node_id.chars().take(16).collect();
                    tr_vars(
                        "chat.remote.badgeTailscale",
                        &[("peer", short), ("cwd", cwd.to_string())],
                        cx,
                    )
                } else {
                    tr_vars(
                        "chat.remoteConnected",
                        &[("host", rs.host.clone()), ("cwd", cwd.to_string())],
                        cx,
                    )
                };
            Some(badge_pill(badge_text, t.accent_soft, t.accent, t))
        } else {
            Some(badge_pill(
                tr("remote.ssh.disconnectedBadge", cx),
                t.danger_bg,
                t.danger,
                t,
            ))
        }
    }

    /// 远端 SSH 意外断开时在输入框上方展示阻塞回落告警与一键 `--resume` 重连条。
    pub(crate) fn render_remote_disconnect_banner(
        &self,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::Div> {
        let rs: &RemoteSessionInfo = self.remote_session.as_ref()?;
        if rs.connected {
            return None;
        }
        let title = tr_vars(
            "chat.remoteDisconnectedTitle",
            &[("host", rs.host.clone())],
            cx,
        );
        let desc = tr_vars(
            "chat.remoteDisconnectedDesc",
            &[("reason", rs.disconnect_reason.clone().unwrap_or_default())],
            cx,
        );
        let label = tr("chat.remoteReconnectBtn", cx);
        Some(
            div()
                .mx(px(16.0))
                .mb(px(6.0))
                .p(px(10.0))
                .rounded(px(RADIUS_MD))
                .bg(t.danger_bg)
                .border_1()
                .border_color(t.danger)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(t.danger)
                                .child(title),
                        )
                        .child(div().text_size(px(t.fs_xs)).text_color(t.fg_2).child(desc)),
                )
                .child(
                    pill_btn("chat-remote-resume", label, !self.remote_reconnecting, t).on_click(
                        cx.listener(|this, _, _, cx| {
                            if !this.remote_reconnecting {
                                this.reconnect_remote_session(true, cx);
                            }
                        }),
                    ),
                ),
        )
    }

    /// 渲染 `ChatView` 内挂起的 `known_hosts` 指纹核验模态浮层。
    pub(crate) fn render_remote_kh_overlay(
        &self,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let prompt = self.remote_kh_prompt.as_ref()?;
        let ec = cx.entity().downgrade();
        let et = cx.entity().downgrade();
        Some(render_known_hosts_modal(
            prompt,
            t,
            cx,
            move |app| {
                let _ = ec.update(app, |this, cx| {
                    this.remote_kh_prompt = None;
                    cx.notify();
                });
            },
            move |app| {
                let _ = et.update(app, |this, cx| {
                    this.confirm_trust_remote_host_key(cx);
                });
            },
        ))
    }

    fn confirm_trust_remote_host_key(&mut self, cx: &mut Context<Self>) {
        let Some(prompt) = self.remote_kh_prompt.take() else {
            return;
        };
        if prompt.mismatch {
            cx.notify();
            return;
        }
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let raw_lines: Vec<String> = prompt
            .fingerprints
            .into_iter()
            .map(|f| f.raw_line)
            .collect();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::connect::trust_remote_host_key(
                        &agent,
                        prompt.host,
                        Some(prompt.port),
                        raw_lines,
                    )
                    .await
                })
                .await;
            let _ = weak.update(cx, |this, cx| match res {
                Ok(Ok(path)) => {
                    let msg = tr_vars("remote.ssh.keyTrusted", &[("path", path)], cx);
                    ToastDispatch::info(cx, msg);
                    this.reconnect_remote_session(false, cx);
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

    fn reconnect_remote_session(&mut self, check_host_key: bool, cx: &mut Context<Self>) {
        let (Some(rs), Some(host)) = (
            self.remote_session.clone(),
            cx.try_global::<HostRuntime>().cloned(),
        ) else {
            return;
        };
        self.remote_reconnecting = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let outcome = host
                .spawn_agent(|agent| async move {
                    if check_host_key
                        && let Some(saved) = services::connect::list_remote_hosts(&agent)
                            .await
                            .unwrap_or_default()
                            .into_iter()
                            .find(|h| h.name == rs.host)
                    {
                        match services::connect::inspect_remote_host_key(
                            &agent,
                            Some(saved.name.clone()),
                            saved.host.clone(),
                            Some(saved.port),
                            saved.ssh_bin.clone(),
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
                                return ReconnectOutcome::NeedsPrompt(KnownHostsPrompt {
                                    entry,
                                    host,
                                    port,
                                    known_hosts_path,
                                    fingerprints,
                                    mismatch: false,
                                    action: PendingRemoteAction::Resume {
                                        host_name: rs.host,
                                        sid: rs.sid,
                                        cwd: (!rs.cwd.is_empty()).then_some(rs.cwd),
                                        password: None,
                                        open_chat: false,
                                    },
                                });
                            }
                            Ok(HostKeyCheckOutcome::Mismatch {
                                entry,
                                known_hosts_path,
                                actual,
                                ..
                            }) => {
                                return ReconnectOutcome::NeedsPrompt(KnownHostsPrompt {
                                    entry,
                                    host: saved.host,
                                    port: saved.port,
                                    known_hosts_path,
                                    fingerprints: actual,
                                    mismatch: true,
                                    action: PendingRemoteAction::Resume {
                                        host_name: rs.host,
                                        sid: rs.sid,
                                        cwd: (!rs.cwd.is_empty()).then_some(rs.cwd),
                                        password: None,
                                        open_chat: false,
                                    },
                                });
                            }
                            Err(e) => return ReconnectOutcome::Failed(e.msg),
                        }
                    }
                    match services::connect::remote_resume_with_password(
                        &agent,
                        rs.host,
                        rs.sid,
                        (!rs.cwd.is_empty()).then_some(rs.cwd),
                        None,
                    )
                    .await
                    {
                        Ok(_) => ReconnectOutcome::Resumed,
                        Err(e) => ReconnectOutcome::Failed(e.msg),
                    }
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.remote_reconnecting = false;
                match outcome {
                    Ok(ReconnectOutcome::NeedsPrompt(prompt)) => {
                        this.remote_kh_prompt = Some(prompt);
                    }
                    Ok(ReconnectOutcome::Resumed) => {
                        this.refresh_remote_status(cx);
                        spawn_git_meta_refresh(cx);
                        this.refresh_split_diff(cx);
                    }
                    Ok(ReconnectOutcome::Failed(msg)) => ToastDispatch::error(cx, msg),
                    Err(e) => ToastDispatch::error(cx, e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
