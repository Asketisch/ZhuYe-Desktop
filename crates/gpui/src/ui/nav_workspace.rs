//! 导航控制器工作区切换与首页新建对话扩展（从 `nav.rs` 拆出，守住 ≤ 500 行预算）。

use gpui_kit::App;
use zhuye_desktop_host::services;

use super::{ChatViewMode, NavController, NavRoute};
use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::stores::types::ToastKind;

impl NavController {
    /// 回到首页英雄态；可选保留前景 SSH 远程工作区目标（用于远程目录内新建会话）。
    pub(crate) fn go_home_with_remote_policy(preserve_remote_ws: bool, cx: &mut App) {
        let mut ws_dirty = preserve_remote_ws;
        if !preserve_remote_ws
            && let Some(rt) = cx.try_global::<HostRuntime>()
            && rt.agent.is_foreground_remote()
        {
            services::connect::clear_foreground_remote(&rt.agent);
            ws_dirty = true;
        }
        let entity = Self::entity(cx);
        entity.update(cx, |s, cx| {
            s.route = NavRoute::Home;
            s.active_session_id = None;
            s.active_sub_session = None;
            s.view_mode = ChatViewMode::Chat;
            if ws_dirty {
                s.workspace_rev = s.workspace_rev.wrapping_add(1);
            }
            cx.notify();
        });
    }

    /// 回到首页英雄态（同步清除远程前台绑定并刷新工作区状态，使文件树与 Git 面板安全回到本机）。
    pub fn go_home(cx: &mut App) {
        Self::go_home_with_remote_policy(false, cx);
    }

    /// 新建空白会话并回到首页：若当前处于 SSH 远程工作区则沿用同一远端目录，否则回本机占位态。
    pub fn start_new_chat(cx: &mut App) {
        let remote_ws = cx
            .try_global::<HostRuntime>()
            .and_then(|rt| rt.agent.foreground_remote_workspace());
        if let Some((host, cwd)) = remote_ws {
            Self::open_remote_workspace_new_chat(host, cwd, Some(true), cx);
            return;
        }
        if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
            h.0.update(cx, |s, cx| s.clear_to_home(cx));
        }
        Self::go_home(cx);
        if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
            let agent = host.agent.clone();
            drop(host.spawn_transition(async move {
                let _ = services::sessions::unbind_foreground(&agent).await;
            }));
        }
    }

    /// 切换或打开本地工作区目录并开启干净的新会话：立即清窗隔离旧会话并预占目标工作区，再串行在后端切目录与降级原会话。
    pub fn open_workspace_new_chat(ws_path: String, unhide: Option<bool>, cx: &mut App) {
        let switch_gen = cx.try_global::<AgentStoreHandle>().cloned().map(|h| {
            let p_clone = ws_path.clone();
            h.0.update(cx, |s, cx| {
                s.clear_to_home_with_workspace(None, Some(p_clone), cx)
            })
        });
        Self::go_home(cx);
        Self::notify_workspace_changed(cx);
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            Self::refresh_sessions_and_workspaces(cx);
            return;
        };
        let agent = host.agent.clone();
        cx.spawn(async move |cx| {
            let res = host
                .spawn_transition(async move {
                    services::workspaces::set_workspace(&agent, ws_path, unhide).await
                })
                .await;
            cx.update(|cx| Self::finish_workspace_switch_result(switch_gen, res, cx));
        })
        .detach();
    }

    /// 打开同账户 Tailscale P2P 设备上的远程工作区并新建空闲会话视图。
    pub fn open_tailscale_workspace_new_chat(
        endpoint: zhuye_desktop_host::TailscalePeerEndpoint,
        ws_path: String,
        unhide: Option<bool>,
        cx: &mut App,
    ) {
        let peer_key = zhuye_desktop_host::tailscale_peer_key(&endpoint.node_id);
        let switch_gen = cx.try_global::<AgentStoreHandle>().cloned().map(|h| {
            let h_clone = peer_key.clone();
            let p_clone = ws_path.clone();
            h.0.update(cx, |s, cx| {
                s.clear_to_home_with_workspace(Some(h_clone), Some(p_clone), cx)
            })
        });
        Self::go_home_with_remote_policy(true, cx);
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            Self::refresh_sessions_and_workspaces(cx);
            return;
        };
        let agent = host.agent.clone();
        cx.spawn(async move |cx| {
            let res = host
                .spawn_transition(async move {
                    services::workspaces::set_tailscale_workspace(&agent, endpoint, ws_path, unhide)
                        .await
                })
                .await;
            cx.update(|cx| Self::finish_workspace_switch_result(switch_gen, res, cx));
        })
        .detach();
    }

    /// 切换或打开 SSH 远程工作区并开启新会话（不校验本机路径，保留 `foreground_remote_ws` 等待首轮懒建连）。
    pub fn open_remote_workspace_new_chat(
        remote_host: String,
        ws_path: String,
        unhide: Option<bool>,
        cx: &mut App,
    ) {
        let switch_gen = cx.try_global::<AgentStoreHandle>().cloned().map(|h| {
            let h_clone = remote_host.clone();
            let p_clone = ws_path.clone();
            h.0.update(cx, |s, cx| {
                s.clear_to_home_with_workspace(Some(h_clone), Some(p_clone), cx)
            })
        });
        Self::go_home_with_remote_policy(true, cx);
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            Self::refresh_sessions_and_workspaces(cx);
            return;
        };
        let agent = host.agent.clone();
        cx.spawn(async move |cx| {
            let res = host
                .spawn_transition(async move {
                    services::workspaces::set_remote_workspace(&agent, remote_host, ws_path, unhide)
                        .await
                })
                .await;
            cx.update(|cx| Self::finish_workspace_switch_result(switch_gen, res, cx));
        })
        .detach();
    }

    pub(crate) fn finish_workspace_switch_result(
        switch_gen: Option<u64>,
        res: Result<zhuye_desktop_host::error::HostResult<()>, tokio::task::JoinError>,
        cx: &mut App,
    ) {
        if let Some(expected_gen) = switch_gen
            && let Some(h) = cx.try_global::<AgentStoreHandle>().cloned()
        {
            h.0.update(cx, |s, cx| {
                s.clear_pending_workspace_target(expected_gen, cx)
            });
        }
        match res {
            Ok(Ok(())) => {
                Self::refresh_sessions_and_workspaces(cx);
            }
            Ok(Err(err)) => {
                if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                    h.0.update(cx, |s, cx| s.push_toast(ToastKind::Error, err.msg, cx));
                }
                Self::refresh_sessions_and_workspaces(cx);
            }
            Err(err) => {
                if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                    h.0.update(cx, |s, cx| {
                        s.push_toast(ToastKind::Error, err.to_string(), cx);
                    });
                }
                Self::refresh_sessions_and_workspaces(cx);
            }
        }
    }

    /// 清除工作区绑定并进入无归属新会话：同步清窗隔离，再串行在后端切无归属态与降级原会话。
    pub fn clear_workspace_new_chat(cx: &mut App) {
        if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
            h.0.update(cx, |s, cx| s.clear_to_home(cx));
        }
        Self::go_home(cx);
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            Self::notify_workspace_changed(cx);
            return;
        };
        let agent = host.agent.clone();
        cx.spawn(async move |cx| {
            let _ = host
                .spawn_transition(
                    async move { services::workspaces::clear_workspace(&agent).await },
                )
                .await;
            cx.update(|cx| {
                Self::refresh_sessions_and_workspaces(cx);
            });
        })
        .detach();
    }
}
