//! 扩展中心「官方二进制插件与端侧 GGUF 模型」下载及多路加速区（支持镜像切换、断点续传进度与 SHA-256 校验）。

use std::rc::Rc;

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::domain::download_mirrors::{MirrorMode, plugin_target_short_label};
use zhuye_desktop_host::services::download::DownloadProgress;
use zhuye_desktop_host::services::plugins::{
    LfmDownloadOutcome, LfmModelPreset, LocalModelFileInfo, OfficialPluginCatalogSnapshot,
};

use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::knowledge::distill_model_box::{
    format_download_progress_line, render_memory_distill_model_box,
};
use crate::ui::primitives::{badge_pill, pill_btn, tr, tr_vars};

/// 官方插件与模型下载 UI 状态包。
#[derive(Debug, Clone)]
pub struct ReleasePluginsUiState {
    pub catalog: Option<OfficialPluginCatalogSnapshot>,
    pub loading_catalog: bool,
    pub downloading_plugin: Option<String>,
    pub plugin_progress: Option<DownloadProgress>,
    pub lfm_presets: Vec<LfmModelPreset>,
    pub local_models: Vec<LocalModelFileInfo>,
    pub selected_lfm_quant: String,
    pub downloading_model: bool,
    pub model_progress: Option<DownloadProgress>,
    pub last_model_outcome: Option<LfmDownloadOutcome>,
}

impl Default for ReleasePluginsUiState {
    fn default() -> Self {
        Self {
            catalog: None,
            loading_catalog: false,
            downloading_plugin: None,
            plugin_progress: None,
            lfm_presets: Vec::new(),
            local_models: Vec::new(),
            selected_lfm_quant: "QAD-Q4_0".to_string(),
            downloading_model: false,
            model_progress: None,
            last_model_outcome: None,
        }
    }
}

pub(crate) type DownloadPluginCb =
    Rc<dyn Fn(String, Option<String>, Option<String>, Option<String>, &mut Window, &mut App)>;
pub(crate) type SelectMirrorModeCb = Rc<dyn Fn(MirrorMode, &mut Window, &mut App)>;
pub(crate) type SelectQuantCb = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub(crate) type UnitCb = Rc<dyn Fn(&mut Window, &mut App)>;

/// 官方二进制插件卡片动作回调表。
pub(crate) struct ReleasePluginsHandlers {
    pub on_refresh: UnitCb,
    pub on_set_mirror_mode: SelectMirrorModeCb,
    pub on_install: DownloadPluginCb,
    pub on_select_quant: SelectQuantCb,
    pub on_download_model: UnitCb,
}

/// 渲染官方二进制插件发布区 + 加速模式控制 + `memory-distill` GGUF 模型引导下载条。
pub(crate) fn render_release_plugins_card(
    st: &ReleasePluginsUiState,
    mirror_mode: MirrorMode,
    mirror_input: &Entity<InputState>,
    t: &ZhuyeTheme,
    cx: &App,
    h: ReleasePluginsHandlers,
) -> AnyElement {
    let triple_label = st
        .catalog
        .as_ref()
        .and_then(|c| c.target_triple.clone())
        .unwrap_or_else(|| "unknown".to_string());
    let triple_badge = if triple_label == "unknown" {
        "unknown".to_string()
    } else {
        format!(
            "{} · {triple_label}",
            plugin_target_short_label(&triple_label)
        )
    };
    let mirror_tag = st
        .catalog
        .as_ref()
        .and_then(|c| c.resolved_mirror.as_ref())
        .map(|m| {
            format!(
                "{m} · {}",
                st.catalog.as_ref().map_or("", |c| c.release_tag.as_str())
            )
        })
        .unwrap_or_else(|| {
            st.catalog
                .as_ref()
                .map_or("latest".to_string(), |c| c.release_tag.clone())
        });

    div()
        .id("mkt-release-plugins-card")
        .p(px(12.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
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
                                .child(tr("marketplace.officialPluginsTitle", cx)),
                        )
                        .child(badge_pill(&triple_badge, t.surface_2, t.fg_3, t))
                        .child(badge_pill(&mirror_tag, t.accent_soft, t.accent, t)),
                )
                .child(
                    div().flex().items_center().gap(px(6.0)).child(
                        pill_btn(
                            "rel-refresh",
                            if st.loading_catalog {
                                tr("common.loading", cx)
                            } else {
                                tr("common.refresh", cx)
                            },
                            false,
                            t,
                        )
                        .on_click({
                            let cb = h.on_refresh.clone();
                            move |_, w, cx| cb(w, cx)
                        }),
                    ),
                ),
        )
        .child(
            div()
                .text_size(px(t.fs_xs))
                .text_color(t.fg_4)
                .child(tr("marketplace.officialPluginsDesc", cx)),
        )
        .child(render_acceleration_bar(
            mirror_mode,
            mirror_input,
            t,
            cx,
            &h,
        ))
        .when_some(
            st.catalog.as_ref().and_then(|c| {
                (!c.remote_reachable)
                    .then(|| c.remote_error.clone())
                    .flatten()
            }),
            |el, err| {
                el.child(
                    div()
                        .px(px(8.0))
                        .py(px(6.0))
                        .rounded(px(RADIUS_SM))
                        .bg(t.warn_bg)
                        .text_size(px(t.fs_xs))
                        .text_color(t.warn)
                        .child(tr_vars(
                            "marketplace.officialFallbackWarn",
                            &[("error", err)],
                            cx,
                        )),
                )
            },
        )
        .when_some(st.catalog.as_ref(), |el, cat| {
            el.children(cat.items.iter().enumerate().map(|(i, item)| {
                let busy_this = st.downloading_plugin.as_deref() == Some(item.name.as_str());
                let (asset, sha) = (item.selected_asset.clone(), item.sha256.clone());
                let can_install =
                    item.platform_supported && !item.missing_in_release && asset.is_some();
                let name_c = item.name.clone();
                let asset_c = asset.clone();
                let sha_c = sha.clone();
                let tag_c = Some(item.release_tag.clone());
                let cb_inst = h.on_install.clone();

                let status_badge = if let Some(cur) = &item.installed_version {
                    if item.update_available {
                        badge_pill(
                            tr_vars(
                                "marketplace.updateReady",
                                &[("cur", cur.clone()), ("next", item.latest_version.clone())],
                                cx,
                            ),
                            t.warn_bg,
                            t.warn,
                            t,
                        )
                    } else if item.installed_enabled {
                        badge_pill(
                            format!("{} v{cur}", tr("common.enabled", cx)),
                            t.ok_bg,
                            t.ok,
                            t,
                        )
                    } else {
                        badge_pill(
                            format!("{} v{cur}", tr("marketplace.installedLabel", cx)),
                            t.surface_2,
                            t.fg_2,
                            t,
                        )
                    }
                } else if !item.platform_supported {
                    badge_pill(tr("marketplace.unsupportedArch", cx), t.warn_bg, t.warn, t)
                } else if item.missing_in_release {
                    badge_pill(tr("marketplace.missingInRelease", cx), t.warn_bg, t.warn, t)
                } else {
                    badge_pill(format!("v{}", item.latest_version), t.surface_2, t.fg_3, t)
                };

                let unavailable_hint = if !item.platform_supported {
                    Some(tr_vars(
                        "marketplace.unsupportedArchHint",
                        &[(
                            "triple",
                            item.target_triple
                                .clone()
                                .unwrap_or_else(|| "unknown".into()),
                        )],
                        cx,
                    ))
                } else if item.missing_in_release {
                    Some(tr_vars(
                        "marketplace.missingInReleaseHint",
                        &[
                            (
                                "triple",
                                item.target_triple
                                    .clone()
                                    .unwrap_or_else(|| "unknown".into()),
                            ),
                            ("tag", item.release_tag.clone()),
                        ],
                        cx,
                    ))
                } else {
                    None
                };

                let btn_label = if busy_this {
                    tr("marketplace.downloadingShort", cx)
                } else if item.installed_version.is_some() {
                    if item.update_available {
                        tr("marketplace.updateBtn", cx)
                    } else {
                        tr("marketplace.reinstallBtn", cx)
                    }
                } else {
                    tr("marketplace.downloadInstallBtn", cx)
                };

                div()
                    .p(px(10.0))
                    .rounded(px(RADIUS_SM))
                    .bg(t.bg_2)
                    .border_1()
                    .border_color(if busy_this { t.accent_line } else { t.line })
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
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
                                                    .child(item.name.clone()),
                                            )
                                            .child(badge_pill(
                                                &item.capabilities,
                                                t.surface_2,
                                                t.fg_3,
                                                t,
                                            ))
                                            .when_some(item.archive_format.as_ref(), |row, fmt| {
                                                row.child(badge_pill(
                                                    format!(".{fmt}"),
                                                    t.surface_2,
                                                    t.fg_4,
                                                    t,
                                                ))
                                            })
                                            .child(status_badge),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(t.fs_xs))
                                            .text_color(t.fg_3)
                                            .child(item.description.clone()),
                                    )
                                    .when(!item.targets.is_empty(), |col| {
                                        col.child(render_targets_matrix(
                                            &item.targets,
                                            &item.available_targets,
                                            item.target_triple.as_deref(),
                                            t,
                                        ))
                                    })
                                    .when_some(unavailable_hint, |col, hint| {
                                        col.child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(t.warn)
                                                .child(hint),
                                        )
                                    })
                                    .when_some(asset.as_ref(), |col, file| {
                                        let sha_hint = sha
                                            .as_deref()
                                            .map(|s| {
                                                let short: String = s.chars().take(8).collect();
                                                format!(" · sha256:{short}…")
                                            })
                                            .unwrap_or_default();
                                        col.child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(t.fg_4)
                                                .child(format!("{file}{sha_hint}")),
                                        )
                                    }),
                            )
                            .when(can_install, |row| {
                                row.child(
                                    pill_btn(
                                        format!("rel-inst-{i}"),
                                        btn_label,
                                        item.installed_version.is_none() || item.update_available,
                                        t,
                                    )
                                    .on_click(
                                        move |_, w, cx| {
                                            cb_inst(
                                                name_c.clone(),
                                                asset_c.clone(),
                                                sha_c.clone(),
                                                tag_c.clone(),
                                                w,
                                                cx,
                                            );
                                        },
                                    ),
                                )
                            }),
                    )
                    .when(busy_this, |card| {
                        let line = format_download_progress_line(st.plugin_progress.as_ref(), cx);
                        card.child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.accent)
                                .child(line),
                        )
                    })
                    .when(item.requires_model, |card| {
                        card.child(render_memory_distill_model_box(st, t, cx, &h))
                    })
            }))
        })
        .into_any_element()
}

fn render_acceleration_bar(
    mirror_mode: MirrorMode,
    mirror_input: &Entity<InputState>,
    t: &ZhuyeTheme,
    cx: &App,
    h: &ReleasePluginsHandlers,
) -> gpui_kit::Div {
    let modes = [
        (
            "rel-mode-auto",
            MirrorMode::AutoFailover,
            "marketplace.mirrorAuto",
        ),
        (
            "rel-mode-direct",
            MirrorMode::DirectFirst,
            "marketplace.mirrorDirect",
        ),
        (
            "rel-mode-custom",
            MirrorMode::CustomOnly,
            "marketplace.mirrorCustom",
        ),
    ];
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .children(modes.into_iter().map(|(id, mode, key)| {
            let cb = h.on_set_mirror_mode.clone();
            pill_btn(id, tr(key, cx), mirror_mode == mode, t)
                .on_click(move |_, w, cx| cb(mode, w, cx))
        }))
        .child(
            div()
                .flex_1()
                .min_w(px(180.0))
                .child(Input::new(mirror_input)),
        )
}

fn render_targets_matrix(
    declared: &[String],
    available: &[String],
    host_triple: Option<&str>,
    t: &ZhuyeTheme,
) -> gpui_kit::Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(4.0))
        .children(declared.iter().map(|target| {
            let is_host = host_triple.is_some_and(|h| h == target);
            let missing_remotely = !available.is_empty() && !available.iter().any(|a| a == target);
            let (bg, fg) = if is_host && !missing_remotely {
                (t.accent_soft, t.accent)
            } else if missing_remotely {
                (t.warn_bg, t.warn)
            } else {
                (t.surface_2, t.fg_4)
            };
            badge_pill(plugin_target_short_label(target), bg, fg, t)
        }))
}
