//! `/btw` 无历史旁白侧通道问答与 `Arena` 多模型并发盲测对比面板。

use std::collections::BTreeMap;

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;

use crate::app::HostRuntime;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::connect::side_channel_panel::SideChannelPanelView;
use crate::ui::primitives::{badge_pill, pill_btn, tr};

/// 单条匿名盲测候选输出。
#[derive(Debug, Clone)]
pub struct ArenaBlindCandidate {
    pub alias: String,
    pub response: String,
    pub elapsed_ms: u64,
    pub is_error: bool,
    pub revealed_model: Option<String>,
}

/// `/btw` 旁白与 `Arena` 盲测交互状态。
pub struct BtwArenaState {
    pub btw_question: Entity<InputState>,
    pub btw_model: Entity<InputState>,
    pub btw_busy: bool,
    pub btw_answer: Option<String>,
    pub btw_error: Option<String>,
    pub arena_prompt: Entity<InputState>,
    pub arena_models: Entity<InputState>,
    pub arena_busy: bool,
    pub arena_round_id: Option<String>,
    pub arena_candidates: Vec<ArenaBlindCandidate>,
    pub arena_voted: Option<String>,
    pub arena_leaderboard: BTreeMap<String, u64>,
    pub arena_error: Option<String>,
}

impl BtwArenaState {
    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        let ph_btw_q = tr("btw.questionPh", cx);
        let ph_btw_m = tr("btw.modelPh", cx);
        let ph_ar_p = tr("arena.promptPh", cx);
        let ph_ar_m = tr("arena.modelsPh", cx);
        Self {
            btw_question: cx.new(|cx| InputState::new(window, cx).placeholder(ph_btw_q)),
            btw_model: cx.new(|cx| InputState::new(window, cx).placeholder(ph_btw_m)),
            btw_busy: false,
            btw_answer: None,
            btw_error: None,
            arena_prompt: cx.new(|cx| InputState::new(window, cx).placeholder(ph_ar_p)),
            arena_models: cx.new(|cx| InputState::new(window, cx).placeholder(ph_ar_m)),
            arena_busy: false,
            arena_round_id: None,
            arena_candidates: Vec::new(),
            arena_voted: None,
            arena_leaderboard: BTreeMap::new(),
            arena_error: None,
        }
    }
}

impl SideChannelPanelView {
    /// 发起 `/btw` 无历史轻量旁白提问。
    pub(super) fn submit_btw(&mut self, cx: &mut Context<Self>) {
        let q = self.ext.btw_question.read(cx).value().trim().to_string();
        if q.is_empty() || self.ext.btw_busy {
            return;
        }
        let m = self.ext.btw_model.read(cx).value().trim().to_string();
        let model = (!m.is_empty()).then_some(m);
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.ext.btw_busy = true;
        self.ext.btw_error = None;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::plugins::ask_btw_side_question(&agent, q, model).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.ext.btw_busy = false;
                match res {
                    Ok(Ok(ans)) => this.ext.btw_answer = Some(ans),
                    Ok(Err(e)) => this.ext.btw_error = Some(e.msg),
                    Err(e) => this.ext.btw_error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 发起多模型盲测并发比较。
    pub(super) fn submit_arena_compare(&mut self, cx: &mut Context<Self>) {
        let prompt = self.ext.arena_prompt.read(cx).value().trim().to_string();
        if prompt.is_empty() || self.ext.arena_busy {
            return;
        }
        let models: Vec<String> = self
            .ext
            .arena_models
            .read(cx)
            .value()
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect();
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.ext.arena_busy = true;
        self.ext.arena_error = None;
        self.ext.arena_voted = None;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::plugins::run_arena_compare(&agent, prompt, models, None).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.ext.arena_busy = false;
                match res {
                    Ok(Ok(meta)) => this.apply_arena_compare_meta(meta),
                    Ok(Err(e)) => this.ext.arena_error = Some(e.msg),
                    Err(e) => this.ext.arena_error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_arena_compare_meta(&mut self, meta: serde_json::Value) {
        self.ext.arena_round_id = meta
            .get("round_id")
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        self.ext.arena_candidates = meta
            .get("candidates")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .map(|c| ArenaBlindCandidate {
                        alias: c
                            .get("alias")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Model ?")
                            .to_string(),
                        response: c
                            .get("response")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        elapsed_ms: c.get("elapsed_ms").and_then(|v| v.as_u64()).unwrap_or(0),
                        is_error: c.get("is_error").and_then(|v| v.as_bool()).unwrap_or(false),
                        revealed_model: None,
                    })
                    .collect()
            })
            .unwrap_or_default();
    }

    /// 投票选择盲测获胜模型并揭晓真实 model spec 与排行榜。
    pub(super) fn vote_arena_winner(&mut self, alias: String, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let round_id = self.ext.arena_round_id.clone();
        self.ext.arena_busy = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::plugins::submit_arena_vote(&agent, round_id, alias).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.ext.arena_busy = false;
                match res {
                    Ok(Ok(meta)) => this.apply_arena_vote_meta(meta),
                    Ok(Err(e)) => this.ext.arena_error = Some(e.msg),
                    Err(e) => this.ext.arena_error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_arena_vote_meta(&mut self, meta: serde_json::Value) {
        self.ext.arena_voted = meta
            .get("voted_alias")
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        if let Some(arr) = meta.get("revealed").and_then(|v| v.as_array()) {
            for item in arr {
                if let (Some(alias), Some(spec)) = (
                    item.get("alias").and_then(|v| v.as_str()),
                    item.get("model_spec").and_then(|v| v.as_str()),
                ) && let Some(cand) = self
                    .ext
                    .arena_candidates
                    .iter_mut()
                    .find(|c| c.alias == alias)
                {
                    cand.revealed_model = Some(spec.to_string());
                }
            }
        }
        if let Some(board) = meta.get("leaderboard").and_then(|v| v.as_object()) {
            self.ext.arena_leaderboard = board
                .iter()
                .filter_map(|(k, v)| v.as_u64().map(|n| (k.clone(), n)))
                .collect();
        }
    }
}

pub(super) fn render_btw_tab(
    view: &SideChannelPanelView,
    t: &ZhuyeTheme,
    cx: &mut Context<SideChannelPanelView>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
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
                .child(Input::new(&view.ext.btw_question))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(div().flex_1().child(Input::new(&view.ext.btw_model)))
                        .child(
                            pill_btn(
                                "btw-ask-btn",
                                if view.ext.btw_busy {
                                    tr("btw.asking", cx)
                                } else {
                                    tr("btw.askBtn", cx)
                                },
                                true,
                                t,
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.submit_btw(cx))),
                        ),
                ),
        )
        .when_some(view.ext.btw_error.clone(), |d, err| {
            d.child(div().text_size(px(t.fs_xs)).text_color(t.danger).child(err))
        })
        .when_some(view.ext.btw_answer.clone(), |d, ans| {
            d.child(
                div()
                    .id("btw-answer")
                    .debug_selector(|| "btw-answer".into())
                    .p(px(12.0))
                    .rounded(px(RADIUS_MD))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.accent_line)
                    .text_size(px(t.fs_sm))
                    .text_color(t.fg)
                    .child(ans),
            )
        })
}

pub(super) fn render_arena_tab(
    view: &SideChannelPanelView,
    t: &ZhuyeTheme,
    cx: &mut Context<SideChannelPanelView>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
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
                .child(Input::new(&view.ext.arena_prompt))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(div().flex_1().child(Input::new(&view.ext.arena_models)))
                        .child(
                            pill_btn(
                                "arena-compare-btn",
                                if view.ext.arena_busy {
                                    tr("arena.comparing", cx)
                                } else {
                                    tr("arena.compareBtn", cx)
                                },
                                true,
                                t,
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.submit_arena_compare(cx))),
                        ),
                ),
        )
        .when_some(view.ext.arena_error.clone(), |d, err| {
            d.child(div().text_size(px(t.fs_xs)).text_color(t.danger).child(err))
        })
        .children(view.ext.arena_candidates.iter().enumerate().map(|(i, c)| {
            let alias_vote = c.alias.clone();
            let won = view.ext.arena_voted.as_deref() == Some(c.alias.as_str());
            div()
                .id(gpui_kit::SharedString::from(format!("arena-cand-{i}")))
                .debug_selector({
                    let sel = format!("arena-cand-{i}");
                    move || sel.clone()
                })
                .p(px(12.0))
                .rounded(px(RADIUS_MD))
                .bg(t.surface)
                .border_1()
                .border_color(if won { t.ok } else { t.line })
                .flex()
                .flex_col()
                .gap(px(6.0))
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
                                .gap(px(6.0))
                                .child(badge_pill(&c.alias, t.accent_soft, t.accent, t))
                                .child(badge_pill(
                                    format!("{}ms", c.elapsed_ms),
                                    t.surface_2,
                                    t.fg_3,
                                    t,
                                ))
                                .when_some(c.revealed_model.clone(), |row, spec| {
                                    row.child(badge_pill(spec, t.ok_bg, t.ok, t))
                                }),
                        )
                        .when(view.ext.arena_voted.is_none(), |row| {
                            row.child(
                                pill_btn(
                                    format!("arena-vote-{i}"),
                                    tr("arena.voteWinner", cx),
                                    false,
                                    t,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.vote_arena_winner(alias_vote.clone(), cx);
                                    },
                                )),
                            )
                        }),
                )
                .child(
                    div()
                        .p(px(8.0))
                        .rounded(px(RADIUS_SM))
                        .bg(t.bg)
                        .text_size(px(t.fs_xs))
                        .text_color(if c.is_error { t.danger } else { t.fg_2 })
                        .child(c.response.clone()),
                )
        }))
        .when(!view.ext.arena_leaderboard.is_empty(), |d| {
            d.child(
                div()
                    .p(px(10.0))
                    .rounded(px(RADIUS_MD))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.line)
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_3)
                            .child(tr("arena.leaderboard", cx)),
                    )
                    .children(view.ext.arena_leaderboard.iter().map(|(spec, wins)| {
                        badge_pill(format!("{spec}: {wins}"), t.ok_bg, t.ok, t)
                    })),
            )
        })
}
