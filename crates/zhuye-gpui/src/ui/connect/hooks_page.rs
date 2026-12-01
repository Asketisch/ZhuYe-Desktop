//! Hooks 生命周期管理与事件参考视图（`NavRoute::Hooks` + 设置 `hooks` 档）。

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::connect::{HookEventInfo, HookInfo};

use crate::app::HostRuntime;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM};
use crate::ui::nav::NavController;
use crate::ui::primitives::{ToastDispatch, badge_pill, icon_btn, pill_btn, theme, tr, tr_vars};

/// Hooks 控制面板实体。
pub struct HooksPageView {
    hooks: Vec<HookInfo>,
    events: Vec<HookEventInfo>,
    events_open: bool,
    embedded: bool,
    error: Option<String>,
    pending: Option<String>,
}

impl HooksPageView {
    pub fn new(embedded: bool, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            hooks: Vec::new(),
            events: services::connect::list_hook_events(),
            events_open: false,
            embedded,
            error: None,
            pending: None,
        };
        this.refresh(cx);
        this
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>() else {
            return;
        };
        match services::connect::list_hooks(&host.agent) {
            Ok(list) => {
                self.hooks = list;
                self.error = None;
            }
            Err(e) => self.error = Some(e.msg),
        }
        cx.notify();
    }

    fn toggle(&mut self, name: String, enabled: bool, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>() else {
            return;
        };
        self.pending = Some(name.clone());
        match services::connect::toggle_hook(&host.agent, &name, enabled) {
            Ok(()) => {
                self.pending = None;
                self.refresh(cx);
            }
            Err(e) => {
                self.pending = None;
                ToastDispatch::error(cx, e.msg);
                cx.notify();
            }
        }
    }
}

impl Render for HooksPageView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let enabled_count = self.hooks.iter().filter(|h| h.enabled).count();
        let pad = 20.0;

        div()
            .id("hooks-page-root")
            .size_full()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .bg(if self.embedded { t.bg_2 } else { t.bg })
            .child(
                div()
                    .px(px(pad))
                    .py(px(12.0))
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
                                    icon_btn("hooks-back", IconName::ArrowLeft, false, &t)
                                        .on_click(|_, _, cx| NavController::go_chat(cx)),
                                )
                            })
                            .child(
                                Icon::new(IconName::Settings2)
                                    .size(px(16.0))
                                    .text_color(t.accent),
                            )
                            .child(
                                div()
                                    .text_size(px(t.fs_md))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(tr("hooks.title", cx)),
                            )
                            .child(badge_pill(
                                tr_vars(
                                    "hooks.enabledCount",
                                    &[
                                        ("enabled", &enabled_count.to_string()),
                                        ("total", &self.hooks.len().to_string()),
                                    ],
                                    cx,
                                ),
                                t.fill,
                                t.fg_2,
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
                                    "hooks-events-toggle",
                                    tr("hooks.eventsToggle", cx),
                                    self.events_open,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.events_open = !this.events_open;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                pill_btn("hooks-refresh", tr("common.refresh", cx), false, &t)
                                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                            ),
                    ),
            )
            .child(
                div()
                    .id("hooks-scroll")
                    .debug_selector(|| "hooks-scroll".into())
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_y_scrollbar()
                    .p(px(pad))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .when_some(self.error.clone(), |d, err| {
                        d.child(
                            div()
                                .p(px(10.0))
                                .rounded(px(RADIUS_SM))
                                .bg(t.danger_bg)
                                .text_color(t.danger)
                                .text_size(px(t.fs_xs))
                                .child(err),
                        )
                    })
                    .when(self.hooks.is_empty() && self.error.is_none(), |d| {
                        d.child(
                            div()
                                .p(px(16.0))
                                .rounded(px(RADIUS_MD))
                                .bg(t.surface)
                                .text_size(px(t.fs_sm))
                                .text_color(t.fg_4)
                                .child(format!(
                                    "{} —— {}",
                                    tr("hooks.empty", cx),
                                    tr("hooks.emptyDesc", cx)
                                )),
                        )
                    })
                    .children(self.hooks.iter().map(|hook| {
                        let name = hook.name.clone();
                        let next = !hook.enabled;
                        div()
                            .p(px(12.0))
                            .rounded(px(RADIUS_MD))
                            .bg(t.surface)
                            .border_1()
                            .border_color(t.line)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(
                                        Icon::new(IconName::Check)
                                            .size(px(15.0))
                                            .text_color(t.fg_3),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .child(
                                                        div()
                                                            .text_size(px(t.fs_sm))
                                                            .font_weight(
                                                                gpui_kit::FontWeight::SEMIBOLD,
                                                            )
                                                            .text_color(t.fg)
                                                            .child(hook.name.clone()),
                                                    )
                                                    .child(badge_pill(
                                                        hook.kind.clone(),
                                                        t.fill,
                                                        t.fg_3,
                                                        &t,
                                                    ))
                                                    .child(badge_pill(
                                                        if hook.enabled {
                                                            tr("hooks.on", cx)
                                                        } else {
                                                            tr("hooks.off", cx)
                                                        },
                                                        if hook.enabled {
                                                            t.accent_soft
                                                        } else {
                                                            t.fill
                                                        },
                                                        if hook.enabled {
                                                            t.accent
                                                        } else {
                                                            t.fg_3
                                                        },
                                                        &t,
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(t.fs_xs))
                                                    .text_color(t.fg_3)
                                                    .child(hook.config_summary.clone()),
                                            ),
                                    ),
                            )
                            .child(
                                pill_btn(
                                    gpui_kit::SharedString::from(format!("hook-tg-{}", hook.name)),
                                    if hook.enabled {
                                        tr("hooks.disable", cx)
                                    } else {
                                        tr("hooks.enable", cx)
                                    },
                                    hook.enabled,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| this.toggle(name.clone(), next, cx),
                                )),
                            )
                    }))
                    .when(self.events_open, |d| {
                        d.child(
                            div()
                                .p(px(12.0))
                                .rounded(px(RADIUS_MD))
                                .bg(t.surface_2)
                                .border_1()
                                .border_color(t.line)
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(t.fs_sm))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(t.fg)
                                        .child(tr("hooks.contractRef", cx)),
                                )
                                .children(self.events.iter().map(|ev| {
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(8.0))
                                        .text_size(px(t.fs_xs))
                                        .child(div().text_color(t.accent).child(ev.kind.clone()))
                                        .child(
                                            div()
                                                .flex_1()
                                                .text_color(t.fg_2)
                                                .child(ev.description.clone()),
                                        )
                                        .child(
                                            div().text_color(t.fg_4).child(ev.decisions.join("/")),
                                        )
                                })),
                        )
                    }),
            )
    }
}
