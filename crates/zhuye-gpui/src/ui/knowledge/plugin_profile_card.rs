//! 扩展中心「插件」页的 `PluginProfile`（`Standard` / `Pure`）装配预设卡片与实时能力摘要。

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, FontWeight, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled, Window, div, px,
};
use zhuye_desktop_host::services::plugins::{
    BundledPluginInfo, PluginProfile, PluginsConfiguredEvent,
};

use crate::theme::tokens::{RADIUS_MD, ZhuyeTheme};
use crate::ui::primitives::{badge_pill, pill_btn, tr, tr_vars};

pub(crate) type SetPluginProfileCb = Rc<dyn Fn(PluginProfile, &mut Window, &mut App)>;

/// 渲染 `PluginProfile`（标准 / 纯净基座）切换条与实时生效统计摘要。
pub(crate) fn render_plugin_profile_card(
    profile: PluginProfile,
    caps: Option<&PluginsConfiguredEvent>,
    bundled: &[BundledPluginInfo],
    t: &ZhuyeTheme,
    cx: &App,
    on_select: SetPluginProfileCb,
) -> AnyElement {
    let (active_count, disabled_count) = if let Some(cap) = caps {
        (cap.active_plugins.len(), cap.disabled_plugins.len())
    } else {
        let active = bundled.iter().filter(|b| b.enabled).count();
        (active, bundled.len().saturating_sub(active))
    };
    let summary = tr_vars(
        "marketplace.profileSummary",
        &[
            ("active", active_count.to_string()),
            ("disabled", disabled_count.to_string()),
        ],
        cx,
    );
    let is_std = profile == PluginProfile::Standard;
    let is_pure = profile == PluginProfile::Pure;

    div()
        .p(px(12.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(t.fs_sm))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.fg)
                                .child(tr("marketplace.pluginProfileTitle", cx)),
                        )
                        .child(badge_pill(summary, t.surface_2, t.fg_3, t)),
                )
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_3)
                        .child(tr("marketplace.pluginProfileDesc", cx)),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    pill_btn(
                        "pl-prof-standard",
                        tr("marketplace.profileStandard", cx),
                        is_std,
                        t,
                    )
                    .on_click({
                        let cb = on_select.clone();
                        move |_, w, cx| cb(PluginProfile::Standard, w, cx)
                    }),
                )
                .child(
                    pill_btn(
                        "pl-prof-pure",
                        tr("marketplace.profilePure", cx),
                        is_pure,
                        t,
                    )
                    .on_click(move |_, w, cx| on_select(PluginProfile::Pure, w, cx)),
                ),
        )
        .into_any_element()
}
