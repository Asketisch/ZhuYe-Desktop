//! OS 沙箱实时诊断、策略开关与受保护路径查看视图（`NavRoute::Sandbox`）。

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::connect::SandboxStatusInfo;

use crate::app::HostRuntime;
use crate::i18n::I18nState;
use crate::theme::tokens::RADIUS_MD;
use crate::ui::nav::NavController;
use crate::ui::primitives::{ToastDispatch, badge_pill, icon_btn, pill_btn, theme, tr, tr_vars};

/// OS 沙箱诊断与控制页。
pub struct SandboxPageView {
    embedded: bool,
    status: Option<SandboxStatusInfo>,
    pub(crate) in_allowlist: Entity<InputState>,
    pub(crate) strict_network: bool,
    synced_policy: bool,
}

impl SandboxPageView {
    pub fn new(embedded: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ph = tr("sandbox.allowlistPh", cx);
        let in_allowlist = cx.new(|cx| InputState::new(window, cx).placeholder(ph));
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let ph = tr("sandbox.allowlistPh", cx);
            this.in_allowlist
                .update(cx, |st, cx| st.set_placeholder(ph, window, cx));
            cx.notify();
        })
        .detach();
        let mut this = Self {
            embedded,
            status: None,
            in_allowlist,
            strict_network: false,
            synced_policy: false,
        };
        this.refresh(cx);
        this
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if let Some(host) = cx.try_global::<HostRuntime>() {
            let st = services::connect::sandbox_status(&host.agent);
            self.strict_network = st.strict_network;
            self.status = Some(st);
            self.synced_policy = false;
            cx.notify();
        }
    }

    fn apply_sandbox_toggle(
        &mut self,
        toast_key: &'static str,
        update: impl FnOnce(
            zhuye_desktop_host::state::MinimalAgent,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<
                        Output = zhuye_desktop_host::error::HostResult<SandboxStatusInfo>,
                    > + Send,
            >,
        > + Send
        + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let res = host.spawn_agent(update).await;
            let _ = weak.update(cx, |this, cx| match res {
                Ok(Ok(st)) => {
                    this.status = Some(st);
                    let msg = tr(toast_key, cx);
                    ToastDispatch::info(cx, msg);
                    cx.notify();
                }
                Ok(Err(e)) => ToastDispatch::error(cx, e.msg),
                Err(e) => ToastDispatch::error(cx, e.to_string()),
            });
        })
        .detach();
    }

    fn toggle_os_level(&mut self, next: bool, cx: &mut Context<Self>) {
        self.apply_sandbox_toggle(
            "sandbox.savedToast",
            move |agent| {
                Box::pin(async move { services::connect::set_sandbox_enabled(&agent, next).await })
            },
            cx,
        );
    }

    fn toggle_allow_network(&mut self, next: bool, cx: &mut Context<Self>) {
        self.apply_sandbox_toggle(
            "sandbox.netSavedToast",
            move |agent| {
                Box::pin(async move { services::connect::set_sandbox_network(&agent, next).await })
            },
            cx,
        );
    }

    fn set_protect_git(&mut self, protect: Option<bool>, cx: &mut Context<Self>) {
        self.apply_sandbox_toggle(
            "sandbox.gitSavedToast",
            move |agent| {
                Box::pin(async move {
                    services::connect::set_sandbox_protect_git(&agent, protect).await
                })
            },
            cx,
        );
    }

    fn save_network_policy(&mut self, cx: &mut Context<Self>) {
        let allowlist: Vec<String> = self
            .in_allowlist
            .read(cx)
            .value()
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect();
        let strict = self.strict_network;
        self.apply_sandbox_toggle(
            "sandbox.networkPolicySaved",
            move |agent| {
                Box::pin(async move {
                    services::connect::set_sandbox_network_policy(&agent, allowlist, strict).await
                })
            },
            cx,
        );
    }
}

impl Render for SandboxPageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.synced_policy
            && let Some(st) = &self.status
        {
            self.synced_policy = true;
            let joined = st.network_allowlist.join(", ");
            self.in_allowlist
                .update(cx, |inp, cx| inp.set_value(joined, window, cx));
        }
        let t = theme(cx);
        div()
            .id("sandbox-page-root")
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg)
            .child(
                div()
                    .px(px(if self.embedded { 12.0 } else { 20.0 }))
                    .py(px(14.0))
                    .border_b_1()
                    .border_color(t.line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .when(!self.embedded, |row| {
                                row.child(
                                    icon_btn("sbx-back", IconName::ArrowLeft, false, &t)
                                        .on_click(|_, _, cx| NavController::go_chat(cx)),
                                )
                            })
                            .child(
                                Icon::new(IconName::CircleCheck)
                                    .size(px(16.0))
                                    .text_color(t.accent),
                            )
                            .child(
                                div()
                                    .text_size(px(t.fs_md))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(tr("nav.sandbox", cx)),
                            ),
                    )
                    .child(
                        pill_btn("sbx-refresh", tr("common.refresh", cx), false, &t)
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    ),
            )
            .child(
                div()
                    .id("sbx-scroll")
                    .flex_1()
                    .overflow_y_scrollbar()
                    .p(px(20.0))
                    .when_some(self.status.clone(), |d, st| {
                        let next_cfg = !st.config_enabled;
                        let next_net = !st.allow_network;
                        d.child(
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
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .flex_wrap()
                                                .gap(px(6.0))
                                                .child(badge_pill(
                                                    tr_vars(
                                                        "sandbox.backend",
                                                        &[("name", st.backend.clone())],
                                                        cx,
                                                    ),
                                                    t.fill,
                                                    t.fg_2,
                                                    &t,
                                                ))
                                                .child(badge_pill(
                                                    if st.active {
                                                        tr("sandbox.enforced", cx)
                                                    } else if st.untrusted_gate_enforced {
                                                        tr("sandbox.modelGateEnforced", cx)
                                                    } else {
                                                        tr("sandbox.passthrough", cx)
                                                    },
                                                    if st.active { t.ok_bg } else { t.warn_bg },
                                                    if st.active { t.ok } else { t.warn },
                                                    &t,
                                                ))
                                                .child(badge_pill(
                                                    if st.allow_network {
                                                        tr("sandbox.netAllowed", cx)
                                                    } else {
                                                        tr("sandbox.netLocalOnly", cx)
                                                    },
                                                    if st.allow_network {
                                                        t.ok_bg
                                                    } else {
                                                        t.warn_bg
                                                    },
                                                    if st.allow_network { t.ok } else { t.warn },
                                                    &t,
                                                )),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(
                                                    pill_btn(
                                                        "sbx-toggle-cfg",
                                                        if st.config_enabled {
                                                            tr("sandbox.disableOs", cx)
                                                        } else {
                                                            tr("sandbox.enableOs", cx)
                                                        },
                                                        st.config_enabled,
                                                        &t,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.toggle_os_level(next_cfg, cx);
                                                    })),
                                                )
                                                .child(
                                                    pill_btn(
                                                        "sbx-toggle-net",
                                                        if st.allow_network {
                                                            tr("sandbox.restrictNet", cx)
                                                        } else {
                                                            tr("sandbox.allowNet", cx)
                                                        },
                                                        st.allow_network,
                                                        &t,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.toggle_allow_network(next_net, cx);
                                                    })),
                                                ),
                                        ),
                                )
                                .when_some(st.env_override.clone(), |card, raw| {
                                    card.child(badge_pill(
                                        tr_vars("sandbox.envOverride", &[("val", raw)], cx),
                                        t.warn_bg,
                                        t.warn,
                                        &t,
                                    ))
                                })
                                .child(
                                    div()
                                        .text_size(px(t.fs_sm))
                                        .text_color(t.fg_2)
                                        .child(st.status_line),
                                )
                                .child(
                                    div()
                                        .text_size(px(t.fs_xs))
                                        .text_color(t.fg_3)
                                        .child(st.untrusted_gate_status),
                                )
                                .child(
                                    div()
                                        .text_size(px(t.fs_xs))
                                        .text_color(t.fg_2)
                                        .child(tr("sandbox.scopeHint", cx)),
                                )
                                .child(
                                    div()
                                        .pt(px(4.0))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .flex_wrap()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .text_size(px(t.fs_xs))
                                                .text_color(t.fg_2)
                                                .child(tr("sandbox.gitPolicyLabel", cx)),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(
                                                    pill_btn(
                                                        "sbx-git-auto",
                                                        tr("sandbox.gitPolicyAuto", cx),
                                                        st.protect_git.is_none(),
                                                        &t,
                                                    )
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.set_protect_git(None, cx);
                                                    })),
                                                )
                                                .child(
                                                    pill_btn(
                                                        "sbx-git-lock",
                                                        tr("sandbox.gitPolicyLock", cx),
                                                        st.protect_git == Some(true),
                                                        &t,
                                                    )
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.set_protect_git(Some(true), cx);
                                                    })),
                                                )
                                                .child(
                                                    pill_btn(
                                                        "sbx-git-allow",
                                                        tr("sandbox.gitPolicyAllow", cx),
                                                        st.protect_git == Some(false),
                                                        &t,
                                                    )
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.set_protect_git(Some(false), cx);
                                                    })),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(t.fs_xs))
                                        .text_color(t.fg_3)
                                        .child(tr("sandbox.gitPolicyHint", cx)),
                                )
                                .child(
                                    div()
                                        .pt(px(6.0))
                                        .flex()
                                        .flex_col()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .text_size(px(t.fs_xs))
                                                .text_color(t.fg_2)
                                                .child(tr("sandbox.allowlistLabel", cx)),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .child(Input::new(&self.in_allowlist)),
                                                )
                                                .child(
                                                    pill_btn(
                                                        "sbx-save-net-policy",
                                                        tr("sandbox.saveNetworkPolicy", cx),
                                                        true,
                                                        &t,
                                                    )
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.save_network_policy(cx);
                                                    })),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .child(
                                                    div()
                                                        .text_size(px(t.fs_xs))
                                                        .text_color(t.fg_2)
                                                        .child(tr(
                                                            "sandbox.strictNetworkLabel",
                                                            cx,
                                                        )),
                                                )
                                                .child(
                                                    Switch::new("sbx-strict-net-sw")
                                                        .checked(self.strict_network)
                                                        .on_change(cx.listener(
                                                            |this, next, _, cx| {
                                                                this.strict_network = *next;
                                                                cx.notify();
                                                            },
                                                        )),
                                                ),
                                        ),
                                )
                                .child(div().text_size(px(t.fs_xs)).text_color(t.fg_3).child(
                                    tr_vars(
                                        "sandbox.protectedDirs",
                                        &[("dirs", st.protected_entries.join(", "))],
                                        cx,
                                    ),
                                )),
                        )
                    }),
            )
    }
}
