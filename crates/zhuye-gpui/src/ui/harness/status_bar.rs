//! 底部状态条 —— 模型指示、权限模式循环、上下文环形仪表、MCP/LSP 失败数、Token 汇总与主题循环。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;

use crate::app::HostRuntime;
use crate::stores::types::ServerRuntimeStatus;
use crate::stores::{AgentStoreHandle, DockTabKind, InspectorTab, PreferencesStore};
use crate::theme::tokens::RADIUS_XS;
use crate::theme::{ThemePreference, ThemeState};
use crate::ui::nav::ShellActions;
use crate::ui::primitives::{context_ring, format_compact_tokens, theme, tr, tr_vars};

/// 底部 26px 紧致状态条。
pub struct StatusBarView;

impl StatusBarView {
    pub fn new() -> Self {
        Self
    }

    fn permission_label(mode: &str, cx: &App) -> String {
        match mode {
            "auto" => tr("composer.controls.perm.auto", cx),
            "prompt" => tr("composer.controls.perm.ask", cx),
            "plan" => tr("composer.controls.perm.plan", cx),
            other => other.to_string(),
        }
    }
}

impl Default for StatusBarView {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for StatusBarView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let fill_hover = t.fill;

        let (model_label, has_model) = cx
            .try_global::<HostRuntime>()
            .map(|rt| {
                let st = services::config::agent_status(&rt.agent);
                (st.model, st.has_model)
            })
            .unwrap_or_else(|| (String::new(), false));

        let (perm_mode, mcp_servers, lsp_servers, last_error, tokens, ctx_window, turn_count) = cx
            .try_global::<AgentStoreHandle>()
            .map(|h| {
                let st = &h.0.read(cx).state;
                (
                    st.permission_mode.clone(),
                    st.mcp_servers.clone(),
                    st.lsp_servers.clone(),
                    st.last_error.clone(),
                    st.tokens.clone(),
                    st.context_window_size,
                    st.turns.len(),
                )
            })
            .unwrap_or(("auto".to_string(), vec![], vec![], None, None, None, 0));

        let mcp_failed = mcp_servers
            .iter()
            .filter(|s| s.status == ServerRuntimeStatus::Failed)
            .count();
        let lsp_failed = lsp_servers
            .iter()
            .filter(|s| s.status == ServerRuntimeStatus::Failed)
            .count();

        let ctx_pct = tokens.as_ref().zip(ctx_window).and_then(|(tk, win)| {
            (win > 0).then(|| {
                let used = if tk.last_call_input > 0 {
                    tk.last_call_input
                } else {
                    tk.turn.input.saturating_add(tk.turn.output)
                };
                ((used as f64 / win as f64) * 100.0).min(100.0) as f32
            })
        });

        let theme_pref = cx
            .try_global::<ThemeState>()
            .map(|s| s.preference)
            .unwrap_or(ThemePreference::System);
        let theme_icon = match theme_pref {
            ThemePreference::Light => IconName::Sun,
            ThemePreference::Dark => IconName::Moon,
            ThemePreference::System => IconName::Frame,
        };

        div()
            .id("zhuye-statusbar")
            .h(px(26.0))
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .px(px(12.0))
            .bg(t.bg_2)
            .border_t_1()
            .border_color(t.line)
            .text_size(px(t.fs_xs))
            .text_color(t.fg_3)
            // 左半簇：模型点 + 模型名 / 权限模式切换 / 上下文环
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .w(px(6.0))
                                    .h(px(6.0))
                                    .rounded(px(99.0))
                                    .bg(if has_model { t.ok } else { t.warn }),
                            )
                            .child(div().text_color(t.fg_2).child(
                                if has_model && !model_label.is_empty() {
                                    model_label
                                } else {
                                    tr("shell.noModel", cx)
                                },
                            )),
                    )
                    .child(
                        div()
                            .id("statusbar-perm-cycle")
                            .px(px(6.0))
                            .py(px(1.5))
                            .rounded(px(RADIUS_XS))
                            .bg(t.fill)
                            .text_color(t.fg_2)
                            .cursor_pointer()
                            .hover(move |s| s.bg(fill_hover))
                            .on_click(|_, _, cx| {
                                let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
                                    return;
                                };
                                let Some(store_h) = cx.try_global::<AgentStoreHandle>().cloned()
                                else {
                                    return;
                                };
                                let (next_str, next_mode) =
                                    match store_h.0.read(cx).state.permission_mode.as_str() {
                                        "auto" => {
                                            ("prompt", zhuye_protocol::PermissionMode::Prompt)
                                        }
                                        "prompt" => ("plan", zhuye_protocol::PermissionMode::Plan),
                                        _ => ("auto", zhuye_protocol::PermissionMode::Auto),
                                    };
                                store_h.0.update(cx, |store, cx| {
                                    store.state.permission_mode = next_str.to_string();
                                    cx.notify();
                                });
                                cx.spawn(async move |_| {
                                    let _ = host
                                        .tokio
                                        .spawn(async move {
                                            services::agent::set_permission_mode_typed(
                                                &host.agent,
                                                next_mode,
                                            )
                                            .await
                                        })
                                        .await;
                                })
                                .detach();
                            })
                            .child(Self::permission_label(&perm_mode, cx)),
                    )
                    .when_some(ctx_pct, |this, pct| {
                        this.child(
                            div()
                                .id("statusbar-context-gauge")
                                .cursor_pointer()
                                .px(px(4.0))
                                .py(px(1.0))
                                .rounded(px(RADIUS_XS))
                                .hover(move |s| s.bg(fill_hover))
                                .on_click(|_, _, cx| {
                                    ShellActions::open_dock_tab(DockTabKind::Inspector, cx);
                                    ShellActions::set_inspector_tab(InspectorTab::Overview, cx);
                                })
                                .child(context_ring("statusbar-ctx-ring", pct, &t)),
                        )
                    }),
            )
            // 右半簇：最近错误清除 / MCP·LSP 告警 / Token 汇总 / 回合数 / 主题切换
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .when_some(last_error, |this, err| {
                        this.child(
                            div()
                                .id("statusbar-clear-error")
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded(px(RADIUS_XS))
                                .bg(t.danger_bg)
                                .text_color(t.danger)
                                .cursor_pointer()
                                .on_click(|_, _, cx| {
                                    if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                                        h.0.update(cx, |store, cx| {
                                            store.state.last_error = None;
                                            cx.notify();
                                        });
                                    }
                                })
                                .child(
                                    Icon::new(IconName::CircleAlert)
                                        .size(px(11.0))
                                        .text_color(t.danger),
                                )
                                .child(div().max_w(px(180.0)).overflow_hidden().child(err)),
                        )
                    })
                    .when(mcp_failed + lsp_failed > 0, |this| {
                        this.child(div().text_color(t.danger).child(tr_vars(
                            "shell.failedCount",
                            &[("count", &(mcp_failed + lsp_failed).to_string())],
                            cx,
                        )))
                    })
                    .when(!mcp_servers.is_empty(), |this| {
                        this.child(div().child(tr_vars(
                            "shell.mcpCount",
                            &[("count", &mcp_servers.len().to_string())],
                            cx,
                        )))
                    })
                    .when_some(tokens, |this, tk| {
                        this.child(div().child(format!(
                            "↑{} ↓{} ⚡{}",
                            format_compact_tokens(u64::from(tk.turn.input)),
                            format_compact_tokens(u64::from(tk.turn.output)),
                            format_compact_tokens(u64::from(tk.turn.cached)),
                        )))
                    })
                    .when(turn_count > 0, |this| {
                        this.child(div().child(format!("{turn_count}t")))
                    })
                    .child(
                        div()
                            .id("statusbar-theme-cycle")
                            .flex()
                            .items_center()
                            .p(px(2.0))
                            .rounded(px(RADIUS_XS))
                            .cursor_pointer()
                            .hover(move |s| s.bg(fill_hover))
                            .on_click(|_, window, cx| {
                                let cur = cx
                                    .try_global::<ThemeState>()
                                    .map(|s| (s.preference, s.semantic))
                                    .unwrap_or((ThemePreference::System, true));
                                let next = match cur.0 {
                                    ThemePreference::System => ThemePreference::Dark,
                                    ThemePreference::Dark => ThemePreference::Light,
                                    ThemePreference::Light => ThemePreference::System,
                                };
                                ThemeState::set_appearance(next, cur.1, Some(window), cx);
                                if let Some(prefs) = cx.try_global::<PreferencesStore>() {
                                    prefs.update(|d| d.theme = next);
                                }
                            })
                            .child(Icon::new(theme_icon).size(px(12.0)).text_color(t.fg_3)),
                    ),
            )
    }
}
