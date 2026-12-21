//! 插件动态视图宿主（用于 `NavRoute::Plugin` / `DockTabKind::Plugin` / `InspectorTab::Plugin` / 设置分区）。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, div, px,
};
use zhuye_desktop_host::services;
use zhuye_plugin_api::PluginHealthState;

use super::sdui_renderer::render_ui_node;
use crate::app::HostRuntime;
use crate::stores::PluginUiStore;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};

/// 渲染指定 `(plugin_id, view_id)` 对应的原生插件视图卡片/页面。
pub fn render_plugin_view_host(
    plugin_id: &str,
    view_id: &str,
    t: &ZhuyeTheme,
    cx: &mut App,
) -> AnyElement {
    let store_opt = PluginUiStore::handle(cx);
    let (view_state, snap_opt) = if let Some(ref handle) = store_opt {
        let store = handle.read(cx);
        let vs = store
            .views
            .get(&(plugin_id.to_string(), view_id.to_string()))
            .cloned();
        let snap = store
            .plugins
            .iter()
            .find(|p| p.plugin_id == plugin_id)
            .cloned();
        (vs, snap)
    } else {
        (None, None)
    };

    let Some(snap) = snap_opt else {
        return div()
            .size_full()
            .p(px(20.0))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.0))
            .bg(t.bg)
            .child(
                div()
                    .text_size(px(t.fs_sm))
                    .text_color(t.fg_3)
                    .child(format!("插件视图不可用：{plugin_id}:{view_id}")),
            )
            .into_any_element();
    };

    let title = snap
        .contributes
        .views
        .iter()
        .find(|v| v.id == view_id)
        .map(|v| v.title.clone())
        .unwrap_or_else(|| view_id.to_string());

    let pid_reload = plugin_id.to_string();
    let vid_reload = view_id.to_string();
    let header = div()
        .w_full()
        .px(px(14.0))
        .py(px(10.0))
        .border_b_1()
        .border_color(t.line)
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(Icon::new(IconName::Cpu).size(px(14.0)).text_color(t.accent))
                .child(
                    div()
                        .text_size(px(t.fs_sm))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(t.fg)
                        .child(title),
                )
                .child(
                    div()
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded(px(RADIUS_SM))
                        .bg(t.fill)
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_4)
                        .child(format!("{plugin_id} v{}", snap.version)),
                ),
        )
        .child(
            div()
                .id(ElementId::Name(
                    format!("ext-reload:{plugin_id}:{view_id}").into(),
                ))
                .px(px(8.0))
                .py(px(4.0))
                .rounded(px(RADIUS_SM))
                .bg(t.fill)
                .cursor_pointer()
                .text_size(px(t.fs_xs))
                .text_color(t.fg_2)
                .on_click(move |_, _, cx| {
                    trigger_view_render(&pid_reload, &vid_reload, cx);
                })
                .child("刷新"),
        );

    let body: AnyElement = match &snap.health {
        PluginHealthState::NeedsConsent => div()
            .p(px(16.0))
            .rounded(px(RADIUS_MD))
            .bg(t.warn_bg)
            .border_1()
            .border_color(t.line)
            .text_size(px(t.fs_xs))
            .text_color(t.warn)
            .child("该插件尚未完成权限确认，请先在弹窗中批准所需权限。")
            .into_any_element(),
        PluginHealthState::Degraded { reason, failures } => {
            let pid_reset = plugin_id.to_string();
            div()
                .p(px(16.0))
                .rounded(px(RADIUS_MD))
                .bg(t.danger_bg)
                .border_1()
                .border_color(t.line)
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.danger)
                        .child(format!("插件已熔断（失败 {failures} 次）：{reason}")),
                )
                .child(
                    div()
                        .id(ElementId::Name(format!("ext-reset:{plugin_id}").into()))
                        .px(px(10.0))
                        .py(px(5.0))
                        .rounded(px(RADIUS_SM))
                        .bg(t.fill)
                        .cursor_pointer()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg)
                        .on_click(move |_, _, cx| {
                            if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
                                services::desktop_plugins::reset_desktop_plugin_health(
                                    &host.agent,
                                    &pid_reset,
                                );
                            }
                        })
                        .child("重置并重试"),
                )
                .into_any_element()
        }
        _ => {
            if let Some(vs) = view_state {
                if let Some(ref root) = vs.root {
                    render_ui_node(plugin_id, view_id, root, t)
                } else if let Some(ref err) = vs.error {
                    div()
                        .p(px(12.0))
                        .rounded(px(RADIUS_MD))
                        .bg(t.danger_bg)
                        .text_size(px(t.fs_xs))
                        .text_color(t.danger)
                        .child(format!("视图渲染失败：{err}"))
                        .into_any_element()
                } else {
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_4)
                        .child("正在加载插件视图…")
                        .into_any_element()
                }
            } else if snap.has_wasm {
                let pid = plugin_id.to_string();
                let vid = view_id.to_string();
                div()
                    .p(px(16.0))
                    .rounded(px(RADIUS_MD))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.line)
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_3)
                            .child("点击加载该 WASM 插件视图（惰性激活以保持冷启动开销为零）。"),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(
                                format!("ext-load:{plugin_id}:{view_id}").into(),
                            ))
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded(px(RADIUS_SM))
                            .bg(t.accent)
                            .text_size(px(t.fs_xs))
                            .text_color(t.on_white)
                            .cursor_pointer()
                            .on_click(move |_, _, cx| {
                                trigger_view_render(&pid, &vid, cx);
                            })
                            .child("激活视图"),
                    )
                    .into_any_element()
            } else {
                div()
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_3)
                    .child("此插件为纯声明包（Tier 0），无 WASM 交互视图。")
                    .into_any_element()
            }
        }
    };

    div()
        .id(ElementId::Name(
            format!("ext-host:{plugin_id}:{view_id}").into(),
        ))
        .size_full()
        .flex()
        .flex_col()
        .bg(t.bg)
        .child(header)
        .child(
            div()
                .flex_1()
                .w_full()
                .p(px(14.0))
                .overflow_hidden()
                .child(body),
        )
        .into_any_element()
}

/// 异步触发宿主执行插件 `views.render-view`。
pub fn trigger_view_render(plugin_id: &str, view_id: &str, cx: &mut App) {
    if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
        let pid = plugin_id.to_string();
        let vid = view_id.to_string();
        cx.spawn(async move |_| {
            let _ = host
                .spawn_agent(|agent| async move {
                    services::desktop_plugins::render_desktop_view(
                        &agent,
                        &pid,
                        &vid,
                        serde_json::json!({}),
                    )
                    .await
                })
                .await;
        })
        .detach();
    }
}
