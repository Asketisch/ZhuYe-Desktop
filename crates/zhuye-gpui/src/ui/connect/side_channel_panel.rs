//! Side-Channel 引擎旁路任务面板（启动 / 实时状态查询 / 取消）。

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::connect::SideChannelInfo;

use crate::app::HostRuntime;
use crate::i18n::I18nState;
use crate::theme::tokens::RADIUS_MD;
use crate::ui::connect::arena_panel::{BtwArenaState, render_arena_tab, render_btw_tab};
use crate::ui::primitives::{ToastDispatch, badge_pill, pill_btn, theme, tr, tr_vars};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SidePanelTab {
    Channels,
    Btw,
    Arena,
}

/// Side-Channel 旁路并发任务控制面板（含 `/btw` 旁白与 `Arena` 多模型盲测页签）。
pub struct SideChannelPanelView {
    tab: SidePanelTab,
    channels: Vec<SideChannelInfo>,
    agent_in: Entity<InputState>,
    prompt_in: Entity<InputState>,
    pub(super) ext: BtwArenaState,
    error: Option<String>,
}

impl SideChannelPanelView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ph_name = tr("sideChannel.phName", cx);
        let ph_prompt = tr("sideChannel.phPrompt", cx);
        let mut this = Self {
            tab: SidePanelTab::Channels,
            channels: Vec::new(),
            agent_in: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value("explorer")
                    .placeholder(ph_name)
            }),
            prompt_in: cx.new(|cx| InputState::new(window, cx).placeholder(ph_prompt)),
            ext: BtwArenaState::new(window, cx),
            error: None,
        };
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let ph_name = tr("sideChannel.phName", cx);
            let ph_prompt = tr("sideChannel.phPrompt", cx);
            this.agent_in
                .update(cx, |st, cx| st.set_placeholder(ph_name, window, cx));
            this.prompt_in
                .update(cx, |st, cx| st.set_placeholder(ph_prompt, window, cx));
            cx.notify();
        })
        .detach();
        this.refresh(cx);
        this
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(
                    |agent| async move { services::connect::list_side_channels(&agent).await },
                )
                .await;
            let _ = weak.update(cx, |this, cx| {
                match res {
                    Ok(Ok(list)) => {
                        this.channels = list;
                        this.error = None;
                    }
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for SideChannelPanelView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let tab_bar = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                pill_btn(
                    "sc-tab-ch",
                    "Side-Channel",
                    self.tab == SidePanelTab::Channels,
                    &t,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.tab = SidePanelTab::Channels;
                    cx.notify();
                })),
            )
            .child(
                pill_btn(
                    "sc-tab-btw",
                    tr("btw.tab", cx),
                    self.tab == SidePanelTab::Btw,
                    &t,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.tab = SidePanelTab::Btw;
                    cx.notify();
                })),
            )
            .child(
                pill_btn(
                    "sc-tab-arena",
                    tr("btw.arenaTab", cx),
                    self.tab == SidePanelTab::Arena,
                    &t,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.tab = SidePanelTab::Arena;
                    cx.notify();
                })),
            );

        if self.tab == SidePanelTab::Btw {
            return div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(tab_bar)
                .child(render_btw_tab(self, &t, cx))
                .into_any_element();
        }
        if self.tab == SidePanelTab::Arena {
            return div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(tab_bar)
                .child(render_arena_tab(self, &t, cx))
                .into_any_element();
        }

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(tab_bar)
            .child(
                div()
                    .p(px(12.0))
                    .rounded(px(RADIUS_MD))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.line)
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .flex_wrap()
                    .child(div().w(px(140.0)).child(Input::new(&self.agent_in)))
                    .child(div().flex_1().child(Input::new(&self.prompt_in)))
                    .child(
                        pill_btn("sc-start", tr("sideChannel.startBtn", cx), true, &t).on_click(
                            cx.listener(|this, _, window, cx| {
                                let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
                                    return;
                                };
                                let ag = this.agent_in.read(cx).value().trim().to_string();
                                let pr = this.prompt_in.read(cx).value().trim().to_string();
                                this.prompt_in
                                    .update(cx, |s, cx| s.set_value("", window, cx));
                                cx.spawn(async move |weak, cx| {
                                    let res = host
                                        .spawn_agent(|agent| async move {
                                            services::connect::start_side_channel(&agent, ag, pr)
                                                .await
                                        })
                                        .await;
                                    let _ = weak.update(cx, |this, cx| match res {
                                        Ok(Ok(started)) => {
                                            let msg = tr_vars(
                                                "sideChannel.startedToast",
                                                &[("id", started.id)],
                                                cx,
                                            );
                                            ToastDispatch::info(cx, msg);
                                            this.refresh(cx);
                                        }
                                        Ok(Err(e)) => ToastDispatch::error(cx, e.msg),
                                        Err(e) => ToastDispatch::error(cx, e.to_string()),
                                    });
                                })
                                .detach();
                            }),
                        ),
                    )
                    .child(
                        pill_btn("sc-refresh", tr("common.refresh", cx), false, &t)
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    ),
            )
            .when_some(self.error.clone(), |d, err| {
                d.child(div().text_size(px(t.fs_xs)).text_color(t.fg_4).child(err))
            })
            .children(self.channels.iter().map(|ch| {
                let id_cancel = ch.id.clone();
                let running = ch.status == "running";
                div()
                    .p(px(10.0))
                    .rounded(px(RADIUS_MD))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(t.fs_sm))
                                    .text_color(t.fg)
                                    .child(format!("{} ({})", ch.agent_name, ch.id)),
                            )
                            .child(
                                div()
                                    .text_size(px(t.fs_xs))
                                    .text_color(t.fg_3)
                                    .child(ch.prompt.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(badge_pill(
                                ch.status.clone(),
                                if running { t.accent_soft } else { t.fill },
                                if running { t.accent } else { t.fg_3 },
                                &t,
                            ))
                            .when(running, |row| {
                                row.child(
                                    pill_btn(
                                        gpui_kit::SharedString::from(format!("sc-c-{}", ch.id)),
                                        "取消",
                                        false,
                                        &t,
                                    )
                                    .on_click(cx.listener(
                                        move |_, _, _, cx| {
                                            let Some(host) =
                                                cx.try_global::<HostRuntime>().cloned()
                                            else {
                                                return;
                                            };
                                            let id = id_cancel.clone();
                                            cx.spawn(async move |weak, cx| {
                                                let _ = host
                                                    .spawn_agent(|agent| async move {
                                                        services::connect::cancel_side_channel(
                                                            &agent, &id,
                                                        )
                                                        .await
                                                    })
                                                    .await;
                                                let _ =
                                                    weak.update(cx, |this, cx| this.refresh(cx));
                                            })
                                            .detach();
                                        },
                                    )),
                                )
                            }),
                    )
            }))
            .into_any_element()
    }
}
