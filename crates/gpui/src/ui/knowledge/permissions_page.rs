//! 权限规则管理、Prompt Guard 拦截统计与 Cargo Audit 工作区安全扫描视图。

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::maintenance::SecurityScanResult;
use zhuye_desktop_host::services::permissions::{
    PermissionRuleInfo, PermissionRuleInput, RuleScope,
};

use crate::app::HostRuntime;
use crate::i18n::I18nState;
use crate::stores::AgentStoreHandle;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM};
use crate::ui::nav::NavController;
use crate::ui::primitives::{badge_pill, pill_btn, theme, tr, tr_vars};

/// Permissions + Security + GuardStats 实体（兼容独立路由与内嵌设置视图）。
pub struct PermissionsPageView {
    embedded: bool,
    rules: Vec<PermissionRuleInfo>,
    in_tool: Entity<InputState>,
    in_pattern: Entity<InputState>,
    in_tool_glob: Entity<InputState>,
    in_resource_glob: Entity<InputState>,
    action: &'static str,
    scan_result: Option<SecurityScanResult>,
    scanning: bool,
    loaded: bool,
    error: Option<String>,
}

impl PermissionsPageView {
    pub fn new(embedded: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ph_tool = tr("permissions.phTool", cx);
        let ph_pattern = tr("permissions.phPattern", cx);
        let ph_tglob = tr("permissions.phToolGlob", cx);
        let ph_rglob = tr("permissions.phResourceGlob", cx);
        let in_tool = cx.new(|cx| InputState::new(window, cx).placeholder(ph_tool));
        let in_pattern = cx.new(|cx| InputState::new(window, cx).placeholder(ph_pattern));
        let in_tool_glob = cx.new(|cx| InputState::new(window, cx).placeholder(ph_tglob));
        let in_resource_glob = cx.new(|cx| InputState::new(window, cx).placeholder(ph_rglob));
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let ph_tool = tr("permissions.phTool", cx);
            let ph_pattern = tr("permissions.phPattern", cx);
            let ph_tglob = tr("permissions.phToolGlob", cx);
            let ph_rglob = tr("permissions.phResourceGlob", cx);
            this.in_tool
                .update(cx, |st, cx| st.set_placeholder(ph_tool, window, cx));
            this.in_pattern
                .update(cx, |st, cx| st.set_placeholder(ph_pattern, window, cx));
            this.in_tool_glob
                .update(cx, |st, cx| st.set_placeholder(ph_tglob, window, cx));
            this.in_resource_glob
                .update(cx, |st, cx| st.set_placeholder(ph_rglob, window, cx));
            cx.notify();
        })
        .detach();
        Self {
            embedded,
            rules: Vec::new(),
            in_tool,
            in_pattern,
            in_tool_glob,
            in_resource_glob,
            action: "allow",
            scan_result: None,
            scanning: false,
            loaded: false,
            error: None,
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let a1 = host.agent.clone();
            let a2 = host.agent.clone();
            let r = host
                .spawn(async move { services::permissions::list_permission_rules(&a1).await })
                .await;
            let _ = host
                .spawn(async move { services::skills::query_guard_stats(&a2).await })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.loaded = true;
                if let Ok(Ok(list)) = r {
                    this.rules = list;
                    this.error = None;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn add_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tool = self.in_tool.read(cx).value().trim().to_string();
        if tool.is_empty() {
            return;
        }
        let pat = self.in_pattern.read(cx).value().trim().to_string();
        let tglob = self.in_tool_glob.read(cx).value().trim().to_string();
        let rglob = self.in_resource_glob.read(cx).value().trim().to_string();
        let input = PermissionRuleInput {
            tool,
            action: self.action.to_string(),
            tool_glob: (!tglob.is_empty()).then_some(tglob),
            shell_pattern: (!pat.is_empty()).then_some(pat),
            resource_glob: (!rglob.is_empty()).then_some(rglob),
        };
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.in_tool.update(cx, |i, cx| i.set_value("", window, cx));
        self.in_pattern
            .update(cx, |i, cx| i.set_value("", window, cx));
        self.in_tool_glob
            .update(cx, |i, cx| i.set_value("", window, cx));
        self.in_resource_glob
            .update(cx, |i, cx| i.set_value("", window, cx));
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn(async move { services::permissions::add_permission_rule(input).await })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Ok(Err(e)) = res {
                    this.error = Some(e.msg);
                } else {
                    this.refresh(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn run_audit(&mut self, cx: &mut Context<Self>) {
        if self.scanning {
            return;
        }
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.scanning = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::maintenance::run_security_scan(&agent).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.scanning = false;
                match res {
                    Ok(Ok(report)) => this.scan_result = Some(report),
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for PermissionsPageView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.loaded {
            self.loaded = true;
            self.refresh(cx);
        }
        let t = theme(cx);
        let guard = cx
            .try_global::<AgentStoreHandle>()
            .and_then(|h| h.0.read(cx).state().guard_stats().cloned());

        div()
            .id("zhuye-permissions-page")
            .size_full()
            .flex()
            .flex_col()
            .bg(if self.embedded {
                t.bg.opacity(0.0)
            } else {
                t.bg
            })
            .when(!self.embedded, |el| {
                el.child(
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
                                    pill_btn("perm-back", tr("settingsPage.back", cx), false, &t)
                                        .on_click(|_, _, cx| NavController::go_chat(cx)),
                                )
                                .child(
                                    div()
                                        .text_size(px(t.fs_md))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(t.fg)
                                        .child(tr("nav.permissions", cx)),
                                ),
                        )
                        .child(
                            pill_btn("perm-ref", tr("common.refresh", cx), false, &t)
                                .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                        ),
                )
            })
            .child(
                div()
                    .id("perm-scroll")
                    .flex_1()
                    .overflow_y_scrollbar()
                    .p(px(if self.embedded { 4.0 } else { 18.0 }))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .when_some(self.error.clone(), |el, e| {
                        el.child(
                            div()
                                .p(px(8.0))
                                .rounded(px(RADIUS_SM))
                                .bg(t.danger_bg)
                                .text_size(px(t.fs_xs))
                                .text_color(t.danger)
                                .child(e),
                        )
                    })
                    .child(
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
                                    .text_size(px(t.fs_sm))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(tr("permissions.addRuleTitle", cx)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(div().flex_1().child(Input::new(&self.in_tool)))
                                    .children(["allow", "ask", "deny"].into_iter().map(|act| {
                                        pill_btn(
                                            format!("perm-act-{act}"),
                                            act,
                                            self.action == act,
                                            &t,
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.action = act;
                                                cx.notify();
                                            }),
                                        )
                                    })),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(div().flex_1().child(Input::new(&self.in_pattern)))
                                    .child(div().flex_1().child(Input::new(&self.in_tool_glob)))
                                    .child(div().flex_1().child(Input::new(&self.in_resource_glob)))
                                    .child(
                                        pill_btn(
                                            "perm-add-btn",
                                            tr("permissions.addRuleBtn", cx),
                                            true,
                                            &t,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, window, cx| {
                                                this.add_rule(window, cx);
                                            }),
                                        ),
                                    ),
                            ),
                    )
                    .children(self.rules.iter().map(|r| {
                        let scope_str = match r.scope {
                            RuleScope::Config => "config",
                            RuleScope::Project => "project",
                            RuleScope::User => "user",
                        };
                        let (abg, afg) = match r.action.as_str() {
                            "allow" => (t.ok_bg, t.ok),
                            "deny" => (t.danger_bg, t.danger),
                            _ => (t.warn_bg, t.warn),
                        };
                        div()
                            .p(px(8.0))
                            .rounded(px(RADIUS_SM))
                            .bg(t.surface)
                            .border_1()
                            .border_color(t.line)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(badge_pill(&r.action, abg, afg, &t))
                                    .child(badge_pill(scope_str, t.surface_2, t.fg_3, &t))
                                    .child(
                                        div()
                                            .text_size(px(t.fs_sm))
                                            .text_color(t.fg)
                                            .child(r.tool.clone()),
                                    ),
                            )
                            .when_some(
                                r.shell_pattern
                                    .clone()
                                    .or_else(|| r.tool_glob.clone())
                                    .or_else(|| r.resource_glob.clone()),
                                |row, pat| {
                                    let detail = if let Some(rg) = &r.resource_glob {
                                        if pat != *rg {
                                            format!("{pat} · res:{rg}")
                                        } else {
                                            format!("res:{rg}")
                                        }
                                    } else {
                                        pat
                                    };
                                    row.child(
                                        div()
                                            .text_size(px(t.fs_xs))
                                            .text_color(t.fg_4)
                                            .child(detail),
                                    )
                                },
                            )
                    }))
                    .when_some(guard, |el, gs| {
                        el.child(
                            div()
                                .p(px(12.0))
                                .rounded(px(RADIUS_MD))
                                .bg(t.surface)
                                .border_1()
                                .border_color(t.line)
                                .flex()
                                .flex_wrap()
                                .gap(px(8.0))
                                .child(badge_pill(
                                    if gs.enabled {
                                        tr("permissions.guardOn", cx)
                                    } else {
                                        tr("permissions.guardOff", cx)
                                    },
                                    if gs.enabled { t.ok_bg } else { t.surface_2 },
                                    if gs.enabled { t.ok } else { t.fg_3 },
                                    &t,
                                ))
                                .child(badge_pill(
                                    tr_vars(
                                        "permissions.defBlocked",
                                        &[("count", gs.definitions_blocked.to_string())],
                                        cx,
                                    ),
                                    t.surface_2,
                                    t.fg_2,
                                    &t,
                                ))
                                .child(badge_pill(
                                    tr_vars(
                                        "permissions.outBlocked",
                                        &[("count", gs.outputs_blocked.to_string())],
                                        cx,
                                    ),
                                    t.surface_2,
                                    t.fg_2,
                                    &t,
                                )),
                        )
                    })
                    .child(
                        div()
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
                                            .text_size(px(t.fs_sm))
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(t.fg)
                                            .child(tr("permissions.auditTitle", cx)),
                                    )
                                    .child(
                                        pill_btn(
                                            "perm-audit-run",
                                            if self.scanning {
                                                tr("permissions.scanning", cx)
                                            } else {
                                                tr("permissions.runScan", cx)
                                            },
                                            true,
                                            &t,
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| this.run_audit(cx))),
                                    ),
                            )
                            .when_some(self.scan_result.as_ref(), |box_el, rep| {
                                box_el.child(
                                    div()
                                        .text_size(px(t.fs_xs))
                                        .text_color(t.fg_2)
                                        .child(rep.summary.clone()),
                                )
                            }),
                    ),
            )
    }
}
