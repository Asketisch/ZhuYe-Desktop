//! 设置页基础分区渲染（通用 / 外观）与共享卡片原语（Agent 与高级分区拆至 `sections_agent`）。

pub mod sections_agent;
pub mod sections_ast;

use gpui_kit::component::input::TextareaState;
use gpui_kit::{
    AnyElement, App, Entity, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_config::{ZhuyeConfig, load_from_str};
use zhuye_desktop_host::domain::download_mirrors::MirrorMode;
use zhuye_desktop_host::services::maintenance::UpdateInfo;
use zhuye_desktop_host::services::runtime_status::{ConfigInfo, CredentialPoolStatus};

use crate::i18n::{I18nState, Locale};
use crate::stores::PreferencesStore;
use crate::theme::tokens::{CompactDensity, RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::theme::{ThemePreference, ThemeState};
use crate::ui::knowledge::PermissionsPageView;
use crate::ui::nav::ShellActions;
use crate::ui::primitives::{pill_btn, tr, tr_vars};
use crate::widgets::code_diff::CodeViewerView;

// 保持 `settings::sections` 对外导出的分区函数集合不变。
pub use crate::ui::settings::sections_agent::{
    render_advanced_section, render_behavior_section, render_personalization_section,
};

/// 设置页非扩展类的分区渲染状态持有容器。
pub struct SettingsSectionState {
    pub cfg: ZhuyeConfig,
    pub cfg_info: Option<ConfigInfo>,
    pub pool_status: Vec<CredentialPoolStatus>,
    pub update_info: Option<UpdateInfo>,
    pub instructions: Entity<TextareaState>,
    pub raw_toml_editor: Entity<CodeViewerView>,
    pub permissions: Entity<PermissionsPageView>,
}

/// 构造设置页统一样式的分区卡片容器。
pub fn settings_card(title: impl Into<String>, t: &ZhuyeTheme) -> gpui_kit::Div {
    div()
        .p(px(14.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .text_size(px(t.fs_sm))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(t.fg)
                .child(title.into()),
        )
}

/// 构造设置页左右对照单行配置项。
pub fn settings_row(
    label: impl Into<String>,
    ctl: impl IntoElement,
    t: &ZhuyeTheme,
) -> gpui_kit::Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .text_size(px(t.fs_sm))
                .text_color(t.fg_2)
                .child(label.into()),
        )
        .child(ctl)
}

/// 渲染通用分区（语言切换 / 工作区路径 / 配置健康 / 版本更新检查）。
pub fn render_general_section<FCheck>(
    st: &SettingsSectionState,
    t: &ZhuyeTheme,
    cx: &App,
    on_check_update: FCheck,
) -> AnyElement
where
    FCheck: Fn(&mut Window, &mut App) + 'static,
{
    let locale = I18nState::current_locale(cx);
    let ws = st
        .cfg_info
        .as_ref()
        .map(|i| i.workspace.clone())
        .unwrap_or_else(|| ".".into());
    let issues = st
        .cfg_info
        .as_ref()
        .map(|i| i.issues.clone())
        .unwrap_or_default();

    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            settings_card(tr("settings.general", cx), t)
                .child(settings_row(
                    tr("settings.language", cx),
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            pill_btn("set-loc-zh", "中文", locale == Locale::ZhCn, t).on_click(
                                |_, window, cx| {
                                    if let Some(p) = cx.try_global::<PreferencesStore>() {
                                        p.update(|d| d.locale = Some(Locale::ZhCn));
                                    }
                                    I18nState::set_locale(Locale::ZhCn, cx);
                                    window.refresh();
                                },
                            ),
                        )
                        .child(
                            pill_btn("set-loc-en", "English", locale == Locale::En, t).on_click(
                                |_, window, cx| {
                                    if let Some(p) = cx.try_global::<PreferencesStore>() {
                                        p.update(|d| d.locale = Some(Locale::En));
                                    }
                                    I18nState::set_locale(Locale::En, cx);
                                    window.refresh();
                                },
                            ),
                        ),
                    t,
                ))
                .child(settings_row(
                    tr("about.workspace", cx),
                    div().text_size(px(t.fs_xs)).text_color(t.fg_3).child(ws),
                    t,
                )),
        )
        .when(!issues.is_empty(), |el| {
            el.child(
                settings_card(tr("settings.general.configHealth", cx), t).children(
                    issues.into_iter().map(|iss| {
                        div()
                            .p(px(8.0))
                            .rounded(px(RADIUS_SM))
                            .bg(if iss.level == "critical" {
                                t.danger_bg
                            } else {
                                t.warn_bg
                            })
                            .text_size(px(t.fs_xs))
                            .text_color(if iss.level == "critical" {
                                t.danger
                            } else {
                                t.warn
                            })
                            .child(format!("[{}] {}", iss.level, tr(&iss.key, cx)))
                    }),
                ),
            )
        })
        .child(
            settings_card(tr("settings.updates.title", cx), t)
                .child(settings_row(
                    tr_vars(
                        "updater.version",
                        &[("version", env!("CARGO_PKG_VERSION"))],
                        cx,
                    ),
                    pill_btn("set-upd-chk", tr("settings.updates.check", cx), false, t)
                        .on_click(move |_, w, cx| on_check_update(w, cx)),
                    t,
                ))
                .child({
                    let accel = cx
                        .try_global::<PreferencesStore>()
                        .map(|p| p.read(|d| d.download_accel.clone()))
                        .unwrap_or_default();
                    let cur_custom_auto = accel.custom_mirror.clone();
                    let cur_custom_direct = accel.custom_mirror.clone();
                    settings_row(
                        tr("settings.updates.mirrorLabel", cx),
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                pill_btn(
                                    "set-upd-mirror-auto",
                                    tr("marketplace.mirrorAuto", cx),
                                    accel.mode != MirrorMode::DirectFirst,
                                    t,
                                )
                                .on_click(move |_, _, cx| {
                                    if let Some(p) = cx.try_global::<PreferencesStore>() {
                                        p.set_download_accel(
                                            zhuye_desktop_host::domain::download_mirrors::DownloadAccelerationOptions {
                                                mode: MirrorMode::AutoFailover,
                                                custom_mirror: cur_custom_auto.clone(),
                                            },
                                        );
                                        cx.refresh_windows();
                                    }
                                }),
                            )
                            .child(
                                pill_btn(
                                    "set-upd-mirror-direct",
                                    tr("marketplace.mirrorDirect", cx),
                                    accel.mode == MirrorMode::DirectFirst,
                                    t,
                                )
                                .on_click(move |_, _, cx| {
                                    if let Some(p) = cx.try_global::<PreferencesStore>() {
                                        p.set_download_accel(
                                            zhuye_desktop_host::domain::download_mirrors::DownloadAccelerationOptions {
                                                mode: MirrorMode::DirectFirst,
                                                custom_mirror: cur_custom_direct.clone(),
                                            },
                                        );
                                        cx.refresh_windows();
                                    }
                                }),
                            )
                            .children(
                                [
                                    "https://gh-proxy.com/",
                                    "https://gh-proxy.org/",
                                    "https://ghfast.top/",
                                ]
                                .into_iter()
                                .enumerate()
                                .map(|(idx, preset)| {
                                    let active = accel.custom_mirror.as_deref() == Some(preset);
                                    pill_btn(
                                        format!("set-upd-mirror-preset-{idx}"),
                                        preset,
                                        active,
                                        t,
                                    )
                                    .on_click(move |_, _, cx| {
                                        if let Some(p) = cx.try_global::<PreferencesStore>() {
                                            p.set_download_accel(
                                                zhuye_desktop_host::domain::download_mirrors::DownloadAccelerationOptions {
                                                    mode: MirrorMode::AutoFailover,
                                                    custom_mirror: Some(preset.to_string()),
                                                },
                                            );
                                            cx.refresh_windows();
                                        }
                                    })
                                }),
                            ),
                        t,
                    )
                })
                .when_some(st.update_info.as_ref(), |card, u| {
                    let release_url = u.release_url.clone().filter(|s| !s.trim().is_empty());
                    card.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .text_size(px(t.fs_xs))
                                    .text_color(if u.update_available { t.ok } else { t.fg_3 })
                                    .child(if let Some(e) = &u.error {
                                        tr_vars("updater.error", &[("err", e)], cx)
                                    } else if u.update_available {
                                        tr_vars(
                                            "updater.newRelease",
                                            &[(
                                                "version",
                                                u.latest_version.as_deref().unwrap_or(""),
                                            )],
                                            cx,
                                        )
                                    } else {
                                        tr("settings.updates.upToDate", cx)
                                    }),
                            )
                            .when_some(release_url, |row, url| {
                                row.child(
                                    pill_btn(
                                        "set-upd-open",
                                        tr("settings.updates.openRelease", cx),
                                        u.update_available,
                                        t,
                                    )
                                    .on_click(
                                        move |_, _, cx| {
                                            crate::os::open_safe_external_url(&url, cx);
                                        },
                                    ),
                                )
                            }),
                    )
                }),
        )
        .child(settings_card(tr("import.title", cx), t).child(settings_row(
            tr("import.settingsHint", cx),
            pill_btn("set-open-import", tr("import.openAction", cx), false, t).on_click(
                |_, w, cx| {
                    crate::ui::harness::import_dialog::open_import_sessions_dialog(w, cx);
                },
            ),
            t,
        )))
        .into_any_element()
}

/// 渲染外观分区（主题偏好 / 语义色彩 / 紧凑密度 / 分栏 Diff 开关）。
pub fn render_appearance_section(t: &ZhuyeTheme, cx: &App) -> AnyElement {
    let ts = cx
        .try_global::<ThemeState>()
        .map(|s| (s.preference, s.semantic))
        .unwrap_or((ThemePreference::System, true));
    let prefs = cx
        .try_global::<PreferencesStore>()
        .map(|p| p.snapshot().ui_prefs)
        .unwrap_or_default();

    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            settings_card(tr("settingsPage.nav.appearance", cx), t)
                .child(settings_row(
                    tr("settings.theme", cx),
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            pill_btn(
                                "app-th-sys",
                                tr("settings.display.system", cx),
                                ts.0 == ThemePreference::System,
                                t,
                            )
                            .on_click(|_, w, cx| apply_theme_pref(ThemePreference::System, w, cx)),
                        )
                        .child(
                            pill_btn(
                                "app-th-dark",
                                tr("settings.display.dark", cx),
                                ts.0 == ThemePreference::Dark,
                                t,
                            )
                            .on_click(|_, w, cx| apply_theme_pref(ThemePreference::Dark, w, cx)),
                        )
                        .child(
                            pill_btn(
                                "app-th-light",
                                tr("settings.display.light", cx),
                                ts.0 == ThemePreference::Light,
                                t,
                            )
                            .on_click(|_, w, cx| apply_theme_pref(ThemePreference::Light, w, cx)),
                        ),
                    t,
                ))
                .child(settings_row(
                    tr("settings.display.semanticColors", cx),
                    pill_btn(
                        "app-sem",
                        if ts.1 {
                            tr("common.on", cx)
                        } else {
                            tr("settings.display.monochrome", cx)
                        },
                        ts.1,
                        t,
                    )
                    .on_click(|_, w, cx| {
                        let sem = ShellActions::toggle_semantic(cx);
                        let pref = cx
                            .try_global::<ThemeState>()
                            .map(|s| s.preference)
                            .unwrap_or(ThemePreference::System);
                        ThemeState::set_appearance(pref, sem, Some(w), cx);
                    }),
                    t,
                ))
                .child(settings_row(
                    tr("settings.display.compactDensity", cx),
                    pill_btn(
                        "app-compact",
                        if prefs.compact_density == CompactDensity::Compact {
                            tr("settings.display.compact", cx)
                        } else {
                            tr("settings.display.comfortable", cx)
                        },
                        prefs.compact_density == CompactDensity::Compact,
                        t,
                    )
                    .on_click(|_, _, cx| {
                        if let Some(p) = cx.try_global::<PreferencesStore>().cloned() {
                            p.update(|d| {
                                d.ui_prefs.compact_density =
                                    if d.ui_prefs.compact_density == CompactDensity::Compact {
                                        CompactDensity::Comfortable
                                    } else {
                                        CompactDensity::Compact
                                    };
                            });
                            let ui_prefs = p.snapshot().ui_prefs;
                            ThemeState::set_prefs(ui_prefs, cx);
                            cx.refresh_windows();
                        }
                    }),
                    t,
                ))
                .child(settings_row(
                    tr("settings.display.chatDiffSplit", cx),
                    pill_btn(
                        "app-diff-split",
                        if prefs.chat_diff_split {
                            tr("settings.display.split", cx)
                        } else {
                            tr("settings.display.unified", cx)
                        },
                        prefs.chat_diff_split,
                        t,
                    )
                    .on_click(|_, _, cx| {
                        if let Some(p) = cx.try_global::<PreferencesStore>() {
                            p.update(|d| d.ui_prefs.chat_diff_split = !d.ui_prefs.chat_diff_split);
                            cx.refresh_windows();
                        }
                    }),
                    t,
                )),
        )
        .into_any_element()
}

fn apply_theme_pref(pref: ThemePreference, window: &mut Window, cx: &mut App) {
    let sem = cx
        .try_global::<ThemeState>()
        .map(|s| s.semantic)
        .unwrap_or(true);
    ThemeState::set_appearance(pref, sem, Some(window), cx);
    if let Some(p) = cx.try_global::<PreferencesStore>() {
        p.update(|d| d.theme = pref);
    }
}

/// 序列化并重新校验 `ZhuyeConfig` 为规范化 TOML 文本。
pub fn serialize_and_validate_cfg(cfg: &ZhuyeConfig) -> Result<String, String> {
    let raw = toml::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    load_from_str(&raw).map_err(|e| e.to_string())?;
    Ok(raw)
}
