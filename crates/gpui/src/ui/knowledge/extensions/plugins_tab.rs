//! 扩展中心「插件」页签渲染：内置门控插件（Bundled）+ 已安装磁盘插件 + `user_config` 表单。

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui_kit::component::input::InputState;
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::domain::download_mirrors::{
    current_plugin_platform_slug, current_plugin_target_triple, plugin_target_matches_host,
    plugin_target_short_label,
};
use zhuye_desktop_host::services::plugins::{BundledPluginInfo, PluginInfo, PluginUserConfigField};

use crate::theme::tokens::{RADIUS_MD, ZhuyeTheme};
use crate::ui::knowledge::plugin_config_form::{PickConfigPathCb, render_user_config_panel};
use crate::ui::primitives::{badge_pill, danger_btn, pill_btn, tr, with_tooltip};

pub(crate) type UnitPluginCb = Rc<dyn Fn(&mut Window, &mut App)>;
pub(crate) type TogglePluginCb = Rc<dyn Fn(String, bool, &mut Window, &mut App)>;
pub(crate) type UninstallPluginCb = Rc<dyn Fn(String, String, &mut Window, &mut App)>;
pub(crate) type PluginFieldsCb =
    Rc<dyn Fn(String, Vec<PluginUserConfigField>, &mut Window, &mut App)>;
pub(crate) type ToggleBoolFieldCb = Rc<dyn Fn(String, String, bool, &mut Window, &mut App)>;

/// 插件 Tab 交互回调表。
pub(crate) struct PluginsTabHandlers {
    pub on_install_local: UnitPluginCb,
    pub on_install_archive: UnitPluginCb,
    pub on_rescan: UnitPluginCb,
    pub on_toggle: TogglePluginCb,
    pub on_uninstall: UninstallPluginCb,
    pub on_toggle_cfg: PluginFieldsCb,
    pub on_toggle_bool_field: ToggleBoolFieldCb,
    pub on_pick_config_path: PickConfigPathCb,
    pub on_save_cfg: PluginFieldsCb,
}

/// 渲染内置门控插件与已安装插件列表。
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_plugins_tab(
    bundled: &[BundledPluginInfo],
    plugins: &[PluginInfo],
    disk_configs: &HashMap<String, Vec<PluginUserConfigField>>,
    expanded_cfg: &HashSet<String>,
    bool_drafts: &HashMap<(String, String), bool>,
    cfg_inputs: &HashMap<(String, String), Entity<InputState>>,
    t: &ZhuyeTheme,
    cx: &App,
    h: PluginsTabHandlers,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(section_heading(
                    tr("marketplace.bundledPluginsTitle", cx),
                    t,
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            pill_btn("pl-rescan", tr("marketplace.rescan", cx), false, t).on_click(
                                {
                                    let cb = h.on_rescan.clone();
                                    move |_, w, cx| cb(w, cx)
                                },
                            ),
                        )
                        .child(
                            pill_btn(
                                "pl-inst-arch",
                                tr("marketplace.installArchive", cx),
                                false,
                                t,
                            )
                            .on_click({
                                let cb = h.on_install_archive.clone();
                                move |_, w, cx| cb(w, cx)
                            }),
                        )
                        .child(
                            pill_btn("pl-inst-local", tr("marketplace.installLocal", cx), true, t)
                                .on_click({
                                    let cb = h.on_install_local.clone();
                                    move |_, w, cx| cb(w, cx)
                                }),
                        ),
                ),
        )
        .children(bundled.iter().enumerate().map(|(i, b)| {
            render_bundled_row(
                i,
                b,
                expanded_cfg.contains(&b.name),
                bool_drafts,
                cfg_inputs,
                t,
                cx,
                &h,
            )
        }))
        .when(!plugins.is_empty(), |el| {
            el.child(section_heading(
                tr("marketplace.installedPluginsTitle", cx),
                t,
            ))
            .children(plugins.iter().enumerate().map(|(i, p)| {
                let fields = disk_configs.get(&p.id).map(|v| v.as_slice()).unwrap_or(&[]);
                render_installed_row(
                    i,
                    p,
                    fields,
                    expanded_cfg.contains(&p.id),
                    bool_drafts,
                    cfg_inputs,
                    t,
                    cx,
                    &h,
                )
            }))
        })
        .into_any_element()
}

fn section_heading(title: String, t: &ZhuyeTheme) -> gpui_kit::Div {
    div()
        .text_size(px(t.fs_xs))
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        .text_color(t.fg_3)
        .child(title)
}

#[allow(clippy::too_many_arguments)]
fn render_bundled_row(
    idx: usize,
    b: &BundledPluginInfo,
    open: bool,
    bool_drafts: &HashMap<(String, String), bool>,
    cfg_inputs: &HashMap<(String, String), Entity<InputState>>,
    t: &ZhuyeTheme,
    cx: &App,
    h: &PluginsTabHandlers,
) -> AnyElement {
    let name_tog = b.name.clone();
    let name_cfg = b.name.clone();
    let fields_cfg = b.user_config.clone();
    let next = !b.enabled;

    let runtime_badge: AnyElement = if b.runtime_mounted {
        badge_pill(
            tr("marketplace.runtimeActive", cx),
            t.accent_soft,
            t.accent,
            t,
        )
    } else if b.enabled {
        let (label_key, tip_key) = match b.inactive_reason.as_deref() {
            Some("needs_quota") => (
                "marketplace.runtimeNeedsQuota",
                "marketplace.runtimeNeedsQuotaTip",
            ),
            Some("needs_api_key") => (
                "marketplace.runtimeNeedsApiKey",
                "marketplace.runtimeNeedsApiKeyTip",
            ),
            Some("awaiting_session") => (
                "marketplace.runtimeAwaitingSession",
                "marketplace.runtimeAwaitingSessionTip",
            ),
            _ => (
                "marketplace.runtimeStandby",
                "marketplace.runtimeStandbyTip",
            ),
        };
        with_tooltip(
            div().id(("pl-bun-rt", idx)).child(badge_pill(
                tr(label_key, cx),
                t.surface_2,
                t.fg_2,
                t,
            )),
            tr(tip_key, cx),
        )
        .into_any_element()
    } else {
        badge_pill(
            tr("marketplace.runtimeInactive", cx),
            t.surface_2,
            t.fg_4,
            t,
        )
    };
    let default_badge = badge_pill(
        if b.default_enabled {
            tr("marketplace.defaultOn", cx)
        } else {
            tr("marketplace.defaultOff", cx)
        },
        t.surface_2,
        t.fg_3,
        t,
    );

    div()
        .p(px(12.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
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
                                        .child(b.name.clone()),
                                )
                                .child(default_badge)
                                .child(runtime_badge),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_3)
                                .child(b.description.clone()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .when(!b.user_config.is_empty(), |row| {
                            let cb = h.on_toggle_cfg.clone();
                            row.child(
                                pill_btn(
                                    format!("pl-bun-cfg-{idx}"),
                                    if open {
                                        tr("marketplace.hideConfig", cx)
                                    } else {
                                        tr("marketplace.configure", cx)
                                    },
                                    open,
                                    t,
                                )
                                .on_click(move |_, w, cx| {
                                    cb(name_cfg.clone(), fields_cfg.clone(), w, cx)
                                }),
                            )
                        })
                        .child(
                            pill_btn(
                                format!("pl-bun-tog-{idx}"),
                                if b.enabled {
                                    tr("common.enabled", cx)
                                } else {
                                    tr("common.disabled", cx)
                                },
                                b.enabled,
                                t,
                            )
                            .on_click({
                                let cb = h.on_toggle.clone();
                                move |_, w, cx| cb(name_tog.clone(), next, w, cx)
                            }),
                        ),
                ),
        )
        .when(open && !b.user_config.is_empty(), |card| {
            card.child(render_user_config_panel(
                &b.name,
                &b.user_config,
                bool_drafts,
                cfg_inputs,
                t,
                cx,
                h,
            ))
        })
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_installed_row(
    idx: usize,
    p: &PluginInfo,
    fields: &[PluginUserConfigField],
    open: bool,
    bool_drafts: &HashMap<(String, String), bool>,
    cfg_inputs: &HashMap<(String, String), Entity<InputState>>,
    t: &ZhuyeTheme,
    cx: &App,
    h: &PluginsTabHandlers,
) -> AnyElement {
    let (id1, id2, id_cfg, sc, next_en) = (
        p.id.clone(),
        p.id.clone(),
        p.id.clone(),
        p.scope.clone(),
        !p.enabled,
    );
    let fields_cfg = fields.to_vec();

    div()
        .p(px(12.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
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
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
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
                                        .child(p.id.clone()),
                                )
                                .child(badge_pill(&p.version, t.surface_2, t.fg_2, t))
                                .child(badge_pill(&p.scope, t.surface_2, t.fg_3, t))
                                .children(p.bin_targets.iter().map(|bt| {
                                    if bt == "flat" {
                                        return badge_pill(
                                            tr("marketplace.flatBinLayout", cx),
                                            t.surface_2,
                                            t.fg_4,
                                            t,
                                        );
                                    }
                                    let matches = plugin_target_matches_host(
                                        bt,
                                        current_plugin_target_triple(),
                                        current_plugin_platform_slug(),
                                    );
                                    badge_pill(
                                        plugin_target_short_label(bt),
                                        if matches { t.accent_soft } else { t.surface_2 },
                                        if matches { t.accent } else { t.fg_4 },
                                        t,
                                    )
                                }))
                                .when(!p.host_bin_compatible, |row| {
                                    row.child(badge_pill(
                                        tr("marketplace.hostBinMismatch", cx),
                                        t.warn_bg,
                                        t.warn,
                                        t,
                                    ))
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_4)
                                .child(p.install_path.clone()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .when(!fields.is_empty(), |row| {
                            let cb = h.on_toggle_cfg.clone();
                            row.child(
                                pill_btn(
                                    format!("pl-cfg-{idx}"),
                                    if open {
                                        tr("marketplace.hideConfig", cx)
                                    } else {
                                        tr("marketplace.configure", cx)
                                    },
                                    open,
                                    t,
                                )
                                .on_click(move |_, w, cx| {
                                    cb(id_cfg.clone(), fields_cfg.clone(), w, cx)
                                }),
                            )
                        })
                        .child(
                            pill_btn(
                                format!("pl-tog-{idx}"),
                                if p.enabled {
                                    tr("common.enabled", cx)
                                } else {
                                    tr("common.disabled", cx)
                                },
                                p.enabled,
                                t,
                            )
                            .on_click({
                                let cb = h.on_toggle.clone();
                                move |_, w, cx| cb(id1.clone(), next_en, w, cx)
                            }),
                        )
                        .child(
                            danger_btn(
                                format!("pl-un-{idx}"),
                                tr("harness.market.uninstall", cx),
                                t,
                            )
                            .on_click({
                                let cb = h.on_uninstall.clone();
                                move |_, w, cx| cb(id2.clone(), sc.clone(), w, cx)
                            }),
                        ),
                ),
        )
        .when(open && !fields.is_empty(), |card| {
            card.child(render_user_config_panel(
                &p.id,
                fields,
                bool_drafts,
                cfg_inputs,
                t,
                cx,
                h,
            ))
        })
        .into_any_element()
}
