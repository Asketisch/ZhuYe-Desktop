//! 模型设置「智能路由」详情面板（`model-routing` / `smart-switch` / `[routing.main]`）。

use std::collections::HashSet;

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::{
    Context, Entity, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::models::CircuitBreakerInfo;
use zhuye_desktop_host::services::models::editor::{
    parsed_model_routing_cfg, set_bundled_plugin_flag, set_routing_intent_routing,
    set_routing_strategy,
};
use zhuye_desktop_host::services::plugins::bundled_plugin_enabled_with_profile;

use crate::app::HostRuntime;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{badge_pill, pill_btn, tr};
use crate::ui::settings::groups_section::GroupsSectionView;
use crate::ui::settings::sections::{settings_card, settings_row};

pub use crate::ui::settings::routing_state::RoutingPanelInputs;

/// 渲染「智能路由」右侧完整配置工作台。
pub fn render_routing_panel(
    view: &GroupsSectionView,
    t: &ZhuyeTheme,
    cx: &mut Context<GroupsSectionView>,
) -> impl IntoElement {
    let mr_enabled = bundled_plugin_enabled_with_profile(
        "model-routing",
        view.cfg.plugins.profile,
        &view.cfg.plugins.enabled_plugins,
        &view.cfg.plugins.disabled_plugins,
    );
    let ss_enabled = bundled_plugin_enabled_with_profile(
        "smart-switch",
        view.cfg.plugins.profile,
        &view.cfg.plugins.enabled_plugins,
        &view.cfg.plugins.disabled_plugins,
    );
    let mr = parsed_model_routing_cfg(&view.cfg);
    let available_specs = collect_configured_specs(&view.cfg, &view.catalog);
    let strategy = view
        .cfg
        .routing
        .as_ref()
        .map(|r| r.strategy)
        .unwrap_or_default();
    let intent_routing = view.cfg.routing.as_ref().is_some_and(|r| r.intent_routing);
    let circuit_breakers: Vec<CircuitBreakerInfo> = cx
        .try_global::<HostRuntime>()
        .map(|h| services::models::list_circuit_breakers(&h.agent))
        .unwrap_or_default();

    div()
        .id("grp-routing-scroll")
        .size_full()
        .overflow_y_scrollbar()
        .p(px(20.0))
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(t.fs_xl))
                        .font_weight(FontWeight::BOLD)
                        .text_color(t.fg)
                        .child(tr("settings.routing.nav", cx)),
                )
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_3)
                        .child(tr("settings.routing.subtitle", cx)),
                ),
        )
        .when_some(view.error.as_ref(), |el, err| {
            el.child(status_banner(err, true, t))
        })
        .when_some(view.notice.as_ref(), |el, msg| {
            el.child(status_banner(msg, false, t))
        })
        .child(
            settings_card(tr("settings.routing.pluginsCard", cx), t)
                .child(settings_row(
                    tr("settings.routing.modelRoutingOn", cx),
                    Switch::new("rt-sw-mr")
                        .checked(mr_enabled)
                        .on_change(cx.listener(move |this, next, _, cx| {
                            set_bundled_plugin_flag(&mut this.cfg, "model-routing", *next);
                            this.persist_all(false, cx);
                        })),
                    t,
                ))
                .child(settings_row(
                    tr("settings.routing.smartSwitchOn", cx),
                    Switch::new("rt-sw-ss")
                        .checked(ss_enabled)
                        .on_change(cx.listener(move |this, next, _, cx| {
                            set_bundled_plugin_flag(&mut this.cfg, "smart-switch", *next);
                            this.persist_all(false, cx);
                        })),
                    t,
                )),
        )
        .child(
            settings_card(tr("settings.routing.tiersCard", cx), t)
                .child(settings_row(
                    tr("settings.routing.strategy", cx),
                    div().flex().flex_wrap().gap(px(4.0)).children(
                        [
                            (zhuye_llm::RoutingStrategy::Sticky, "Sticky", "rt-st-sticky"),
                            (zhuye_llm::RoutingStrategy::Rotate, "Rotate", "rt-st-rotate"),
                            (zhuye_llm::RoutingStrategy::Usage, "Usage", "rt-st-usage"),
                            (
                                zhuye_llm::RoutingStrategy::ExpiryFirst,
                                "ExpiryFirst",
                                "rt-st-exp",
                            ),
                        ]
                        .into_iter()
                        .map(|(st, label, id)| {
                            pill_btn(id, label, strategy == st, t).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    set_routing_strategy(&mut this.cfg, st);
                                    this.persist_all(false, cx);
                                },
                            ))
                        }),
                    ),
                    t,
                ))
                .child(settings_row(
                    tr("settings.routing.intentRouting", cx),
                    Switch::new("rt-sw-intent")
                        .checked(intent_routing)
                        .on_change(cx.listener(move |this, next, _, cx| {
                            set_routing_intent_routing(&mut this.cfg, *next);
                            this.persist_all(false, cx);
                        })),
                    t,
                ))
                .child(settings_row(
                    tr("settings.routing.autoTier", cx),
                    Switch::new("rt-sw-autotier")
                        .checked(mr.auto_tier.unwrap_or(true))
                        .on_change(cx.listener(move |this, next, _, cx| {
                            this.toggle_mr_bool("auto_tier", *next, cx);
                        })),
                    t,
                ))
                .child(settings_row(
                    tr("settings.routing.quotaTracking", cx),
                    Switch::new("rt-sw-qt")
                        .checked(mr.quota_tracking)
                        .on_change(cx.listener(move |this, next, _, cx| {
                            this.toggle_mr_bool("quota_tracking", *next, cx);
                        })),
                    t,
                ))
                .child(settings_row(
                    tr("settings.routing.modelsDevRefresh", cx),
                    Switch::new("rt-sw-mdev")
                        .checked(mr.models_dev_refresh)
                        .on_change(cx.listener(move |this, next, _, cx| {
                            this.toggle_mr_bool("models_dev_refresh", *next, cx);
                        })),
                    t,
                ))
                .child(input_row(
                    tr("settings.routing.hysteresis", cx),
                    &view.routing_inputs.in_hysteresis,
                    px(120.0),
                    t,
                ))
                .child(input_row(
                    tr("settings.routing.tierCheap", cx),
                    &view.routing_inputs.in_tier_cheap,
                    px(260.0),
                    t,
                ))
                .child(input_row(
                    tr("settings.routing.tierStandard", cx),
                    &view.routing_inputs.in_tier_standard,
                    px(260.0),
                    t,
                ))
                .child(input_row(
                    tr("settings.routing.tierFlagship", cx),
                    &view.routing_inputs.in_tier_flagship,
                    px(260.0),
                    t,
                )),
        )
        .child(
            settings_card(tr("settings.routing.complexityCard", cx), t)
                .child(input_row(
                    "low",
                    &view.routing_inputs.in_eff_low,
                    px(260.0),
                    t,
                ))
                .child(input_row(
                    "medium",
                    &view.routing_inputs.in_eff_medium,
                    px(260.0),
                    t,
                ))
                .child(input_row(
                    "high",
                    &view.routing_inputs.in_eff_high,
                    px(260.0),
                    t,
                ))
                .child(input_row(
                    "xhigh",
                    &view.routing_inputs.in_eff_xhigh,
                    px(260.0),
                    t,
                ))
                .child(input_row(
                    "max",
                    &view.routing_inputs.in_eff_max,
                    px(260.0),
                    t,
                ))
                .child(input_row(
                    "ultra",
                    &view.routing_inputs.in_eff_ultra,
                    px(260.0),
                    t,
                ))
                .child(input_row(
                    tr("settings.routing.maxAttempts", cx),
                    &view.routing_inputs.in_max_attempts,
                    px(120.0),
                    t,
                ))
                .child(input_row(
                    tr("settings.routing.fallbacks", cx),
                    &view.routing_inputs.in_fallbacks,
                    px(320.0),
                    t,
                ))
                .when(!available_specs.is_empty(), |card| {
                    card.child(
                        div().flex().flex_wrap().gap(px(6.0)).children(
                            available_specs
                                .into_iter()
                                .take(6)
                                .map(|spec| badge_pill(&spec, t.surface_2, t.fg_3, t)),
                        ),
                    )
                }),
        )
        .child(
            settings_card(tr("settings.routing.circuitTitle", cx), t).child(
                if circuit_breakers.is_empty() {
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_4)
                        .child(tr("settings.routing.circuitEmpty", cx))
                        .into_any_element()
                } else {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .children(circuit_breakers.into_iter().enumerate().map(|(i, cb)| {
                            let pname = cb.provider.clone();
                            let (bg, fg) = match cb.state.as_str() {
                                "open" => (t.danger_bg, t.danger),
                                "half_open" => (t.warn_bg, t.warn),
                                _ => (t.ok_bg, t.ok),
                            };
                            div()
                                .px(px(10.0))
                                .py(px(6.0))
                                .rounded(px(RADIUS_SM))
                                .bg(t.bg_2)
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
                                                .text_size(px(t.fs_xs))
                                                .text_color(t.fg)
                                                .child(cb.provider),
                                        )
                                        .child(badge_pill(&cb.state, bg, fg, t))
                                        .when(cb.consecutive_failures > 0, |row| {
                                            row.child(badge_pill(
                                                format!("fail={}", cb.consecutive_failures),
                                                t.surface_2,
                                                t.fg_3,
                                                t,
                                            ))
                                        }),
                                )
                                .when(cb.state != "closed", |row| {
                                    row.child(
                                        pill_btn(
                                            format!("rt-cb-reset-{i}"),
                                            tr("settings.routing.circuitReset", cx),
                                            false,
                                            t,
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                if let Some(host) = cx.try_global::<HostRuntime>() {
                                                    services::models::reset_circuit_breaker(
                                                        &host.agent,
                                                        &pname,
                                                    );
                                                    this.notice =
                                                        Some(tr("settings.routing.savedToast", cx));
                                                    cx.notify();
                                                }
                                            }),
                                        ),
                                    )
                                })
                        }))
                        .into_any_element()
                },
            ),
        )
        .child(
            div().flex().justify_end().child(
                Button::new("rt-save-btn")
                    .primary()
                    .small()
                    .label(tr("settings.routing.save", cx))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.commit_routing_policy(cx);
                    })),
            ),
        )
}

fn input_row(
    label: impl Into<String>,
    ent: &Entity<InputState>,
    w: gpui_kit::Pixels,
    t: &ZhuyeTheme,
) -> impl IntoElement {
    settings_row(label, div().w(w).child(Input::new(ent)), t)
}

fn status_banner(msg: &str, is_err: bool, t: &ZhuyeTheme) -> impl IntoElement {
    div()
        .px(px(12.0))
        .py(px(8.0))
        .rounded(px(RADIUS_MD))
        .bg(if is_err { t.danger_bg } else { t.accent_soft })
        .text_size(px(t.fs_xs))
        .text_color(if is_err { t.danger } else { t.accent })
        .child(msg.to_string())
}

fn collect_configured_specs(
    cfg: &zhuye_config::ZhuyeConfig,
    catalog: &zhuye_desktop_host::services::models::ModelProvidersUiCatalog,
) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for g in &cfg.model_group {
        if let Some(meta) = catalog.providers.get(&g.id) {
            for m in meta.models.iter().filter(|m| m.enabled) {
                let s = format!("{}/{}", g.id, m.id);
                if seen.insert(s.clone()) {
                    out.push(s);
                }
            }
        }
        if let Some(m) = g.model.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
            let s = format!("{}/{m}", g.id);
            if seen.insert(s.clone()) {
                out.push(s);
            }
        }
    }
    out
}
