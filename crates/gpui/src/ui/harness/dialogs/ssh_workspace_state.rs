//! SSH 远程工作区建连弹窗状态机（选择已保存主机或快捷新建主机、`known_hosts` 核验与远端绑定打开）。

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, FocusHandle, Focusable, Window,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::connect::{
    RemoteConnectStage, RemoteDirBrowseListing, RemoteHost,
};

use super::ssh_workspace_async::{self, ConnectOutcome};
use crate::ui::connect::known_hosts_dialog::{KnownHostsPrompt, PendingRemoteAction};
use crate::ui::nav::NavController;
use crate::ui::primitives::{ToastDispatch, tr, tr_vars};

/// SSH 远程工作区建连弹窗两步状态流。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SshDialogStep {
    HostConfig,
    PickDirectory,
}

/// SSH 远程工作区建连与目录选择弹窗受控状态实体。
pub(crate) struct SshWorkspaceDialogState {
    pub(crate) window_handle: AnyWindowHandle,
    pub(crate) return_focus: Option<FocusHandle>,
    pub(crate) step: SshDialogStep,
    pub(crate) hosts: Vec<RemoteHost>,
    pub(crate) selected_host: Option<String>,
    pub(crate) creating_new: bool,
    pub(crate) in_name: Entity<InputState>,
    pub(crate) in_host: Entity<InputState>,
    pub(crate) in_port: Entity<InputState>,
    pub(crate) in_user: Entity<InputState>,
    pub(crate) in_cwd: Entity<InputState>,
    pub(crate) in_password: Entity<InputState>,
    pub(crate) in_browse_path: Entity<InputState>,
    pub(crate) active_host: Option<RemoteHost>,
    pub(crate) pending_password: Option<String>,
    pub(crate) browse_listing: Option<RemoteDirBrowseListing>,
    pub(crate) selected_dir: String,
    pub(crate) connecting: bool,
    pub(crate) connect_stage: Option<RemoteConnectStage>,
    pub(crate) installed_cli_version: Option<String>,
    pub(crate) error: Option<String>,
    pub(crate) kh_prompt: Option<KnownHostsPrompt>,
    pub(crate) focus_handle: FocusHandle,
}

impl Drop for SshWorkspaceDialogState {
    fn drop(&mut self) {
        if let Some(mut pw) = self.pending_password.take() {
            pw.clear();
        }
    }
}

impl Focusable for SshWorkspaceDialogState {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl SshWorkspaceDialogState {
    /// 初始化 SSH 远程工作区弹窗状态并预载已保存主机与默认工作目录。
    pub(crate) fn new(
        window_handle: AnyWindowHandle,
        return_focus: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hosts = services::connect::list_remote_hosts();
        let selected_host = hosts.first().map(|h| h.name.clone());
        let creating_new = hosts.is_empty();
        let initial_cwd = hosts
            .first()
            .and_then(|h| h.default_cwd.clone())
            .unwrap_or_default();

        let ph_name = tr("remote.ssh.namePlaceholder", cx);
        let ph_host = tr("remote.ssh.hostPlaceholder", cx);
        let ph_port = tr("remote.ssh.portPlaceholder", cx);
        let ph_user = tr("remote.ssh.userPlaceholder", cx);
        let ph_cwd = tr("remote.ssh.cwdPlaceholder", cx);
        let ph_pwd = tr("remote.ssh.phPassword", cx);

        let in_name = cx.new(|cx| InputState::new(window, cx).placeholder(ph_name));
        let in_host = cx.new(|cx| InputState::new(window, cx).placeholder(ph_host));
        let in_port = cx.new(|cx| {
            let mut st = InputState::new(window, cx).placeholder(ph_port);
            st.set_value("22", window, cx);
            st
        });
        let in_user = cx.new(|cx| InputState::new(window, cx).placeholder(ph_user));
        let in_cwd = cx.new(|cx| {
            let mut st = InputState::new(window, cx).placeholder(ph_cwd);
            if !initial_cwd.is_empty() {
                st.set_value(initial_cwd, window, cx);
            }
            st
        });
        let in_password = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(ph_pwd));
        let ph_browse = tr("sshWorkspace.browsePathPlaceholder", cx);
        let in_browse_path = cx.new(|cx| InputState::new(window, cx).placeholder(ph_browse));
        cx.subscribe_in(
            &in_browse_path,
            window,
            |this, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.browse_from_input(cx);
                }
            },
        )
        .detach();

        Self {
            window_handle,
            return_focus,
            step: SshDialogStep::HostConfig,
            hosts,
            selected_host,
            creating_new,
            in_name,
            in_host,
            in_port,
            in_user,
            in_cwd,
            in_password,
            in_browse_path,
            active_host: None,
            pending_password: None,
            browse_listing: None,
            selected_dir: String::new(),
            connecting: false,
            connect_stage: None,
            installed_cli_version: None,
            error: None,
            kh_prompt: None,
            focus_handle: cx.focus_handle(),
        }
    }

    /// 切换选中的已保存 SSH 主机并回填默认远端工作目录。
    pub(crate) fn select_host(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_host = Some(name.to_string());
        self.creating_new = false;
        self.error = None;
        self.kh_prompt = None;
        let next_cwd = self
            .hosts
            .iter()
            .find(|h| h.name == name)
            .and_then(|h| h.default_cwd.clone())
            .unwrap_or_default();
        self.in_cwd
            .update(cx, |s, cx| s.set_value(next_cwd, window, cx));
        cx.notify();
        cx.refresh_windows();
    }

    /// 在选择已有主机与快捷新建 SSH 主机之间切换。
    pub(crate) fn toggle_new_host(&mut self, cx: &mut Context<Self>) {
        self.creating_new = !self.creating_new;
        self.error = None;
        self.kh_prompt = None;
        cx.notify();
        cx.refresh_windows();
    }

    /// 统一主确认按钮：第一步连机并浏览远程目录，第二步以选中目录作为工作区打开。
    pub(crate) fn submit_primary(&mut self, cx: &mut Context<Self>) {
        match self.step {
            SshDialogStep::HostConfig => self.submit_connect(cx),
            SshDialogStep::PickDirectory => self.confirm_open_selected_dir(cx),
        }
    }

    /// 回到第一步修改或切换 SSH 主机。
    pub(crate) fn back_to_host_step(&mut self, cx: &mut Context<Self>) {
        if self.connecting {
            return;
        }
        self.step = SshDialogStep::HostConfig;
        self.error = None;
        self.connect_stage = None;
        self.installed_cli_version = None;
        self.browse_listing = None;
        cx.notify();
        cx.refresh_windows();
    }

    /// 单击目录行选定目标远程工作区路径。
    pub(crate) fn select_dir(&mut self, path: &str, cx: &mut Context<Self>) {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return;
        }
        self.selected_dir = trimmed.to_string();
        cx.notify();
        cx.refresh_windows();
    }

    /// 浏览到上级目录。
    pub(crate) fn browse_parent(&mut self, cx: &mut Context<Self>) {
        let Some(parent) = self
            .browse_listing
            .as_ref()
            .and_then(|l| l.parent_dir.clone())
        else {
            return;
        };
        self.browse_path(Some(parent), cx);
    }

    /// 从路径输入框读取远端目标路径并刷新目录列表。
    pub(crate) fn browse_from_input(&mut self, cx: &mut Context<Self>) {
        let raw = self.in_browse_path.read(cx).value().trim().to_string();
        self.browse_path((!raw.is_empty()).then_some(raw), cx);
    }

    /// 刷新第二步远程目录树（进入子目录或指定路径）。
    pub(crate) fn browse_path(&mut self, path: Option<String>, cx: &mut Context<Self>) {
        if self.connecting {
            return;
        }
        let Some(host_cfg) = self.active_host.clone() else {
            return;
        };
        let pw = self.pending_password.clone();
        self.launch_browse(host_cfg, path.unwrap_or_default(), pw, false, cx);
    }

    fn confirm_open_selected_dir(&mut self, cx: &mut Context<Self>) {
        if self.connecting {
            return;
        }
        let Some(host_cfg) = self.active_host.clone() else {
            return;
        };
        let chosen = self.selected_dir.trim().to_string();
        let cwd = if !chosen.is_empty() {
            chosen
        } else {
            self.browse_listing
                .as_ref()
                .map(|l| l.current_dir.clone())
                .unwrap_or_default()
        };
        let pw = self.pending_password.clone();
        self.launch_open_workspace(host_cfg, cwd, pw, cx);
    }

    /// 提交第一步连接：校验/保存主机配置并预检密钥，连接成功后拉取远端目录树进入目录选择。
    pub(crate) fn submit_connect(&mut self, cx: &mut Context<Self>) {
        if self.connecting {
            return;
        }
        let cwd = self.in_cwd.read(cx).value().trim().to_string();
        let password_raw = self.in_password.read(cx).value().trim().to_string();
        let password = (!password_raw.is_empty()).then_some(password_raw);

        let target = if self.creating_new {
            let host_addr = self.in_host.read(cx).value().trim().to_string();
            if host_addr.is_empty() {
                self.error = Some(tr("sshWorkspace.errHostRequired", cx));
                cx.notify();
                return;
            }
            let raw_name = self.in_name.read(cx).value().trim().to_string();
            let alias = if raw_name.is_empty() {
                host_addr.clone()
            } else {
                raw_name
            };
            let port = self.in_port.read(cx).value().trim().parse::<u16>().ok();
            let user_raw = self.in_user.read(cx).value().trim().to_string();
            let user = (!user_raw.is_empty()).then_some(user_raw);
            let default_cwd = (!cwd.is_empty()).then_some(cwd.clone());
            match services::connect::save_remote_host_options(
                alias.clone(),
                host_addr,
                port,
                user,
                password.clone(),
                true,
                default_cwd,
                None,
            ) {
                Ok(updated) => {
                    self.hosts = updated;
                    self.selected_host = Some(alias.clone());
                    self.creating_new = false;
                    self.hosts.iter().find(|h| h.name == alias).cloned()
                }
                Err(e) => {
                    self.error = Some(e.msg);
                    cx.notify();
                    return;
                }
            }
        } else {
            self.selected_host
                .as_deref()
                .and_then(|sel| self.hosts.iter().find(|h| h.name == sel).cloned())
        };

        let Some(host_cfg) = target else {
            self.error = Some(tr("sshWorkspace.errSelectHost", cx));
            cx.notify();
            return;
        };
        let resolved_cwd = if cwd.is_empty() {
            host_cfg.default_cwd.clone().unwrap_or_default()
        } else {
            cwd
        };
        self.launch_browse(host_cfg, resolved_cwd, password, true, cx);
    }

    /// 用户确认信任 `known_hosts` 主机公钥指纹后继续连接并加载远程目录列表。
    pub(crate) fn trust_and_continue(&mut self, cx: &mut Context<Self>) {
        let Some(prompt) = self.kh_prompt.take() else {
            return;
        };
        if prompt.mismatch {
            // 指纹冲突属于高危风险，绝不允许由此入口直接覆写。
            self.kh_prompt = Some(prompt);
            cx.notify();
            return;
        }
        let raw_lines: Vec<String> = prompt
            .fingerprints
            .into_iter()
            .map(|f| f.raw_line)
            .collect();
        match services::connect::trust_remote_host_key(prompt.host, Some(prompt.port), raw_lines) {
            Ok(path) => {
                let msg = tr_vars("remote.ssh.keyTrusted", &[("path", path)], cx);
                ToastDispatch::info(cx, msg);
            }
            Err(e) => {
                self.error = Some(e.msg);
                cx.notify();
                return;
            }
        }
        let PendingRemoteAction::Connect {
            host_name,
            cwd,
            password,
        } = prompt.action
        else {
            return;
        };
        let Some(host_cfg) = self.hosts.iter().find(|h| h.name == host_name).cloned() else {
            self.error = Some(tr("sshWorkspace.errSelectHost", cx));
            cx.notify();
            return;
        };
        self.launch_browse(host_cfg, cwd, password, false, cx);
    }

    fn launch_browse(
        &mut self,
        host_cfg: RemoteHost,
        initial_path: String,
        password: Option<String>,
        check_host_key: bool,
        cx: &mut Context<Self>,
    ) {
        ssh_workspace_async::spawn_browse_task(
            self,
            host_cfg,
            initial_path,
            password,
            check_host_key,
            cx,
        );
    }

    fn launch_open_workspace(
        &mut self,
        host_cfg: RemoteHost,
        cwd: String,
        password: Option<String>,
        cx: &mut Context<Self>,
    ) {
        ssh_workspace_async::spawn_open_workspace_task(self, host_cfg, cwd, password, cx);
    }

    pub(super) fn handle_async_outcome(
        &mut self,
        outcome: ConnectOutcome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.connecting = false;
        self.connect_stage = None;
        match outcome {
            ConnectOutcome::NeedsTrust(prompt) => {
                self.kh_prompt = Some(prompt);
                cx.notify();
                cx.refresh_windows();
            }
            ConnectOutcome::Browsed {
                host,
                password,
                listing,
            } => {
                self.step = SshDialogStep::PickDirectory;
                self.active_host = Some(host);
                self.pending_password = password;
                self.selected_dir = listing.current_dir.clone();
                let next_path = listing.current_dir.clone();
                self.browse_listing = Some(listing);
                self.in_browse_path
                    .update(cx, |s, cx| s.set_value(next_path, window, cx));
                cx.notify();
                cx.refresh_windows();
            }
            ConnectOutcome::Err(msg) => {
                self.installed_cli_version = None;
                self.error = Some(msg);
                cx.notify();
                cx.refresh_windows();
            }
            ConnectOutcome::Connected { sid } => {
                if let Some(mut pw) = self.pending_password.take() {
                    pw.clear();
                }
                if let Some(ver) = self.installed_cli_version.take() {
                    let boot_msg =
                        tr_vars("sshWorkspace.autoInstalledToast", &[("version", ver)], cx);
                    ToastDispatch::info(cx, boot_msg);
                }
                window.close_dialog(cx);
                if let Some(handle) = &self.return_focus {
                    handle.focus(window, cx);
                }
                let toast_msg = tr_vars("remote.ssh.connectedSid", &[("sid", sid.clone())], cx);
                NavController::open_session(sid, cx);
                NavController::notify_workspace_changed(cx);
                NavController::refresh_sessions_and_workspaces(cx);
                ToastDispatch::info(cx, toast_msg);
                cx.refresh_windows();
            }
        }
    }
}
