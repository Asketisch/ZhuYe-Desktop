//! 设置页分区渲染（个性化 / 行为与权限 / 高级 TOML 与凭据池诊断）。

use gpui_kit::component::input::Textarea;
use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement as _, StatefulInteractiveElement as _, Styled,
    Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_config::ZhuyeConfig;
use zhuye_desktop_host::services::plugins::{
    PluginProfile, bundled_plugin_default_on, bundled_plugin_enabled_with_profile,
};

use crate::theme::tokens::{RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{badge_pill, pill_btn, tr, tr_vars};
use crate::ui::settings::sections::{SettingsSectionState, settings_card, settings_row};

/// 渲染个性化分区（Persona 开关 + 全局用户指令编辑器）。
pub fn render_personalization_section<FSave, FToggle>(
    st: &SettingsSectionState,
    t: &ZhuyeTheme,
    cx: &App,
    on_save_instructions: FSave,
    on_toggle_persona: FToggle,
) -> AnyElement
where
    FSave: Fn(&mut Window, &mut App) + 'static,
    FToggle: Fn(bool, &mut Window, &mut App) + 'static,
{
    let persona_on = st.cfg.active.persona.unwrap_or(true);
    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            settings_card(tr("settingsPage.nav.personalization", cx), t)
                .child(settings_row(
                    tr("settings.personalization.personaToggle", cx),
                    pill_btn(
                        "pers-persona-tog",
                        if persona_on {
                            tr("common.on", cx)
                        } else {
                            tr("common.off", cx)
                        },
                        persona_on,
                        t,
                    )
                    .on_click(move |_, w, cx| on_toggle_persona(!persona_on, w, cx)),
                    t,
                ))
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_3)
                        .child(tr("settings.personalization.userInstructions", cx)),
                )
                .child(Textarea::new(&st.instructions).h(px(160.0)))
                .child(
                    div().flex().justify_end().child(
                        pill_btn("pers-save-inst", tr("common.save", cx), true, t)
                            .on_click(move |_, w, cx| on_save_instructions(w, cx)),
                    ),
                ),
        )
        .into_any_element()
}

/// 渲染行为与安全分区（OS 沙箱 / 网络 / 提示词注入防护 / 输出脱敏 / 内置技能包与权限面板）。
pub fn render_behavior_section<FToggleCfg>(
    st: &SettingsSectionState,
    t: &ZhuyeTheme,
    cx: &App,
    on_update_cfg: FToggleCfg,
) -> AnyElement
where
    FToggleCfg: Fn(ZhuyeConfig, &mut Window, &mut App) + Clone + 'static,
{
    let cfg = &st.cfg;
    let os_sb = cfg.sandbox.os_level.unwrap_or(true);
    let net = cfg.sandbox.allow_network;
    let pg = cfg
        .prompt_guard
        .as_ref()
        .and_then(|p| p.enabled)
        .unwrap_or(true);
    // 未表态即开启:与运行时 `Sanitizer::from_config` 同口径(只有显式
    // `enabled = false` 才关闭),显示必须如实反映正在跑的脱敏状态。
    let san = cfg
        .sanitize
        .as_ref()
        .and_then(|s| s.enabled)
        .unwrap_or(true);
    let bundled = cfg.active.bundled_skills;
    let (c1, c2, cg, c3, c4, c5) = (
        cfg.clone(),
        cfg.clone(),
        cfg.clone(),
        cfg.clone(),
        cfg.clone(),
        cfg.clone(),
    );
    let (cb1, cb2, cbg, cb3, cb4, cb5, cb_rt) = (
        on_update_cfg.clone(),
        on_update_cfg.clone(),
        on_update_cfg.clone(),
        on_update_cfg.clone(),
        on_update_cfg.clone(),
        on_update_cfg.clone(),
        on_update_cfg,
    );

    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            settings_card(tr("settingsPage.nav.behavior", cx), t)
                .child(settings_row(
                    tr("settings.behavior.osSandbox", cx),
                    pill_btn(
                        "beh-sb",
                        if os_sb {
                            tr("common.on", cx)
                        } else {
                            tr("common.off", cx)
                        },
                        os_sb,
                        t,
                    )
                    .on_click(move |_, w, cx| {
                        let mut n = c1.clone();
                        n.sandbox.os_level = Some(!os_sb);
                        cb1(n, w, cx);
                    }),
                    t,
                ))
                .child(settings_row(
                    tr("settings.behavior.allowNetwork", cx),
                    pill_btn(
                        "beh-net",
                        if net {
                            tr("common.allow", cx)
                        } else {
                            tr("common.restrict", cx)
                        },
                        net,
                        t,
                    )
                    .on_click(move |_, w, cx| {
                        let mut n = c2.clone();
                        n.sandbox.allow_network = !net;
                        cb2(n, w, cx);
                    }),
                    t,
                ))
                .child(settings_row(
                    tr("settings.behavior.protectGit", cx),
                    render_git_protection_pills(&cg, t, cx, cbg),
                    t,
                ))
                .child(settings_row(
                    tr("settings.behavior.promptGuard", cx),
                    pill_btn(
                        "beh-pg",
                        if pg {
                            tr("common.on", cx)
                        } else {
                            tr("common.off", cx)
                        },
                        pg,
                        t,
                    )
                    .on_click(move |_, w, cx| {
                        let mut n = c3.clone();
                        n.prompt_guard.get_or_insert_with(Default::default).enabled = Some(!pg);
                        cb3(n, w, cx);
                    }),
                    t,
                ))
                .child(settings_row(
                    tr("settings.behavior.sanitizeOutput", cx),
                    pill_btn(
                        "beh-san",
                        if san {
                            tr("common.on", cx)
                        } else {
                            tr("common.off", cx)
                        },
                        san,
                        t,
                    )
                    .on_click(move |_, w, cx| {
                        let mut n = c4.clone();
                        n.sanitize.get_or_insert_with(Default::default).enabled = Some(!san);
                        cb4(n, w, cx);
                    }),
                    t,
                ))
                .child(settings_row(
                    tr("settings.behavior.bundledSkills", cx),
                    pill_btn(
                        "beh-bun",
                        if bundled {
                            tr("common.enabled", cx)
                        } else {
                            tr("common.off", cx)
                        },
                        bundled,
                        t,
                    )
                    .on_click(move |_, w, cx| {
                        let mut n = c5.clone();
                        n.active.bundled_skills = !bundled;
                        cb5(n, w, cx);
                    }),
                    t,
                )),
        )
        .child(render_runtime_gates_card(cfg, t, cx, cb_rt))
        .child(super::sections_ast::render_ast_languages_card(t, cx))
        .child(div().h(px(360.0)).child(st.permissions.clone()))
        .into_any_element()
}

fn render_git_protection_pills<FToggleCfg>(
    cfg: &ZhuyeConfig,
    t: &ZhuyeTheme,
    cx: &App,
    on_update_cfg: FToggleCfg,
) -> gpui_kit::Div
where
    FToggleCfg: Fn(ZhuyeConfig, &mut Window, &mut App) + Clone + 'static,
{
    let cur = cfg.sandbox.protect_git;
    let opts = [
        ("beh-git-auto", "sandbox.gitPolicyAuto", None),
        ("beh-git-lock", "sandbox.gitPolicyLock", Some(true)),
        ("beh-git-allow", "sandbox.gitPolicyAllow", Some(false)),
    ];
    let mut row = div().flex().items_center().gap(px(6.0));
    for (id, key, val) in opts {
        let base = cfg.clone();
        let cb = on_update_cfg.clone();
        row = row.child(
            pill_btn(id, tr(key, cx), cur == val, t).on_click(move |_, w, cx| {
                let mut n = base.clone();
                n.sandbox.protect_git = val;
                cb(n, w, cx);
            }),
        );
    }
    row
}

fn toggle_bundled_plugin(cfg: &mut ZhuyeConfig, name: &str, enable: bool) {
    let matches_name = |v: &String| v.split('@').next() == Some(name);
    if enable {
        cfg.plugins.disabled_plugins.retain(|v| !matches_name(v));
        let requires_explicit =
            !bundled_plugin_default_on(name) || cfg.plugins.profile == PluginProfile::Pure;
        if requires_explicit && !cfg.plugins.enabled_plugins.iter().any(matches_name) {
            cfg.plugins.enabled_plugins.push(name.to_string());
        }
    } else {
        cfg.plugins.enabled_plugins.retain(|v| !matches_name(v));
        if !cfg.plugins.disabled_plugins.iter().any(matches_name) {
            cfg.plugins.disabled_plugins.push(name.to_string());
        }
    }
}

fn render_max_iterations_pills<FToggleCfg>(
    cfg: &ZhuyeConfig,
    t: &ZhuyeTheme,
    cx: &App,
    on_update_cfg: FToggleCfg,
) -> gpui_kit::Div
where
    FToggleCfg: Fn(ZhuyeConfig, &mut Window, &mut App) + Clone + 'static,
{
    let cur = cfg.active.max_iterations.filter(|&v| v > 0);
    let opts: [(&'static str, Option<u32>, Option<String>); 4] = [
        (
            "beh-iter-unlim",
            None,
            Some(tr("settings.behavior.maxIterationsUnlimited", cx)),
        ),
        ("beh-iter-64", Some(64), None),
        ("beh-iter-100", Some(100), None),
        ("beh-iter-200", Some(200), None),
    ];
    let is_custom = cur.is_some_and(|v| !matches!(v, 64 | 100 | 200));
    let mut row = div().flex().items_center().gap(px(6.0));
    for (id, val, label_override) in opts {
        let base = cfg.clone();
        let cb = on_update_cfg.clone();
        let label = label_override.unwrap_or_else(|| val.unwrap_or(0).to_string());
        row = row.child(
            pill_btn(id, label, cur == val, t).on_click(move |_, w, cx| {
                let mut n = base.clone();
                n.active.max_iterations = val;
                cb(n, w, cx);
            }),
        );
    }
    if is_custom && let Some(v) = cur {
        row = row.child(badge_pill(v.to_string(), t.accent_bg, t.accent, t));
    }
    row
}

fn render_runtime_gates_card<FToggleCfg>(
    cfg: &ZhuyeConfig,
    t: &ZhuyeTheme,
    cx: &App,
    on_update_cfg: FToggleCfg,
) -> impl IntoElement
where
    FToggleCfg: Fn(ZhuyeConfig, &mut Window, &mut App) + Clone + 'static,
{
    let tool_defer = bundled_plugin_enabled_with_profile(
        "tool-defer",
        cfg.plugins.profile,
        &cfg.plugins.enabled_plugins,
        &cfg.plugins.disabled_plugins,
    );
    let rbe = cfg
        .hooks
        .read_before_edit
        .as_ref()
        .and_then(|r| r.enabled)
        .unwrap_or(true);
    let cw = cfg
        .cache_warming
        .as_ref()
        .and_then(|c| c.enabled)
        .unwrap_or(false);
    let tr_persist = cfg
        .tool_results
        .as_ref()
        .and_then(|r| r.persist)
        .unwrap_or(true);
    let tos_avoid = cfg.model_discovery.as_ref().is_some_and(|m| m.tos_avoid);
    let on_off = |on: bool, cx: &App| {
        if on {
            tr("common.on", cx)
        } else {
            tr("common.off", cx)
        }
    };
    type GateMut = fn(&mut ZhuyeConfig, bool);
    let gates: [(&'static str, &'static str, bool, GateMut); 5] = [
        (
            "beh-defer",
            "settings.behavior.toolDefer",
            tool_defer,
            |n, v| {
                toggle_bundled_plugin(n, "tool-defer", v);
            },
        ),
        (
            "beh-rbe",
            "settings.behavior.readBeforeEdit",
            rbe,
            |n, v| {
                n.hooks
                    .read_before_edit
                    .get_or_insert_with(Default::default)
                    .enabled = Some(v);
            },
        ),
        ("beh-cw", "settings.behavior.cacheWarming", cw, |n, v| {
            n.cache_warming.get_or_insert_with(Default::default).enabled = Some(v);
        }),
        (
            "beh-trp",
            "settings.behavior.toolResultsPersist",
            tr_persist,
            |n, v| {
                n.tool_results.get_or_insert_with(Default::default).persist = Some(v);
            },
        ),
        (
            "beh-tos",
            "settings.behavior.tosAvoid",
            tos_avoid,
            |n, v| {
                zhuye_desktop_host::services::models::editor::set_model_discovery_tos_avoid(n, v);
            },
        ),
    ];

    let mut out = settings_card(tr("settings.behavior.runtimeCard", cx), t);
    out = out.child(settings_row(
        tr("settings.behavior.maxIterations", cx),
        render_max_iterations_pills(cfg, t, cx, on_update_cfg.clone()),
        t,
    ));
    for (id, key, active, mutate) in gates {
        let base = cfg.clone();
        let cb = on_update_cfg.clone();
        out = out.child(settings_row(
            tr(key, cx),
            pill_btn(id, on_off(active, cx), active, t).on_click(move |_, w, cx| {
                let mut n = base.clone();
                mutate(&mut n, !active);
                cb(n, w, cx);
            }),
            t,
        ));
    }
    out
}

/// 渲染高级分区（原始 `config.toml` 编辑器与凭据池健康诊断）。
pub fn render_advanced_section<FSaveToml, FReloadToml>(
    st: &SettingsSectionState,
    t: &ZhuyeTheme,
    cx: &App,
    on_save_toml: FSaveToml,
    on_reload_toml: FReloadToml,
) -> AnyElement
where
    FSaveToml: Fn(&mut Window, &mut App) + 'static,
    FReloadToml: Fn(&mut Window, &mut App) + 'static,
{
    let cfg_path = st
        .cfg_info
        .as_ref()
        .and_then(|i| i.path.clone())
        .unwrap_or_else(|| "~/.zhuye/config.toml".into());

    let param_rows = [
        ("[active]", tr("advanced.param.active", cx)),
        ("[[model_group]]", tr("advanced.param.modelGroup", cx)),
        ("[sandbox]", tr("advanced.param.sandbox", cx)),
        ("[permissions]", tr("advanced.param.permissions", cx)),
        ("[mcp_servers]", tr("advanced.param.mcp", cx)),
        ("[memory]", tr("advanced.param.memory", cx)),
        ("[hooks]", tr("advanced.param.hooks", cx)),
    ];

    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            settings_card("config.toml", t)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_3)
                                .child(cfg_path),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    pill_btn("adv-reload", tr("common.refresh", cx), false, t)
                                        .on_click(move |_, w, cx| on_reload_toml(w, cx)),
                                )
                                .child(
                                    pill_btn("adv-save", tr("common.save", cx), true, t)
                                        .on_click(move |_, w, cx| on_save_toml(w, cx)),
                                ),
                        ),
                )
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_4)
                        .child(tr("advanced.param.tomlHint", cx)),
                )
                .child(div().h(px(300.0)).child(st.raw_toml_editor.clone())),
        )
        .child(settings_card(tr("advanced.param.title", cx), t).children(
            param_rows.into_iter().map(|(section_name, desc)| {
                div()
                    .p(px(8.0))
                    .rounded(px(RADIUS_SM))
                    .bg(t.bg_2)
                    .border_1()
                    .border_color(t.line)
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(t.accent)
                            .child(section_name),
                    )
                    .child(div().text_size(px(t.fs_xs)).text_color(t.fg_2).child(desc))
            }),
        ))
        .when(!st.pool_status.is_empty(), |el| {
            el.child(
                settings_card(tr("settings.advanced.poolDiagnostics", cx), t)
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_4)
                            .child(tr("advanced.param.poolDesc", cx)),
                    )
                    .children(st.pool_status.iter().map(|p| {
                        let all_ok = p.healthy >= p.total && p.total > 0;
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(px(t.fs_xs))
                            .child(
                                div()
                                    .text_color(t.fg_2)
                                    .child(format!("{} ({})", p.group, p.endpoint)),
                            )
                            .child(badge_pill(
                                tr_vars(
                                    "settings.advanced.healthyCount",
                                    &[
                                        ("healthy", &p.healthy.to_string()),
                                        ("total", &p.total.to_string()),
                                    ],
                                    cx,
                                ),
                                if all_ok { t.ok_bg } else { t.warn_bg },
                                if all_ok { t.ok } else { t.warn },
                                t,
                            ))
                    })),
            )
        })
        .into_any_element()
}
