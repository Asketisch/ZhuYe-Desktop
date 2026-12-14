//! MCP 服务配置管理、离线精选目录一键添加与 Live Resources/Prompts 浏览器。

use gpui_kit::component::input::InputState;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_config::{McpServerEntry, McpTransport};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::mcp::{
    McpCatalogEntry, McpPromptInfo, McpResourceInfo, McpServerInfo,
};

use crate::app::HostRuntime;
use crate::i18n::I18nState;
use crate::stores::AgentStoreHandle;
use crate::stores::types::ToastKind;
use crate::ui::knowledge::mcp_oauth_ui::{McpOAuthUiState, render_oauth_login_card};
use crate::ui::knowledge::mcp_tabs::{
    render_add_mcp_form, render_mcp_catalog_tab, render_mcp_primitives_tab, render_mcp_servers_tab,
};
use crate::ui::nav::NavController;
use crate::ui::primitives::{pill_btn, theme, tr, tr_vars};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum McpTab {
    Servers,
    Catalog,
    Primitives,
}

/// MCP 管理页面视图实体（支持独立路由与内嵌设置视图复用）。
pub struct McpPageView {
    embedded: bool,
    tab: McpTab,
    servers: Vec<McpServerInfo>,
    catalog: Vec<McpCatalogEntry>,
    resources: Vec<McpResourceInfo>,
    prompts: Vec<McpPromptInfo>,
    show_add: bool,
    http_mode: bool,
    in_name: Entity<InputState>,
    in_cmd_or_url: Entity<InputState>,
    in_args: Entity<InputState>,
    pub(in crate::ui::knowledge) oauth: McpOAuthUiState,
    pub(in crate::ui::knowledge) busy: bool,
    pub(in crate::ui::knowledge) loaded: bool,
    pub(in crate::ui::knowledge) error: Option<String>,
}

impl McpPageView {
    pub fn new(embedded: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ph_name = tr("mcp.phName", cx);
        let ph_target = tr("mcp.phTarget", cx);
        let ph_args = tr("mcp.phArgs", cx);
        let in_name = cx.new(|cx| InputState::new(window, cx).placeholder(ph_name));
        let in_cmd_or_url = cx.new(|cx| InputState::new(window, cx).placeholder(ph_target));
        let in_args = cx.new(|cx| InputState::new(window, cx).placeholder(ph_args));
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let ph_name = tr("mcp.phName", cx);
            let ph_target = tr("mcp.phTarget", cx);
            let ph_args = tr("mcp.phArgs", cx);
            this.in_name
                .update(cx, |st, cx| st.set_placeholder(ph_name, window, cx));
            this.in_cmd_or_url
                .update(cx, |st, cx| st.set_placeholder(ph_target, window, cx));
            this.in_args
                .update(cx, |st, cx| st.set_placeholder(ph_args, window, cx));
            cx.notify();
        })
        .detach();
        Self {
            embedded,
            tab: McpTab::Servers,
            servers: Vec::new(),
            catalog: Vec::new(),
            resources: Vec::new(),
            prompts: Vec::new(),
            show_add: false,
            http_mode: false,
            in_name,
            in_cmd_or_url,
            in_args,
            oauth: McpOAuthUiState::new(window, cx),
            busy: false,
            loaded: false,
            error: None,
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.busy = true;
        self.catalog = services::mcp::mcp_catalog();
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    let s = services::mcp::list_mcp_servers(&agent).await;
                    let r = services::mcp::list_mcp_resources(&agent).await;
                    let p = services::mcp::list_mcp_prompts(&agent).await;
                    (s, r, p)
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                this.loaded = true;
                if let Ok((s_res, r, p)) = res {
                    match s_res {
                        Ok(list) => {
                            this.servers = list;
                            this.error = None;
                        }
                        Err(e) => this.error = Some(e.msg),
                    }
                    this.resources = r;
                    this.prompts = p;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_new_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.in_name.read(cx).value().trim().to_string();
        let target = self.in_cmd_or_url.read(cx).value().trim().to_string();
        let args_raw = self.in_args.read(cx).value().to_string();
        if name.is_empty() || target.is_empty() || self.busy {
            return;
        }
        let entry = if self.http_mode {
            McpServerEntry {
                transport: McpTransport::Http,
                url: Some(target),
                ..Default::default()
            }
        } else {
            let args: Vec<String> = args_raw.split_whitespace().map(str::to_string).collect();
            McpServerEntry {
                transport: McpTransport::Stdio,
                command: Some(target),
                args: (!args.is_empty()).then_some(args),
                ..Default::default()
            }
        };
        self.in_name.update(cx, |i, cx| i.set_value("", window, cx));
        self.in_cmd_or_url
            .update(cx, |i, cx| i.set_value("", window, cx));
        self.in_args.update(cx, |i, cx| i.set_value("", window, cx));
        self.upsert(name, entry, cx);
    }

    fn upsert(&mut self, name: String, entry: McpServerEntry, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.busy = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::mcp::upsert_mcp_server(&agent, name, entry).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                this.show_add = false;
                if let Ok(Err(e)) = res {
                    this.error = Some(e.msg);
                } else {
                    if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                        h.0.update(cx, |s, cx| {
                            let msg = tr("common.saved", cx);
                            s.push_toast(ToastKind::Success, msg, cx);
                        });
                    }
                    this.refresh(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn delete_server(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.busy = true;
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::mcp::delete_mcp_server(&agent, &name).await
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

impl Render for McpPageView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.loaded {
            self.loaded = true;
            self.refresh(cx);
        }
        let t = theme(cx);
        let (w_mode, w_save, w_del, w_inst, w_oauth, w_revoke) = (
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
        );

        div()
            .id("zhuye-mcp-page")
            .size_full()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .bg(if self.embedded { t.bg_2 } else { t.bg })
            .child(
                div()
                    .px(px(20.0))
                    .py(px(12.0))
                    .border_b_1()
                    .border_color(t.line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .when(!self.embedded, |el| {
                                el.child(
                                    pill_btn("mcp-back", tr("settingsPage.back", cx), false, &t)
                                        .on_click(|_, _, cx| NavController::go_chat(cx)),
                                )
                            })
                            .child(
                                pill_btn(
                                    "mcp-tab-srv",
                                    tr_vars(
                                        "mcp.serversTab",
                                        &[("count", self.servers.len().to_string())],
                                        cx,
                                    ),
                                    self.tab == McpTab::Servers,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.tab = McpTab::Servers;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                pill_btn(
                                    "mcp-tab-cat",
                                    tr_vars(
                                        "mcp.catalogTab",
                                        &[("count", self.catalog.len().to_string())],
                                        cx,
                                    ),
                                    self.tab == McpTab::Catalog,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.tab = McpTab::Catalog;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                pill_btn(
                                    "mcp-tab-res",
                                    tr_vars(
                                        "mcp.resourcesTab",
                                        &[(
                                            "count",
                                            (self.resources.len() + self.prompts.len()).to_string(),
                                        )],
                                        cx,
                                    ),
                                    self.tab == McpTab::Primitives,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.tab = McpTab::Primitives;
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                pill_btn("mcp-add-btn", tr("mcp.addServer", cx), self.show_add, &t)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_add = !this.show_add;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                pill_btn("mcp-ref", tr("common.refresh", cx), false, &t)
                                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                            ),
                    ),
            )
            .when_some(self.error.clone(), |el, e| {
                el.child(
                    div()
                        .px(px(14.0))
                        .py(px(6.0))
                        .bg(t.danger_bg)
                        .text_size(px(t.fs_xs))
                        .text_color(t.danger)
                        .child(e),
                )
            })
            .child(
                div()
                    .id("mcp-scroll")
                    .debug_selector(|| "mcp-scroll".into())
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_y_scrollbar()
                    .p(px(20.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .when(self.show_add, |el| {
                        el.child(render_add_mcp_form(
                            self.http_mode,
                            &self.in_name,
                            &self.in_cmd_or_url,
                            &self.in_args,
                            &t,
                            cx,
                            move |http, _, cx| {
                                let _ = w_mode.update(cx, |this, cx| {
                                    this.http_mode = http;
                                    cx.notify();
                                });
                            },
                            move |w, cx| {
                                let _ = w_save.update(cx, |this, cx| this.save_new_server(w, cx));
                            },
                        ))
                    })
                    .when_some(self.oauth.active_server.clone(), |el, srv| {
                        el.child(render_oauth_login_card(&srv, &self.oauth, &t, cx))
                    })
                    .when(self.tab == McpTab::Servers, |el| {
                        el.child(render_mcp_servers_tab(
                            &self.servers,
                            &t,
                            cx,
                            move |name, _, cx| {
                                let _ = w_del.update(cx, |this, cx| this.delete_server(name, cx));
                            },
                            move |name, w, cx| {
                                let _ = w_oauth
                                    .update(cx, |this, cx| this.open_oauth_panel(name, w, cx));
                            },
                            move |name, _, cx| {
                                let _ = w_revoke
                                    .update(cx, |this, cx| this.revoke_oauth_token(name, cx));
                            },
                        ))
                    })
                    .when(self.tab == McpTab::Catalog, |el| {
                        el.child(render_mcp_catalog_tab(
                            &self.catalog,
                            &t,
                            cx,
                            move |id, entry, _, cx| {
                                let _ = w_inst.update(cx, |this, cx| this.upsert(id, entry, cx));
                            },
                        ))
                    })
                    .when(self.tab == McpTab::Primitives, |el| {
                        el.child(render_mcp_primitives_tab(
                            &self.resources,
                            &self.prompts,
                            &t,
                        ))
                    }),
            )
    }
}
