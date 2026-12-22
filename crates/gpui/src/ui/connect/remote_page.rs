//! 远程设备接入与 SSH 远程开发视图（`NavRoute::Remote` + 设置 `remote` 档）。
//!
//! 顶部概览条 + 限宽居中 Bento 控制中心布局，拆分 `remote_overview.rs` 保持 ≤ 500 行。

use gpui_kit::component::input::InputState;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::connect::{
    BootstrapStrategy, LocalCliStatus, RemoteConfigSnapshot, RemoteHistorySession, RemoteHost,
    RemoteSessionInfo, TailscaleMeshDiscovery, TailscaleStatus, TailscaleTrustMode,
};

use super::known_hosts_dialog::{KnownHostsPrompt, render_known_hosts_modal};
use super::mirror_accel_bar::MirrorAccelBar;
use crate::app::HostRuntime;
use crate::i18n::I18nState;
use crate::theme::tokens::RADIUS_SM;
use crate::ui::nav::NavController;
use crate::ui::primitives::{ToastDispatch, icon_btn, pill_btn, theme, tr};

/// 远程接入与 SSH 开发控制页实体。
pub struct RemotePageView {
    embedded: bool,
    pub(super) remote_ext_ready: bool,
    pub(super) remote_ext_installed: bool,
    pub(super) remote_ext_installing: bool,
    pub(super) config: Option<RemoteConfigSnapshot>,
    pub(super) tailscale: Option<TailscaleStatus>,
    pub(super) mesh: Option<TailscaleMeshDiscovery>,
    pub(super) mesh_scanning: bool,
    pub(super) manual_peer_in: Entity<InputState>,
    pub(super) probing_manual: bool,
    pub(super) local_cli: Option<LocalCliStatus>,
    pub(super) cli_busy: bool,
    pub(super) share_workspaces: bool,
    pub(super) auto_start_daemon: bool,
    pub(super) enable_mobile_web: bool,
    pub(super) qr_include_token: bool,
    pub(super) allow_remote_write: bool,
    pub(super) trust_mode: TailscaleTrustMode,
    pub(super) local_cli_pin_submodule: bool,
    pub(super) ssh_auto_upgrade_cli: bool,
    pub(super) ssh_bootstrap_strategy: BootstrapStrategy,
    pub(super) mirror_accel_bar: Entity<MirrorAccelBar>,
    pub(super) daemon_cmd: String,
    pub(super) hosts: Vec<RemoteHost>,
    pub(super) sessions: Vec<RemoteSessionInfo>,
    pub(super) history: Vec<RemoteHistorySession>,
    pub(super) status_port: Option<u16>,
    pub(super) probe_msg: Option<String>,
    pub(super) kh_prompt: Option<KnownHostsPrompt>,
    pub(super) sync_local_models: bool,
    pub(super) host_in: Entity<InputState>,
    pub(super) port_in: Entity<InputState>,
    pub(super) token_in: Entity<InputState>,
    pub(super) ssh_name_in: Entity<InputState>,
    pub(super) ssh_host_in: Entity<InputState>,
    pub(super) ssh_port_in: Entity<InputState>,
    pub(super) ssh_user_in: Entity<InputState>,
    pub(super) ssh_pass_in: Entity<InputState>,
    pub(super) ssh_cwd_in: Entity<InputState>,
    pub(super) ssh_bin_in: Entity<InputState>,
}

impl RemotePageView {
    pub fn new(embedded: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ph_host = tr("remote.phHost", cx);
        let ph_tok = tr("remote.phToken", cx);
        let ph_alias = tr("remote.phAlias", cx);
        let ph_ip = tr("remote.phIp", cx);
        let ph_user = tr("remote.phUser", cx);
        let ph_pass = tr("remote.ssh.phPassword", cx);
        let ph_cwd = tr("remote.phCwd", cx);
        let ph_ssh_bin = tr("remote.ssh.phSshBin", cx);
        let ph_manual = tr("remote.mesh.manualPh", cx);
        let mut this = Self {
            embedded,
            remote_ext_ready: false,
            remote_ext_installed: false,
            remote_ext_installing: false,
            config: None,
            tailscale: None,
            mesh: None,
            mesh_scanning: false,
            manual_peer_in: cx.new(|cx| InputState::new(window, cx).placeholder(ph_manual)),
            probing_manual: false,
            local_cli: None,
            cli_busy: false,
            share_workspaces: true,
            auto_start_daemon: true,
            enable_mobile_web: true,
            qr_include_token: false,
            allow_remote_write: true,
            trust_mode: TailscaleTrustMode::SameUserAuto,
            local_cli_pin_submodule: true,
            ssh_auto_upgrade_cli: true,
            ssh_bootstrap_strategy: BootstrapStrategy::default(),
            mirror_accel_bar: cx.new(|cx| {
                MirrorAccelBar::new("remote-mirror-auto", "remote-mirror-direct", window, cx)
            }),
            daemon_cmd: String::new(),
            hosts: Vec::new(),
            sessions: Vec::new(),
            history: Vec::new(),
            status_port: None,
            probe_msg: None,
            kh_prompt: None,
            sync_local_models: true,
            host_in: cx.new(|cx| InputState::new(window, cx).placeholder(ph_host)),
            port_in: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value("4732")
                    .placeholder("4732")
            }),
            token_in: cx.new(|cx| InputState::new(window, cx).placeholder(ph_tok)),
            ssh_name_in: cx.new(|cx| InputState::new(window, cx).placeholder(ph_alias)),
            ssh_host_in: cx.new(|cx| InputState::new(window, cx).placeholder(ph_ip)),
            ssh_port_in: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value("22")
                    .placeholder("22")
            }),
            ssh_user_in: cx.new(|cx| InputState::new(window, cx).placeholder(ph_user)),
            ssh_pass_in: cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(true)
                    .placeholder(ph_pass)
            }),
            ssh_cwd_in: cx.new(|cx| InputState::new(window, cx).placeholder(ph_cwd)),
            ssh_bin_in: cx.new(|cx| InputState::new(window, cx).placeholder(ph_ssh_bin)),
        };
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let pairs = [
                (&this.host_in, "remote.phHost"),
                (&this.token_in, "remote.phToken"),
                (&this.manual_peer_in, "remote.mesh.manualPh"),
                (&this.ssh_name_in, "remote.phAlias"),
                (&this.ssh_host_in, "remote.phIp"),
                (&this.ssh_user_in, "remote.phUser"),
                (&this.ssh_pass_in, "remote.ssh.phPassword"),
                (&this.ssh_cwd_in, "remote.phCwd"),
                (&this.ssh_bin_in, "remote.ssh.phSshBin"),
            ];
            for (ent, key) in pairs {
                let ph = tr(key, cx);
                ent.update(cx, |st, cx| st.set_placeholder(ph, window, cx));
            }
            cx.notify();
        })
        .detach();
        this.refresh(cx);
        this
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.remote_ext_installed =
            zhuye_desktop_host::remote_ext::installed_remote_plugin_entry().is_some();
        self.remote_ext_ready = services::connect::is_remote_extension_ready(&host.agent);

        let snap = services::connect::get_remote_config(&host.agent);
        self.share_workspaces = snap.share_workspaces;
        self.auto_start_daemon = snap.auto_start_daemon;
        self.enable_mobile_web = snap.enable_mobile_web;
        self.allow_remote_write = snap.allow_remote_write;
        self.trust_mode = snap.trust_mode;
        self.local_cli_pin_submodule = snap.local_cli_pin_submodule;
        self.config = Some(snap);

        if !self.remote_ext_ready {
            self.hosts.clear();
            self.sessions.clear();
            self.tailscale = None;
            self.mesh = None;
            self.status_port = None;
            cx.notify();
            return;
        }

        self.status_port = services::connect::status_server_state(&host.agent);
        cx.notify();
        let host_fast = host.clone();
        cx.spawn(async move |weak, cx| {
            let res = host_fast
                .spawn_agent(|agent| async move {
                    let hosts = services::connect::list_remote_hosts(&agent)
                        .await
                        .unwrap_or_default();
                    let sess = services::connect::list_remote_sessions(&agent).await;
                    (hosts, sess)
                })
                .await;
            if let Ok((hosts, sess)) = res {
                let _ = weak.update(cx, |this, cx| {
                    this.hosts = hosts;
                    this.sessions = sess;
                    cx.notify();
                });
            }
        })
        .detach();
        let host_cli = host.clone();
        cx.spawn(async move |weak, cx| {
            let res = host_cli
                .spawn_agent(|agent| async move {
                    let cmd = services::connect::tailscale_daemon_command(&agent)
                        .await
                        .unwrap_or_default();
                    let local_cli = services::connect::local_cli_status().await;
                    (cmd, local_cli)
                })
                .await;
            if let Ok((cmd, local_cli)) = res {
                let _ = weak.update(cx, |this, cx| {
                    this.daemon_cmd = cmd;
                    this.local_cli = Some(local_cli);
                    cx.notify();
                });
            }
        })
        .detach();
        cx.spawn(async move |weak, cx| {
            let mesh = host
                .spawn_agent(|agent| async move {
                    services::connect::discover_tailscale_mesh(&agent).await
                })
                .await;
            if let Ok(Ok(mesh)) = mesh {
                let _ = weak.update(cx, |this, cx| {
                    this.tailscale = Some(mesh.local_status.clone());
                    this.status_port = mesh.local_server_port.or(this.status_port);
                    this.mesh = Some(mesh);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn quick_install_or_enable(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        if self.remote_ext_installing {
            return;
        }
        let installed = self.remote_ext_installed;
        self.remote_ext_installing = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(move |agent| async move {
                    if installed {
                        let snap = services::plugins::remote_connect_status(&agent).await;
                        if let Some(id) = snap.installed_id {
                            services::plugins::toggle_plugin(&agent, id, true).await?;
                        }
                        Ok::<_, zhuye_desktop_host::error::HostError>(())
                    } else {
                        let _ = services::plugins::download_and_install_remote_connect(
                            &agent, None, None, None, None, true, None, None,
                        )
                        .await?;
                        Ok(())
                    }
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.remote_ext_installing = false;
                match res {
                    Ok(Ok(())) => {
                        let key = if installed {
                            "marketplace.rcToggledToast"
                        } else {
                            "marketplace.rcInstalledToast"
                        };
                        let msg = tr(key, cx);
                        ToastDispatch::info(cx, msg);
                        crate::ui::nav::ShellActions::sync_active_plugins(cx);
                        this.refresh(cx);
                    }
                    Ok(Err(e)) => ToastDispatch::error(cx, e.msg),
                    Err(e) => ToastDispatch::error(cx, e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for RemotePageView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let pad = if self.embedded { 14.0 } else { 22.0 };
        let entity_cancel = cx.entity().downgrade();
        let entity_trust = cx.entity().downgrade();
        div()
            .id("remote-page-root")
            .relative()
            .size_full()
            .min_w(px(0.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(t.bg)
            .child(
                div()
                    .px(px(pad))
                    .py(px(12.0))
                    .border_b_1()
                    .border_color(t.line)
                    .bg(t.bg)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .when(!self.embedded, |row| {
                                row.child(
                                    icon_btn("remote-back", IconName::ArrowLeft, false, &t)
                                        .on_click(|_, _, cx| NavController::go_chat(cx)),
                                )
                            })
                            .child(
                                div()
                                    .w(px(28.0))
                                    .h(px(28.0))
                                    .rounded(px(RADIUS_SM))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.line)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        Icon::new(IconName::Globe).size(px(15.0)).text_color(t.fg),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(t.fs_md))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(tr("remote.title", cx)),
                            ),
                    )
                    .child(
                        pill_btn("remote-refresh", tr("common.refresh", cx), false, &t)
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    ),
            )
            .child(
                div()
                    .id("remote-scroll")
                    .flex_1()
                    .min_w(px(0.0))
                    .overflow_y_scrollbar()
                    .p(px(pad))
                    .child(
                        div()
                            .w_full()
                            .max_w(px(1080.0))
                            .mx_auto()
                            .flex()
                            .flex_col()
                            .gap(px(14.0))
                            .when(!self.remote_ext_ready, |d| {
                                d.child(self.render_remote_ext_gate(&t, cx))
                            })
                            .when(self.remote_ext_ready, |d| {
                                d.child(self.render_overview_strip(&t, cx))
                                    .child(self.render_mobile_web_card(&t, cx))
                                    .child(self.render_ssh(&t, cx))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .flex_wrap()
                                            .items_start()
                                            .gap(px(14.0))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w(px(320.0))
                                                    .child(self.render_ios_and_tailscale(&t, cx)),
                                            )
                                            .child(
                                                div().flex_1().min_w(px(320.0)).child(
                                                    self.render_local_cli_and_mirror(&t, cx),
                                                ),
                                            ),
                                    )
                                    .child(self.render_tailscale_mesh(&t, cx))
                            }),
                    ),
            )
            .when_some(self.kh_prompt.clone(), move |root, prompt| {
                let ec = entity_cancel.clone();
                let et = entity_trust.clone();
                root.child(render_known_hosts_modal(
                    &prompt,
                    &t,
                    cx,
                    move |app| {
                        let _ = ec.update(app, |this, cx| {
                            this.kh_prompt = None;
                            cx.notify();
                        });
                    },
                    move |app| {
                        let _ = et.update(app, |this, cx| {
                            this.confirm_trust_host_key(cx);
                        });
                    },
                ))
            })
    }
}
