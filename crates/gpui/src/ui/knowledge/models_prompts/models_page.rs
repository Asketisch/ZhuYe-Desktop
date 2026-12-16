//! 模型概览、模型组快速切换、单模型能力标签与 Reasoning Effort 选择页。

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::AgentStatus;
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::effort::EffortCapability;
use zhuye_desktop_host::services::models::{ModelAbilitiesResult, lookup_model_abilities};

use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::stores::types::ToastKind;
use crate::theme::tokens::{RADIUS_LG, RADIUS_MD};
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::primitives::{badge_pill, pill_btn, theme, tr, tr_vars};

#[derive(Clone)]
struct GroupSummary {
    id: String,
    label: String,
    endpoint: String,
    model: String,
    cred_count: usize,
    is_default: bool,
}

/// Models 总览页面实体。
pub struct ModelsPageView {
    status: Option<AgentStatus>,
    abilities: Option<ModelAbilitiesResult>,
    groups: Vec<GroupSummary>,
    effort: Option<EffortCapability>,
    switching: Option<String>,
    loaded: bool,
}

impl ModelsPageView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let nav = NavController::entity(cx);
        let mut last_model_rev = nav.read(cx).model_config_rev;
        cx.observe(&nav, move |this, nav_ent, cx| {
            let rev = nav_ent.read(cx).model_config_rev;
            if rev != last_model_rev {
                last_model_rev = rev;
                this.refresh(cx);
            }
        })
        .detach();
        Self {
            status: None,
            abilities: None,
            groups: Vec::new(),
            effort: None,
            switching: None,
            loaded: false,
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.loaded = true;
        let st = services::config::agent_status(&host.agent);
        let eff = services::effort::effort_capability(&host.agent);
        let bare = st
            .model
            .split('/')
            .next_back()
            .unwrap_or(&st.model)
            .to_string();
        let ab = if !bare.is_empty() && st.has_model {
            lookup_model_abilities(&bare).ok()
        } else {
            None
        };
        let cfg = host.agent.cfg_snapshot();
        let active_grp = cfg.active.group.as_deref().unwrap_or("");
        self.groups = cfg
            .model_group
            .iter()
            .map(|g| GroupSummary {
                id: g.id.clone(),
                label: g.display_label().to_string(),
                endpoint: g.endpoint.clone(),
                model: g.model.clone().unwrap_or_default(),
                cred_count: g.credentials.len(),
                is_default: g.id == active_grp,
            })
            .collect();
        self.status = Some(st);
        self.abilities = ab;
        self.effort = Some(eff);
        cx.notify();
    }

    fn switch_group(&mut self, group_id: String, model: String, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.switching = Some(group_id.clone());
        cx.notify();
        let saved_new_prompt = cx
            .try_global::<crate::stores::PreferencesStore>()
            .and_then(|prefs| crate::stores::policy::read_prompt_selection(prefs, None));
        cx.spawn(async move |weak, cx| {
            let m = if model.trim().is_empty() {
                "default".to_string()
            } else {
                model
            };
            let res = host
                .spawn_agent(|agent| async move {
                    if let Some(sel) = saved_new_prompt.as_ref() {
                        services::prompts::sync_unbound_prompt_selection(&agent, sel);
                    }
                    services::config::set_model(&agent, group_id, m, None).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.switching = None;
                if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                    h.0.update(cx, |s, cx| {
                        s.refresh_goal_from_host(&host.agent, cx);
                        if let Ok(Err(e)) = res {
                            s.push_toast(ToastKind::Error, e.msg, cx);
                        }
                    });
                }
                this.refresh(cx);
                NavController::notify_model_config_changed(cx);
            });
        })
        .detach();
    }

    fn pick_effort(&mut self, level: String, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let _ = host
                .spawn_agent(
                    |agent| async move { services::effort::set_effort(&agent, &level).await },
                )
                .await;
            let _ = weak.update(cx, |this, cx| this.refresh(cx));
        })
        .detach();
    }
}

impl Render for ModelsPageView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.loaded {
            self.refresh(cx);
        }
        let t = theme(cx);
        let st = self.status.as_ref();
        let has_model = st.is_some_and(|s| s.has_model);
        let model_name = st.map(|s| s.model.clone()).unwrap_or_default();
        let ws = st.map(|s| s.workspace.clone()).unwrap_or_default();
        let eff = self.effort.as_ref();
        let effort_opts = eff
            .map(|e| e.supported.clone())
            .unwrap_or_else(|| vec!["low".into(), "medium".into(), "high".into()]);
        let cur_effort = eff
            .map(|e| e.requested.clone())
            .unwrap_or_else(|| "low".into());

        div()
            .id("zhuye-models-page")
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg)
            .child(
                div()
                    .h(px(44.0))
                    .px(px(18.0))
                    .border_b_1()
                    .border_color(t.line)
                    .bg(t.surface)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                pill_btn("models-back", tr("settingsPage.back", cx), false, &t)
                                    .on_click(|_, _, cx| NavController::go_chat(cx)),
                            )
                            .child(
                                div()
                                    .text_size(px(t.fs_md))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(tr("models.title", cx)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                pill_btn("models-cfg", tr("palette.item.goSettings", cx), true, &t)
                                    .on_click(|_, _, cx| {
                                        NavController::open_settings_tab("groups", cx);
                                    }),
                            )
                            .child(
                                pill_btn("models-ref", tr("common.refresh", cx), false, &t)
                                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                            ),
                    ),
            )
            .child(
                div()
                    .id("models-scroll")
                    .flex_1()
                    .overflow_y_scrollbar()
                    .p(px(20.0))
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .child(
                        div()
                            .p(px(16.0))
                            .rounded(px(RADIUS_LG))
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
                                            .text_size(px(t.fs_md))
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(t.fg)
                                            .child(if has_model {
                                                model_name
                                            } else {
                                                tr("models.noGroup", cx)
                                            }),
                                    )
                                    .child(badge_pill(
                                        if has_model {
                                            tr("about.ready", cx)
                                        } else {
                                            tr("common.unconfigured", cx)
                                        },
                                        if has_model { t.ok_bg } else { t.warn_bg },
                                        if has_model { t.ok } else { t.warn },
                                        &t,
                                    )),
                            )
                            .when_some(self.abilities.as_ref(), |el, ab| {
                                el.child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .gap(px(6.0))
                                        .when_some(ab.context_window, |r, ctx| {
                                            r.child(badge_pill(
                                                tr_vars(
                                                    "models.ctxK",
                                                    &[("k", (ctx / 1000).to_string())],
                                                    cx,
                                                ),
                                                t.surface_2,
                                                t.fg_2,
                                                &t,
                                            ))
                                        })
                                        .when_some(ab.max_output_tokens, |r, out| {
                                            r.child(badge_pill(
                                                tr_vars(
                                                    "models.outK",
                                                    &[("k", (out / 1000).to_string())],
                                                    cx,
                                                ),
                                                t.surface_2,
                                                t.fg_2,
                                                &t,
                                            ))
                                        })
                                        .when(ab.supports_vision == Some(true), |r| {
                                            r.child(badge_pill(
                                                tr("common.visionTag", cx),
                                                t.ok_bg,
                                                t.ok,
                                                &t,
                                            ))
                                        })
                                        .when(ab.supports_reasoning == Some(true), |r| {
                                            r.child(badge_pill(
                                                tr("models.reasoning", cx),
                                                t.accent_bg,
                                                t.accent,
                                                &t,
                                            ))
                                        }),
                                )
                            })
                            .when(!ws.is_empty(), |el| {
                                el.child(div().text_size(px(t.fs_xs)).text_color(t.fg_4).child(ws))
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(t.fs_sm))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(t.fg_2)
                            .child(tr("models.groups", cx)),
                    )
                    .children(self.groups.iter().map(|g| {
                        let gid = g.id.clone();
                        let gm = g.model.clone();
                        let is_def = g.is_default;
                        let busy = self.switching.as_deref() == Some(&g.id);
                        div()
                            .p(px(12.0))
                            .rounded(px(RADIUS_MD))
                            .bg(t.surface)
                            .border_1()
                            .border_color(if is_def { t.accent_line } else { t.line })
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .text_size(px(t.fs_sm))
                                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                                    .text_color(t.fg)
                                                    .child(g.label.clone()),
                                            )
                                            .child(badge_pill(&g.endpoint, t.surface_2, t.fg_2, &t))
                                            .when(is_def, |r| {
                                                r.child(badge_pill(
                                                    tr("models.groupIsDefault", cx),
                                                    t.ok_bg,
                                                    t.ok,
                                                    &t,
                                                ))
                                            }),
                                    )
                                    .child(div().text_size(px(t.fs_xs)).text_color(t.fg_4).child(
                                        format!(
                                            "{} · {}",
                                            g.model,
                                            tr_vars(
                                                "models.groupCredentials",
                                                &[("count", g.cred_count.max(1).to_string())],
                                                cx,
                                            ),
                                        ),
                                    )),
                            )
                            .child(
                                pill_btn(
                                    gpui_kit::SharedString::from(format!("mg-sw-{}", g.id)),
                                    if busy {
                                        tr("models.switching", cx)
                                    } else if is_def {
                                        tr("models.groupIsDefault", cx)
                                    } else {
                                        tr("models.groupSetDefault", cx)
                                    },
                                    !is_def,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        if !busy && !is_def {
                                            this.switch_group(gid.clone(), gm.clone(), cx);
                                        }
                                    },
                                )),
                            )
                    }))
                    .child(
                        div()
                            .p(px(14.0))
                            .rounded(px(RADIUS_MD))
                            .bg(t.surface)
                            .border_1()
                            .border_color(t.line)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(t.fs_sm))
                                    .text_color(t.fg_2)
                                    .child(tr("models.effort", cx)),
                            )
                            .child(div().flex().items_center().gap(px(4.0)).children(
                                effort_opts.into_iter().map(|lvl| {
                                    let active = lvl == cur_effort;
                                    let lv_c = lvl.clone();
                                    pill_btn(
                                        gpui_kit::SharedString::from(format!("eff-pg-{lvl}")),
                                        lvl,
                                        active,
                                        &t,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.pick_effort(lv_c.clone(), cx);
                                        },
                                    ))
                                }),
                            )),
                    )
                    .child(
                        div().flex().justify_end().child(
                            pill_btn(
                                "models-open-settings",
                                tr("settingsPage.nav.models", cx),
                                false,
                                &t,
                            )
                            .on_click(|_, _, cx| NavController::navigate(NavRoute::Settings, cx)),
                        ),
                    ),
            )
    }
}
