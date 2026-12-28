//! Agent 定义 CRUD、活跃 Agent 切换、子代理 Specs 与实时泳道状态面板。

use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::agents::{ActiveAgentInfo, AgentDefinition, SubagentSpecInfo};

use crate::app::HostRuntime;
use crate::i18n::I18nState;
use crate::stores::AgentStoreHandle;
use crate::theme::tokens::RADIUS_SM;
use crate::ui::primitives::{pill_btn, theme, tr, tr_vars};

/// Agents / Subagents / Lanes 标签页状态。
pub struct AgentsTabState {
    sub_tab: AgentsSubTab,
    pub(super) active_agent: Option<ActiveAgentInfo>,
    pub(super) defs: Vec<AgentDefinition>,
    pub(super) specs: Vec<SubagentSpecInfo>,
    pub(super) loading: bool,
    pub(super) busy: bool,
    error: Option<String>,
    pub(super) editing_is_new: bool,
    pub(super) editing_open: bool,
    pub(super) name_in: Entity<InputState>,
    pub(super) desc_in: Entity<InputState>,
    pub(super) model_in: Entity<InputState>,
    pub(super) prompt_in: Entity<TextareaState>,
    pub(super) spawnable: bool,
    pub(super) readonly: bool,
    pub(super) spec_role_in: Entity<InputState>,
    pub(super) spec_md_in: Entity<TextareaState>,
    pub(super) spec_editing: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AgentsSubTab {
    Defs,
    Subagents,
    Lanes,
}

impl AgentsTabState {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ph_name = tr("agents.phNameShort", cx);
        let ph_desc = tr("agents.phDescShort", cx);
        let ph_model = tr("agents.phModel", cx);
        let ph_prompt = tr("agents.phPrompt", cx);
        let ph_role = tr("agents.phRole", cx);
        let ph_spec = tr("agents.phSpecMd", cx);
        let mut this = Self {
            sub_tab: AgentsSubTab::Defs,
            active_agent: None,
            defs: Vec::new(),
            specs: Vec::new(),
            loading: false,
            busy: false,
            error: None,
            editing_is_new: false,
            editing_open: false,
            name_in: cx.new(|cx| InputState::new(window, cx).placeholder(ph_name)),
            desc_in: cx.new(|cx| InputState::new(window, cx).placeholder(ph_desc)),
            model_in: cx.new(|cx| InputState::new(window, cx).placeholder(ph_model)),
            prompt_in: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(6)
                    .auto_grow(5, 14)
                    .placeholder(ph_prompt)
            }),
            spawnable: true,
            readonly: false,
            spec_role_in: cx.new(|cx| InputState::new(window, cx).placeholder(ph_role)),
            spec_md_in: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(6)
                    .auto_grow(5, 14)
                    .placeholder(ph_spec)
            }),
            spec_editing: false,
        };
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let ph_name = tr("agents.phNameShort", cx);
            let ph_desc = tr("agents.phDescShort", cx);
            let ph_model = tr("agents.phModel", cx);
            let ph_prompt = tr("agents.phPrompt", cx);
            let ph_role = tr("agents.phRole", cx);
            let ph_spec = tr("agents.phSpecMd", cx);
            this.name_in
                .update(cx, |st, cx| st.set_placeholder(ph_name, window, cx));
            this.desc_in
                .update(cx, |st, cx| st.set_placeholder(ph_desc, window, cx));
            this.model_in
                .update(cx, |st, cx| st.set_placeholder(ph_model, window, cx));
            this.prompt_in
                .update(cx, |st, cx| st.set_placeholder(ph_prompt, window, cx));
            this.spec_role_in
                .update(cx, |st, cx| st.set_placeholder(ph_role, window, cx));
            this.spec_md_in
                .update(cx, |st, cx| st.set_placeholder(ph_spec, window, cx));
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
        self.loading = true;
        self.error = None;
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    let active = services::agents::active_agent_info(&agent);
                    let defs = services::agents::list_agent_defs(&agent).await?;
                    let specs = services::agents::list_subagent_specs(&agent);
                    Ok::<_, zhuye_desktop_host::error::HostError>((active, defs, specs))
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.loading = false;
                match res {
                    Ok(Ok((active, defs, specs))) => {
                        this.active_agent = Some(active);
                        this.defs = defs;
                        this.specs = specs;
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

impl Render for AgentsTabState {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let (lanes, feed) = cx
            .try_global::<AgentStoreHandle>()
            .map(|h| {
                let s = h.0.read(cx);
                let sub = s.state().subagents();
                (
                    sub.last_status.clone().unwrap_or_default(),
                    sub.feed.clone(),
                )
            })
            .unwrap_or_default();

        div()
            .id("agents-page-root")
            .size_full()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(20.0))
                    .py(px(12.0))
                    .border_b_1()
                    .border_color(t.line)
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
                                gpui_kit::component::Icon::new(gpui_kit::component::IconName::Bot)
                                    .size(px(16.0))
                                    .text_color(t.accent),
                            )
                            .child(
                                div()
                                    .text_size(px(t.fs_md))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .mr(px(8.0))
                                    .child(tr("settingsPage.nav.agents", cx)),
                            )
                            .child(
                                pill_btn(
                                    "ag-sub-defs",
                                    tr("agents.tab.defs", cx),
                                    self.sub_tab == AgentsSubTab::Defs,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.sub_tab = AgentsSubTab::Defs;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                pill_btn(
                                    "ag-sub-specs",
                                    tr("agents.tab.subagents", cx),
                                    self.sub_tab == AgentsSubTab::Subagents,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.sub_tab = AgentsSubTab::Subagents;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                pill_btn(
                                    "ag-sub-lanes",
                                    tr_vars(
                                        "agents.lanesTab",
                                        &[("count", lanes.len().to_string())],
                                        cx,
                                    ),
                                    self.sub_tab == AgentsSubTab::Lanes,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.sub_tab = AgentsSubTab::Lanes;
                                        cx.notify();
                                    },
                                )),
                            ),
                    ),
            )
            .child(
                div()
                    .id("agents-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_y_scrollbar()
                    .p(px(20.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .when_some(self.error.clone(), |this, err| {
                        this.child(
                            div()
                                .p(px(8.0))
                                .rounded(px(RADIUS_SM))
                                .bg(t.danger_bg)
                                .text_color(t.danger)
                                .text_size(px(t.fs_xs))
                                .child(err),
                        )
                    })
                    .child(match self.sub_tab {
                        AgentsSubTab::Defs => self.render_defs_tab(&t, cx),
                        AgentsSubTab::Subagents => self.render_subagents_tab(&t, cx),
                        AgentsSubTab::Lanes => self.render_lanes_tab(lanes, &feed, &t, cx),
                    }),
            )
    }
}
