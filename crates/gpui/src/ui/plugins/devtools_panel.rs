//! 桌面端 WASM 插件 DevTools 检查器面板（嵌入 `TraceTab::Plugins`）。

use gpui_kit::{
    App, ElementId, InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _,
    Styled, div, px,
};
use zhuye_desktop_host::services;
use zhuye_plugin_api::{PluginHealthState, PluginLogLevel};

use crate::app::HostRuntime;
use crate::stores::PluginUiStore;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};

/// 渲染 WASM 编译缓存指标、已加载桌面插件详情及日志环形缓冲尾部。
pub fn render_desktop_plugin_devtools(t: &ZhuyeTheme, cx: &App) -> gpui_kit::Div {
    let metrics = services::desktop_plugins::wasm_desktop_metrics();
    let (plugins, logs) = if let Some(handle) = PluginUiStore::handle(cx) {
        let store = handle.read(cx);
        (
            store.plugins.clone(),
            store.logs.iter().cloned().collect::<Vec<_>>(),
        )
    } else {
        (Vec::new(), Vec::new())
    };

    let mut root = div().w_full().flex().flex_col().gap(px(12.0)).child(
        div()
            .flex()
            .flex_wrap()
            .gap(px(8.0))
            .child(metric_chip("缓存命中", metrics.cache_hits.to_string(), t))
            .child(metric_chip(
                "缓存未命中",
                metrics.cache_misses.to_string(),
                t,
            ))
            .child(metric_chip(
                "缓存组件",
                metrics.cache_entries.to_string(),
                t,
            ))
            .child(metric_chip("累计调用", metrics.total_calls.to_string(), t))
            .child(metric_chip("异常/超时", metrics.total_traps.to_string(), t))
            .child(
                div()
                    .id(ElementId::Name("ext-devtools-refresh".into()))
                    .px(px(10.0))
                    .py(px(5.0))
                    .rounded(px(RADIUS_SM))
                    .bg(t.fill)
                    .cursor_pointer()
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg)
                    .on_click(|_, _, cx| {
                        if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
                            services::desktop_plugins::refresh_desktop_plugins(&host.agent);
                        }
                    })
                    .child("重新扫描"),
            ),
    );

    let mut list = div().w_full().flex().flex_col().gap(px(8.0));
    if plugins.is_empty() {
        list = list.child(
            div()
                .p(px(12.0))
                .rounded(px(RADIUS_MD))
                .bg(t.surface)
                .border_1()
                .border_color(t.line)
                .text_size(px(t.fs_xs))
                .text_color(t.fg_4)
                .child("当前未加载任何包含 desktop.toml 的桌面插件。"),
        );
    }
    for p in plugins {
        let (health_label, health_color) = match &p.health {
            PluginHealthState::Dormant => ("休眠待命".to_string(), t.fg_3),
            PluginHealthState::Active => ("运行中".to_string(), t.ok),
            PluginHealthState::Hibernated => ("已回收内存".to_string(), t.fg_4),
            PluginHealthState::NeedsConsent => ("待授权".to_string(), t.warn),
            PluginHealthState::Degraded { failures, .. } => {
                (format!("熔断 ({failures})"), t.danger)
            }
        };
        let pid_reset = p.plugin_id.clone();
        let pid_revoke = p.plugin_id.clone();
        list = list.child(
            div()
                .w_full()
                .p(px(12.0))
                .rounded(px(RADIUS_MD))
                .bg(t.surface)
                .border_1()
                .border_color(t.line)
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(px(t.fs_sm))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(t.fg)
                                        .child(format!("{} v{}", p.plugin_id, p.version)),
                                )
                                .child(
                                    div()
                                        .text_size(px(t.fs_xs))
                                        .text_color(health_color)
                                        .child(health_label),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .id(ElementId::Name(
                                            format!("ext-dt-reset:{}", p.plugin_id).into(),
                                        ))
                                        .px(px(6.0))
                                        .py(px(3.0))
                                        .rounded(px(RADIUS_SM))
                                        .bg(t.fill)
                                        .cursor_pointer()
                                        .text_size(px(t.fs_xs))
                                        .text_color(t.fg_2)
                                        .on_click(move |_, _, cx| {
                                            if let Some(host) =
                                                cx.try_global::<HostRuntime>().cloned()
                                            {
                                                services::desktop_plugins::reset_desktop_plugin_health(
                                                    &host.agent,
                                                    &pid_reset,
                                                );
                                            }
                                        })
                                        .child("重置"),
                                )
                                .child(
                                    div()
                                        .id(ElementId::Name(
                                            format!("ext-dt-revoke:{}", p.plugin_id).into(),
                                        ))
                                        .px(px(6.0))
                                        .py(px(3.0))
                                        .rounded(px(RADIUS_SM))
                                        .bg(t.fill)
                                        .cursor_pointer()
                                        .text_size(px(t.fs_xs))
                                        .text_color(t.danger)
                                        .on_click(move |_, _, cx| {
                                            if let Some(host) =
                                                cx.try_global::<HostRuntime>().cloned()
                                            {
                                                let _ = services::desktop_plugins::revoke_desktop_plugin_permissions(
                                                    &host.agent,
                                                    &pid_revoke,
                                                );
                                            }
                                        })
                                        .child("撤销权限"),
                                ),
                        ),
                )
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_3)
                        .child(format!(
                            "信任: {} · WASM: {} B · 验签: {} · KV 键: {} · 视图: {} · 命令: {}",
                            p.trust_tier.as_str(),
                            p.wasm_bytes,
                            if p.signature_verified { "是" } else { "否" },
                            p.kv_keys,
                            p.contributes.views.len(),
                            p.contributes.commands.len(),
                        )),
                ),
        );
    }
    root = root.child(list);

    if !logs.is_empty() {
        let mut log_box = div()
            .w_full()
            .p(px(10.0))
            .rounded(px(RADIUS_MD))
            .bg(t.bg_2)
            .border_1()
            .border_color(t.line)
            .flex()
            .flex_col()
            .gap(px(4.0));
        for entry in logs.iter().rev().take(40) {
            let lv_color = match entry.level {
                PluginLogLevel::Error => t.danger,
                PluginLogLevel::Warn => t.warn,
                PluginLogLevel::Debug => t.fg_4,
                PluginLogLevel::Info => t.fg_2,
            };
            log_box = log_box.child(
                div()
                    .text_size(px(t.fs_xs))
                    .text_color(lv_color)
                    .child(format!("[{}] {}", entry.plugin_id, entry.message)),
            );
        }
        root = root.child(log_box);
    }
    root
}

fn metric_chip(label: &str, value: String, t: &ZhuyeTheme) -> gpui_kit::Div {
    div()
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(RADIUS_SM))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(t.fs_xs))
                .text_color(t.fg_3)
                .child(label.to_string()),
        )
        .child(
            div()
                .text_size(px(t.fs_xs))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(t.fg)
                .child(value),
        )
}
