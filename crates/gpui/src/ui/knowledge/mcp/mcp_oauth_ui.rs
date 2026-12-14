//! HTTP MCP Server PKCE OAuth 登录面板状态与操作辅助。

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::mcp::McpOAuthStartParams;

use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::stores::types::ToastKind;
use crate::theme::tokens::{RADIUS_MD, ZhuyeTheme};
use crate::ui::knowledge::mcp_page::McpPageView;
use crate::ui::primitives::{pill_btn, tr};

/// HTTP MCP Server 的内联 PKCE OAuth 参数与交互状态。
pub(in crate::ui::knowledge) struct McpOAuthUiState {
    pub active_server: Option<String>,
    pub auth_url: Entity<InputState>,
    pub token_url: Entity<InputState>,
    pub client_id: Entity<InputState>,
    pub scope: Entity<InputState>,
    pub pending_open_url: Option<String>,
}

impl McpOAuthUiState {
    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        let p_auth = tr("mcp.oauthAuthUrlPh", cx);
        let p_tok = tr("mcp.oauthTokenUrlPh", cx);
        let p_cid = tr("mcp.oauthClientIdPh", cx);
        let p_sc = tr("mcp.oauthScopePh", cx);
        Self {
            active_server: None,
            auth_url: cx.new(|cx| InputState::new(window, cx).placeholder(p_auth)),
            token_url: cx.new(|cx| InputState::new(window, cx).placeholder(p_tok)),
            client_id: cx.new(|cx| InputState::new(window, cx).placeholder(p_cid)),
            scope: cx.new(|cx| InputState::new(window, cx).placeholder(p_sc)),
            pending_open_url: None,
        }
    }
}

impl McpPageView {
    /// 打开指定 HTTP MCP server 的 PKCE OAuth 登录配置折叠框。
    pub(in crate::ui::knowledge) fn open_oauth_panel(
        &mut self,
        server_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.oauth.active_server = Some(server_name);
        self.oauth.pending_open_url = None;
        self.oauth
            .auth_url
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.oauth
            .token_url
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.oauth
            .client_id
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.oauth
            .scope
            .update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    /// 绑定本地回环端口，调用系统浏览器打开 OAuth PKCE 授权 URL 并完成换取与加密持久化。
    pub(in crate::ui::knowledge) fn start_oauth_login(&mut self, cx: &mut Context<Self>) {
        let Some(server_name) = self.oauth.active_server.clone() else {
            return;
        };
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let opt = |ent: &Entity<InputState>| -> Option<String> {
            let v = ent.read(cx).value().trim().to_string();
            (!v.is_empty()).then_some(v)
        };
        let params = McpOAuthStartParams {
            server_name,
            authorization_url: opt(&self.oauth.auth_url),
            token_url: opt(&self.oauth.token_url),
            client_id: opt(&self.oauth.client_id),
            client_secret: None,
            scope: opt(&self.oauth.scope),
        };
        self.busy = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let start_res = host
                .spawn_agent(|agent| async move {
                    services::mcp::start_mcp_oauth_login(&agent, params).await
                })
                .await;
            let pending = match start_res {
                Ok(Ok(p)) => p,
                Ok(Err(e)) => {
                    let _ = weak.update(cx, |this, cx| {
                        this.busy = false;
                        this.error = Some(e.msg);
                        cx.notify();
                    });
                    return;
                }
                Err(e) => {
                    let _ = weak.update(cx, |this, cx| {
                        this.busy = false;
                        this.error = Some(e.to_string());
                        cx.notify();
                    });
                    return;
                }
            };
            let auth_url = pending.authorize_url.clone();
            let _ = weak.update(cx, |this, cx| {
                this.oauth.pending_open_url = Some(auth_url.clone());
                crate::os::open_safe_external_url(&auth_url, cx);
                if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                    let msg = tr("mcp.oauthOpening", cx);
                    h.0.update(cx, |s, cx| s.push_toast(ToastKind::Info, msg, cx));
                }
                cx.notify();
            });
            let finish_res = host
                .spawn_agent(|agent| async move {
                    services::mcp::finish_mcp_oauth_login(&agent, pending).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                this.oauth.pending_open_url = None;
                match finish_res {
                    Ok(Ok(())) => {
                        this.oauth.active_server = None;
                        if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                            let msg = tr("mcp.oauthConnected", cx);
                            h.0.update(cx, |s, cx| s.push_toast(ToastKind::Success, msg, cx));
                        }
                        this.refresh(cx);
                    }
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 清除指定 MCP 服务已存储的 OAuth 令牌。
    pub(in crate::ui::knowledge) fn revoke_oauth_token(
        &mut self,
        server_name: String,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.busy = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::mcp::logout_mcp_oauth(&agent, &server_name).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                if let Ok(Err(e)) = res {
                    this.error = Some(e.msg);
                } else {
                    this.refresh(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

pub(in crate::ui::knowledge) fn render_oauth_login_card(
    server: &str,
    oauth: &McpOAuthUiState,
    t: &ZhuyeTheme,
    cx: &mut Context<McpPageView>,
) -> impl IntoElement {
    div()
        .p(px(12.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.accent_line)
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(t.fs_sm))
                        .text_color(t.fg)
                        .child(format!("{server} · PKCE OAuth")),
                )
                .child(
                    pill_btn("mcp-oauth-close", tr("common.cancel", cx), false, t).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.oauth.active_server = None;
                            this.oauth.pending_open_url = None;
                            cx.notify();
                        }),
                    ),
                ),
        )
        .child(Input::new(&oauth.auth_url))
        .child(Input::new(&oauth.token_url))
        .child(
            div()
                .flex()
                .gap(px(8.0))
                .child(div().flex_1().child(Input::new(&oauth.client_id)))
                .child(div().flex_1().child(Input::new(&oauth.scope))),
        )
        .when_some(oauth.pending_open_url.clone(), |el, url| {
            el.child(div().text_size(px(t.fs_xs)).text_color(t.accent).child(url))
        })
        .child(
            div().flex().justify_end().child(
                pill_btn("mcp-oauth-go", tr("mcp.oauthLogin", cx), true, t)
                    .on_click(cx.listener(|this, _, _, cx| this.start_oauth_login(cx))),
            ),
        )
}
