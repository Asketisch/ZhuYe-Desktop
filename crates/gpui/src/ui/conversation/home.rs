//! 对话英雄态主页视图（烛夜动态徽记 + 问候语 + 当前工作区指示）。

use chrono::Timelike as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use crate::app::HostRuntime;
use crate::ui::nav::NavController;
use crate::ui::primitives::{theme, tr};
use crate::widgets::emblem::ZhuyeEmblemView;

/// 居中英雄态渲染视图（在 `turns.is_empty()` 时显示于输入框上方）。
pub struct HomeHeroView {
    pub(crate) emblem: Entity<ZhuyeEmblemView>,
    last_hero_key: (bool, bool, Option<String>),
}

impl HomeHeroView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let emblem = cx.new(|cx| ZhuyeEmblemView::new(px(230.0), false, cx));
        let nav = NavController::entity(cx);
        let nav_read = nav.clone();
        let read_key = move |cx: &gpui_kit::App| -> (bool, bool, Option<String>) {
            let turns_empty = cx
                .try_global::<crate::stores::AgentStoreHandle>()
                .is_none_or(|h| h.0.read(cx).state().turns().is_empty());
            let is_chat = nav_read.read(cx).route == crate::ui::nav::NavRoute::Chat;
            let ws = cx
                .try_global::<HostRuntime>()
                .and_then(|rt| rt.agent.active_workspace())
                .map(|p| p.display().to_string());
            (turns_empty, is_chat, ws)
        };
        let initial_key = read_key(cx);
        emblem.update(cx, |e, cx| {
            e.set_paused(!(initial_key.0 && initial_key.1), cx);
        });
        let read_key_nav = read_key.clone();
        cx.observe(&nav, move |this, _, cx| {
            let next = read_key_nav(cx);
            if next != this.last_hero_key {
                this.last_hero_key = next.clone();
                this.emblem
                    .update(cx, |e, cx| e.set_paused(!(next.0 && next.1), cx));
                cx.notify();
            }
        })
        .detach();
        cx.observe_global::<crate::i18n::I18nState>(|_, cx| cx.notify())
            .detach();
        if let Some(agent_store) = cx
            .try_global::<crate::stores::AgentStoreHandle>()
            .map(|h| h.0.clone())
        {
            cx.observe(&agent_store, move |this, _, cx| {
                let next = read_key(cx);
                if next != this.last_hero_key {
                    this.last_hero_key = next.clone();
                    this.emblem
                        .update(cx, |e, cx| e.set_paused(!(next.0 && next.1), cx));
                    cx.notify();
                }
            })
            .detach();
        }
        Self {
            emblem,
            last_hero_key: initial_key,
        }
    }

    fn greeting(cx: &App) -> String {
        let hour = chrono::Local::now().hour();
        if hour < 12 {
            tr("home.greeting.morning", cx)
        } else if hour < 18 {
            tr("home.greeting.afternoon", cx)
        } else {
            tr("home.greeting.evening", cx)
        }
    }
}

impl Render for HomeHeroView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let active_ws = cx
            .try_global::<HostRuntime>()
            .and_then(|rt| rt.agent.active_workspace());
        let ws = active_ws
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let ws_short = if ws.is_empty() {
            tr("composer.top.noWorkspace", cx)
        } else {
            ws.rsplit(['/', '\\'])
                .find(|s| !s.is_empty())
                .unwrap_or(&ws)
                .to_string()
        };
        let has_ws = active_ws.is_some();

        div()
            .id("zhuye-home-hero")
            .debug_selector(|| "zhuye-home-hero".into())
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(14.0))
            .px(px(20.0))
            .py(px(20.0))
            .child(self.emblem.clone())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(t.fs_2xl))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(t.fg)
                            .child(Self::greeting(cx)),
                    )
                    .when(!ws_short.is_empty(), |this| {
                        this.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(px(t.fs_sm))
                                .text_color(if has_ws { t.fg_3 } else { t.fg_4 })
                                .child(
                                    Icon::new(IconName::Folder)
                                        .size(px(13.0))
                                        .text_color(if has_ws { t.accent } else { t.fg_4 }),
                                )
                                .child(ws_short),
                        )
                    }),
            )
    }
}
