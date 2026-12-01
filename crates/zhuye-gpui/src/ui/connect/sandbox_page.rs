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

    fn toggle_os_level(&mut self, next: bool, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(
                    async move { services::connect::set_sandbox_enabled(&host.agent, next).await },
                )
                .await;
            let _ = weak.update(cx, |this, cx| match res {
                Ok(Ok(st)) => {
                    this.status = Some(st);
                    ToastDispatch::info(cx, "已保存 OS 沙箱策略");
                    cx.notify();
                }
                Ok(Err(e)) => ToastDispatch::error(cx, e.msg),
                Err(e) => ToastDispatch::error(cx, e.to_string()),
            });
        })
        .detach();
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
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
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
                                                )),
                                        )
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
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    this.toggle_os_level(next_cfg, cx);
                                                }),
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
                                    format!(
                                        "默认受保护只读元数据目录: {}",
                                        st.protected_entries.join(", ")
                                    ),
                                )),
                        )
                    }),
            )
    }
}
