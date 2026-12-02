//! OS 沙箱实时诊断、策略开关与受保护路径查看视图（`NavRoute::Sandbox`）。

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::connect::SandboxStatusInfo;

use crate::app::HostRuntime;
use crate::theme::tokens::RADIUS_MD;
use crate::ui::nav::NavController;
use crate::ui::primitives::{ToastDispatch, badge_pill, icon_btn, pill_btn, theme, tr, tr_vars};

/// OS 沙箱诊断与控制页。
pub struct SandboxPageView {
    status: Option<SandboxStatusInfo>,
}

impl SandboxPageView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut this = Self { status: None };
        this.refresh(cx);
        this
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if let Some(host) = cx.try_global::<HostRuntime>() {
            self.status = Some(services::connect::sandbox_status(&host.agent));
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
            let res = host.tokio.spawn(update(host.agent)).await;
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
}

impl Render for SandboxPageView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        div()
            .id("sandbox-page-root")
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg)
            .child(
                div()
                    .px(px(20.0))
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
                            .child(
                                icon_btn("sbx-back", IconName::ArrowLeft, false, &t)
                                    .on_click(|_, _, cx| NavController::go_chat(cx)),
                            )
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

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use gpui_kit::{Modifiers, TestAppContext, VisualTestContext};

    use crate::app::HostRuntime;
    use crate::ui::nav::{NavController, NavRoute};
    use crate::ui::tests::boot_ui_harness;

    fn settle(vcx: &mut VisualTestContext) {
        vcx.run_until_parked();
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        vcx.run_until_parked();
    }

    #[gpui_kit::test]
    async fn sandbox_page_toggles_outbound_network_and_updates_status(cx: &mut TestAppContext) {
        let _shell = boot_ui_harness(cx);
        let win = cx.windows()[0];
        let mut vcx = VisualTestContext::from_window(win, cx);
        vcx.update(|_, cx| {
            cx.global::<HostRuntime>()
                .agent
                .cfg()
                .write()
                .sandbox
                .allow_network = false;
            NavController::navigate(NavRoute::Sandbox, cx);
        });
        settle(&mut vcx);

        let btn = vcx
            .debug_bounds("sbx-toggle-net")
            .expect("沙箱页应渲染出站网络开关 sbx-toggle-net");
        vcx.simulate_click(btn.center(), Modifiers::default());
        let rt = vcx.read(|cx| cx.global::<HostRuntime>().tokio.clone());
        for _ in 0..8 {
            rt.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            });
            settle(&mut vcx);
        }
        vcx.read(|cx| {
            assert!(
                cx.global::<HostRuntime>()
                    .agent
                    .cfg()
                    .read()
                    .sandbox
                    .allow_network,
                "点击 sbx-toggle-net 后应开启 [sandbox].allow_network"
            );
        });
    }
}
