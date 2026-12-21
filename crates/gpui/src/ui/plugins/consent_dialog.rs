//! 桌面端 WASM 插件分级权限与未签名风险同意对话框浮层。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, div, px,
};
use zhuye_desktop_host::services;
use zhuye_plugin_api::{RiskLevel, TrustTier};

use crate::app::HostRuntime;
use crate::stores::PluginUiStore;
use crate::theme::tokens::{RADIUS_LG, RADIUS_SM, ZhuyeTheme};

/// 当存在待确认权限请求时渲染全屏居中同意弹窗（否则返回空占位）。
pub fn consent_overlay(t: &ZhuyeTheme, cx: &App) -> AnyElement {
    let Some(handle) = PluginUiStore::handle(cx) else {
        return div().into_any_element();
    };
    let Some(req) = handle.read(cx).peek_consent().cloned() else {
        return div().into_any_element();
    };

    let (tier_label, tier_color, tier_bg) = match req.trust_tier {
        TrustTier::Official => ("官方发布", t.ok, t.ok_bg),
        TrustTier::Verified => ("已验签", t.ok, t.ok_bg),
        TrustTier::Community => ("社区未验签", t.warn, t.warn_bg),
        TrustTier::LocalDev => ("本地开发", t.accent, t.accent_bg),
    };

    let mut perm_list = div().w_full().flex().flex_col().gap(px(6.0));
    for perm in &req.permissions {
        let (risk_text, risk_color) = match perm.risk_level() {
            RiskLevel::Low => ("低风险", t.fg_3),
            RiskLevel::Medium => ("中风险", t.warn),
            RiskLevel::High => ("高风险", t.danger),
        };
        perm_list = perm_list.child(
            div()
                .w_full()
                .px(px(10.0))
                .py(px(6.0))
                .rounded(px(RADIUS_SM))
                .bg(t.bg_2)
                .border_1()
                .border_color(t.line)
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg)
                        .child(perm.canonical_id()),
                )
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(risk_color)
                        .child(risk_text),
                ),
        );
    }

    let pid_approve = req.plugin_id.clone();
    let perms_approve = req.permissions.clone();
    let unsigned_ok = req.unsigned_wasm;
    let pid_deny = req.plugin_id.clone();

    div()
        .id("plugin-consent-backdrop")
        .absolute()
        .inset_0()
        .bg(t.bg_2)
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .w(px(460.0))
                .p(px(20.0))
                .rounded(px(RADIUS_LG))
                .bg(t.surface)
                .border_1()
                .border_color(t.line_2)
                .flex()
                .flex_col()
                .gap(px(12.0))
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
                                    Icon::new(IconName::CircleAlert)
                                        .size(px(16.0))
                                        .text_color(t.accent),
                                )
                                .child(
                                    div()
                                        .text_size(px(t.fs_md))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(t.fg)
                                        .child(format!("插件权限确认：{}", req.plugin_id)),
                                ),
                        )
                        .child(
                            div()
                                .px(px(6.0))
                                .py(px(2.0))
                                .rounded(px(RADIUS_SM))
                                .bg(tier_bg)
                                .text_size(px(t.fs_xs))
                                .text_color(tier_color)
                                .child(tier_label),
                        ),
                )
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_3)
                        .child(format!(
                            "版本 v{} · 该插件运行在 Wasmtime 沙箱内，但仍需您显式批准以下能力：",
                            req.version
                        )),
                )
                .child(perm_list)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(px(8.0))
                        .child(
                            div()
                                .id(ElementId::Name("plugin-consent-deny".into()))
                                .px(px(12.0))
                                .py(px(6.0))
                                .rounded(px(RADIUS_SM))
                                .bg(t.fill)
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_2)
                                .cursor_pointer()
                                .on_click(move |_, _, cx| {
                                    if let Some(h) = PluginUiStore::handle(cx) {
                                        h.update(cx, |s, cx| s.pop_consent(&pid_deny, cx));
                                    }
                                })
                                .child("暂不授权"),
                        )
                        .child(
                            div()
                                .id(ElementId::Name("plugin-consent-approve".into()))
                                .px(px(12.0))
                                .py(px(6.0))
                                .rounded(px(RADIUS_SM))
                                .bg(t.accent)
                                .text_size(px(t.fs_xs))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(t.on_white)
                                .cursor_pointer()
                                .on_click(move |_, _, cx| {
                                    if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
                                        let _ = services::desktop_plugins::grant_desktop_plugin_permissions(
                                            &host.agent,
                                            &pid_approve,
                                            perms_approve.clone(),
                                            unsigned_ok,
                                        );
                                    }
                                    if let Some(h) = PluginUiStore::handle(cx) {
                                        h.update(cx, |s, cx| s.pop_consent(&pid_approve, cx));
                                    }
                                })
                                .child("批准并启用"),
                        ),
                ),
        )
        .into_any_element()
}
