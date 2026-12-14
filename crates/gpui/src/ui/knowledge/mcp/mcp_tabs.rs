//! MCP 服务新增表单与 Servers / Catalog / Resources 标签页渲染（从 `mcp_page.rs` 拆出，守 500 行预算）。

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    AnyElement, App, Entity, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_config::{McpServerEntry, McpTransport};
use zhuye_desktop_host::services::mcp::{
    McpCatalogEntry, McpPromptInfo, McpResourceInfo, McpServerInfo,
};

use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{badge_pill, danger_btn, pill_btn, tr};

/// 渲染「新增 MCP 服务」折叠配置表单。
#[allow(clippy::too_many_arguments)]
pub(in crate::ui::knowledge) fn render_add_mcp_form<FMode, FSave>(
    http_mode: bool,
    in_name: &Entity<InputState>,
    in_cmd_or_url: &Entity<InputState>,
    in_args: &Entity<InputState>,
    t: &ZhuyeTheme,
    cx: &App,
    on_mode: FMode,
    on_save: FSave,
) -> AnyElement
where
    FMode: Fn(bool, &mut Window, &mut App) + Clone + 'static,
    FSave: Fn(&mut Window, &mut App) + 'static,
{
    let mode_stdio = on_mode.clone();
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
                .gap(px(6.0))
                .child(
                    pill_btn("mcp-tr-stdio", "stdio", !http_mode, t)
                        .on_click(move |_, w, cx| mode_stdio(false, w, cx)),
                )
                .child(
                    pill_btn("mcp-tr-http", "http", http_mode, t)
                        .on_click(move |_, w, cx| on_mode(true, w, cx)),
                ),
        )
        .child(Input::new(in_name))
        .child(Input::new(in_cmd_or_url))
        .when(!http_mode, |b| b.child(Input::new(in_args)))
        .child(
            div().flex().justify_end().child(
                pill_btn("mcp-save-srv", tr("common.save", cx), true, t)
                    .on_click(move |_, w, cx| on_save(w, cx)),
            ),
        )
        .into_any_element()
}

/// 渲染已配置 MCP 服务实例列表、OAuth PKCE 操作与删除操作。
pub(in crate::ui::knowledge) fn render_mcp_servers_tab<FDel, FOAuth, FRevoke>(
    servers: &[McpServerInfo],
    t: &ZhuyeTheme,
    cx: &App,
    on_delete: FDel,
    on_oauth_login: FOAuth,
    on_oauth_logout: FRevoke,
) -> AnyElement
where
    FDel: Fn(String, &mut Window, &mut App) + Clone + 'static,
    FOAuth: Fn(String, &mut Window, &mut App) + Clone + 'static,
    FRevoke: Fn(String, &mut Window, &mut App) + Clone + 'static,
{
    let del_label = tr("common.delete", cx);
    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .children(servers.iter().enumerate().map(|(i, s)| {
            let is_plugin = s.name.starts_with("plugin:");
            let is_http = s.transport == "http" || s.transport == "sse";
            let del_name = s.name.clone();
            let oauth_name = s.name.clone();
            let revoke_name = s.name.clone();
            let cb_del = on_delete.clone();
            let cb_oauth = on_oauth_login.clone();
            let cb_revoke = on_oauth_logout.clone();
            let detail = s.url.clone().unwrap_or_else(|| {
                format!(
                    "{} {}",
                    s.command.as_deref().unwrap_or(""),
                    s.args.join(" ")
                )
            });
            div()
                .p(px(12.0))
                .rounded(px(RADIUS_MD))
                .bg(t.surface)
                .border_1()
                .border_color(t.line)
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(t.fs_sm))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(t.fg)
                                        .child(s.name.clone()),
                                )
                                .child(badge_pill(&s.transport, t.surface_2, t.fg_2, t))
                                .child(badge_pill(
                                    if s.running { "running" } else { "stopped" },
                                    if s.running { t.ok_bg } else { t.surface_2 },
                                    if s.running { t.ok } else { t.fg_4 },
                                    t,
                                ))
                                .when(s.has_oauth_token, |row| {
                                    row.child(badge_pill(
                                        tr("mcp.oauthConnected", cx),
                                        t.ok_bg,
                                        t.ok,
                                        t,
                                    ))
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_4)
                                .child(detail),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .when(!is_plugin && is_http, |row| {
                            row.child(
                                pill_btn(
                                    format!("mcp-oauth-btn-{i}"),
                                    tr("mcp.oauthLogin", cx),
                                    false,
                                    t,
                                )
                                .on_click(move |_, w, cx| cb_oauth(oauth_name.clone(), w, cx)),
                            )
                            .when(s.has_oauth_token, |r| {
                                r.child(
                                    pill_btn(
                                        format!("mcp-oauth-logout-{i}"),
                                        tr("mcp.oauthLogout", cx),
                                        false,
                                        t,
                                    )
                                    .on_click(
                                        move |_, w, cx| cb_revoke(revoke_name.clone(), w, cx),
                                    ),
                                )
                            })
                        })
                        .when(!is_plugin, |r| {
                            r.child(
                                danger_btn(format!("mcp-del-{i}"), del_label.clone(), t)
                                    .on_click(move |_, w, cx| cb_del(del_name.clone(), w, cx)),
                            )
                        }),
                )
        }))
        .into_any_element()
}

/// 渲染离线精选 MCP 目录与一键安装按钮。
pub(in crate::ui::knowledge) fn render_mcp_catalog_tab<FInst>(
    catalog: &[McpCatalogEntry],
    t: &ZhuyeTheme,
    cx: &App,
    on_install: FInst,
) -> AnyElement
where
    FInst: Fn(String, McpServerEntry, &mut Window, &mut App) + Clone + 'static,
{
    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .px(px(12.0))
                .py(px(8.0))
                .rounded(px(RADIUS_SM))
                .bg(t.accent_bg)
                .border_1()
                .border_color(t.accent_line)
                .text_size(px(t.fs_xs))
                .text_color(t.fg_2)
                .child(tr("mcp.builtinNote", cx)),
        )
        .children(catalog.iter().enumerate().map(|(i, c)| {
            let (c_id, cmd, args) = (c.id.clone(), c.command.clone(), c.args.clone());
            let cb_inst = on_install.clone();
            div()
                .p(px(12.0))
                .rounded(px(RADIUS_MD))
                .bg(t.surface)
                .border_1()
                .border_color(t.line)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(t.fs_sm))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(t.fg)
                                        .child(c.name.clone()),
                                )
                                .child(badge_pill(&c.category, t.surface_2, t.fg_2, t)),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_3)
                                .child(c.description.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(t.fg_4)
                                .child(c.install_hint.clone()),
                        ),
                )
                .child(
                    pill_btn(
                        format!("mcp-add-cat-{i}"),
                        tr("skills.market.install", cx),
                        true,
                        t,
                    )
                    .on_click(move |_, w, cx| {
                        let e = McpServerEntry {
                            transport: McpTransport::Stdio,
                            command: Some(cmd.clone()),
                            args: Some(args.clone()),
                            ..Default::default()
                        };
                        cb_inst(c_id.clone(), e, w, cx);
                    }),
                )
        }))
        .into_any_element()
}

/// 渲染实时 MCP Resources 与 Prompts 原语清单。
pub(in crate::ui::knowledge) fn render_mcp_primitives_tab(
    resources: &[McpResourceInfo],
    prompts: &[McpPromptInfo],
    t: &ZhuyeTheme,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .children(
            resources
                .iter()
                .map(|r| mcp_primitive_row(&r.server, &r.name, Some(&r.uri), true, t)),
        )
        .children(
            prompts
                .iter()
                .map(|p| mcp_primitive_row(&p.server, &p.name, p.description.as_deref(), false, t)),
        )
        .into_any_element()
}

fn mcp_primitive_row(
    server: &str,
    name: &str,
    sub: Option<&str>,
    is_res: bool,
    t: &ZhuyeTheme,
) -> AnyElement {
    div()
        .p(px(10.0))
        .rounded(px(RADIUS_SM))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(badge_pill(
                    server,
                    t.surface_2,
                    if is_res { t.accent } else { t.ok },
                    t,
                ))
                .child(
                    div()
                        .text_size(px(t.fs_sm))
                        .text_color(t.fg)
                        .child(name.to_string()),
                ),
        )
        .when_some(sub.map(str::to_string), |b, s| {
            b.child(div().text_size(px(t.fs_xs)).text_color(t.fg_4).child(s))
        })
        .into_any_element()
}
