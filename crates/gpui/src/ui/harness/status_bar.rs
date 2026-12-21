//! 底部状态条 —— 上下文环形仪表、MCP/LSP 失败数、Token 汇总与主题循环。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use crate::stores::types::ServerRuntimeStatus;
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::theme::tokens::RADIUS_XS;
use crate::theme::{ThemePreference, ThemeState};
use crate::ui::primitives::{format_compact_tokens, theme, tr_vars};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct StatusBarKey {
    has_error: bool,
    error_len: usize,
    mcp_len: usize,
    mcp_failed: usize,
    lsp_failed: usize,
    turn_count: usize,
    token_sig: Option<(u32, u32, u32)>,
}

fn read_status_bar_key(store: &crate::stores::AgentStore) -> StatusBarKey {
    let st = store.state();
    let mcp_failed = st
        .mcp_servers()
        .iter()
        .filter(|s| s.status == ServerRuntimeStatus::Failed)
        .count();
    let lsp_failed = st
        .lsp_servers()
        .iter()
        .filter(|s| s.status == ServerRuntimeStatus::Failed)
        .count();
    StatusBarKey {
        has_error: st.last_error().is_some(),
        error_len: st.last_error().map_or(0, str::len),
        mcp_len: st.mcp_servers().len(),
        mcp_failed,
        lsp_failed,
        turn_count: st.turns().len(),
        token_sig: st
            .tokens()
            .map(|tk| (tk.turn.input, tk.turn.output, tk.turn.cached)),
    }
}

/// 底部 26px 紧致状态条。
pub struct StatusBarView {
    last_key: StatusBarKey,
}

impl StatusBarView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        cx.observe_global::<ThemeState>(|_, cx| cx.notify())
            .detach();
        cx.observe_global::<crate::i18n::I18nState>(|_, cx| cx.notify())
            .detach();
        if let Some(pu) = crate::stores::PluginUiStore::handle(cx) {
            cx.observe(&pu, |_, _, cx| cx.notify()).detach();
        }
        let initial_key =
            if let Some(agent_store) = cx.try_global::<AgentStoreHandle>().map(|h| h.0.clone()) {
                let init = read_status_bar_key(agent_store.read(cx));
                cx.observe(&agent_store, |this, store, cx| {
                    let next = read_status_bar_key(store.read(cx));
                    if next != this.last_key {
                        this.last_key = next;
                        cx.notify();
                    }
                })
                .detach();
                init
            } else {
                StatusBarKey::default()
            };
        Self {
            last_key: initial_key,
        }
    }
}

impl Render for StatusBarView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let fill_hover = t.fill;

        let (mcp_servers, lsp_servers, last_error, tokens, turn_count) = cx
            .try_global::<AgentStoreHandle>()
            .map(|h| {
                let st = h.0.read(cx).state();
                (
                    st.mcp_servers().to_vec(),
                    st.lsp_servers().to_vec(),
                    st.last_error().map(str::to_owned),
                    st.tokens().cloned(),
                    st.turns().len(),
                )
            })
            .unwrap_or((vec![], vec![], None, None, 0));

        let mcp_failed = mcp_servers
            .iter()
            .filter(|s| s.status == ServerRuntimeStatus::Failed)
            .count();
        let lsp_failed = lsp_servers
            .iter()
            .filter(|s| s.status == ServerRuntimeStatus::Failed)
            .count();

        let theme_pref = cx
            .try_global::<ThemeState>()
            .map(|s| s.preference)
            .unwrap_or(ThemePreference::System);
        let theme_icon = match theme_pref {
            ThemePreference::Light => IconName::Sun,
            ThemePreference::Dark => IconName::Moon,
            ThemePreference::System => IconName::Frame,
        };
        let plugin_status_items: Vec<(String, String, zhuye_plugin_api::StatusItemState)> =
            crate::stores::PluginUiStore::handle(cx)
                .map(|h| {
                    h.read(cx)
                        .status_items
                        .iter()
                        .take(4)
                        .map(|((p, i), s)| (p.clone(), i.clone(), s.clone()))
                        .collect()
                })
                .unwrap_or_default();
        let mut left_cluster = div().flex().items_center().gap(px(8.0));
        for (pid, item_id, st) in plugin_status_items {
            let pid_click = pid.clone();
            let cmd_opt = st.command.clone();
            let text_col = match st.tone {
                zhuye_plugin_api::UiTone::Accent => t.accent,
                zhuye_plugin_api::UiTone::Success => t.ok,
                zhuye_plugin_api::UiTone::Warning => t.warn,
                zhuye_plugin_api::UiTone::Danger => t.danger,
                _ => t.fg_3,
            };
            let hover_bg = t.fill;
            left_cluster = left_cluster.child(
                div()
                    .id(gpui_kit::ElementId::Name(
                        format!("sb-ext:{pid}:{item_id}").into(),
                    ))
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .px(px(5.0))
                    .py(px(1.0))
                    .rounded(px(RADIUS_XS))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .text_color(text_col)
                    .on_click(move |_, _, cx| {
                        if let Some(ref cmd) = cmd_opt
                            && let Some(host) = cx.try_global::<crate::app::HostRuntime>().cloned()
                        {
                            let p = pid_click.clone();
                            let c = cmd.clone();
                            cx.spawn(async move |_| {
                                let _ = host
                                    .spawn_agent(|agent| async move {
                                        zhuye_desktop_host::services::desktop_plugins::invoke_desktop_command(
                                            &agent,
                                            &p,
                                            &c,
                                            serde_json::json!({}),
                                        )
                                        .await
                                    })
                                    .await;
                            })
                            .detach();
                        }
                    })
                    .child(Icon::new(crate::ui::plugins::icon_from_name(st.icon.as_deref())).size(px(11.0)).text_color(text_col))
                    .child(st.text),
            );
        }

        let plugin_hint_items: Vec<zhuye_desktop_host::services::plugins::PluginUiHintInfo> =
            crate::stores::PluginUiStore::handle(cx)
                .map(|h| h.read(cx).ui_hints_for_slot("status_bar"))
                .unwrap_or_default();
        for h in plugin_hint_items.into_iter().take(3) {
            let hover_bg = t.fill;
            let cmd_opt = h.command.clone();
            left_cluster = left_cluster.child(
                div()
                    .id(gpui_kit::ElementId::Name(
                        format!("sb-uh:{}:{}", h.plugin, h.id).into(),
                    ))
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .px(px(5.0))
                    .py(px(1.0))
                    .rounded(px(RADIUS_XS))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .text_color(t.fg_3)
                    .on_click(move |_, _, cx| {
                        if let Some(ref cmd) = cmd_opt {
                            crate::ui::nav::NavController::open_chat_with_prefill(
                                format!("{cmd} "),
                                cx,
                            );
                        } else {
                            crate::ui::nav::NavController::navigate(
                                crate::ui::nav::NavRoute::Marketplace,
                                cx,
                            );
                        }
                    })
                    .child(
                        Icon::new(IconName::Star)
                            .size(px(10.0))
                            .text_color(t.accent),
                    )
                    .child(h.label),
            );
        }

        div()
            .id("zhuye-statusbar")
            .debug_selector(|| "zhuye-statusbar".into())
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
            // 左半簇：桌面插件动态状态条芯片
            .child(left_cluster)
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
                                            store.clear_last_error(cx);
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
