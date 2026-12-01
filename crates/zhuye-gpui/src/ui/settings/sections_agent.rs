//! 设置页分区渲染（个性化 / 行为与权限 / 高级 TOML 与凭据池诊断）。

use gpui_kit::component::input::Textarea;
use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement as _, StatefulInteractiveElement as _, Styled,
    Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_config::ZhuyeConfig;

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
    let san = cfg
        .sanitize
        .as_ref()
        .and_then(|s| s.enabled)
        .unwrap_or(false);
    let bundled = cfg.active.bundled_skills;
    let (c1, c2, c3, c4, c5) = (
        cfg.clone(),
        cfg.clone(),
        cfg.clone(),
        cfg.clone(),
        cfg.clone(),
    );
    let (cb1, cb2, cb3, cb4, cb5) = (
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
        .child(div().h(px(360.0)).child(st.permissions.clone()))
        .into_any_element()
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
