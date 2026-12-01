//! Automation 中心主壳（Agents / Subagents / Tasks & Teams / Squad / Workflows）。
//!
//! 保留 `SettingsView -> agents` 可直切到本页 `Agents` 档，同时把多智能体编排各能力收口在一页内。

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_protocol::event_msg::SubagentRunStateMirror;

use super::agents_tab::AgentsTabState;
use super::tasks_tab::TasksTabState;
use super::workflows_tab::WorkflowsTabState;
use crate::stores::AgentStoreHandle;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM};
use crate::ui::connect::{KmsPanelView, SideChannelPanelView};
use crate::ui::nav::NavController;
use crate::ui::primitives::{badge_pill, icon_btn, pill_btn, theme, tr, tr_vars};

/// Automation 主分页索引。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutomationTab {
    Agents,
    Tasks,
    Squad,
    Schedule,
    Workflows,
    SideChannel,
    Kms,
}

/// 编排中心主视图实体。
pub struct AutomationPageView {
    pub tab: AutomationTab,
    pub agents: Entity<AgentsTabState>,
    pub tasks: Entity<TasksTabState>,
    pub workflows: Entity<WorkflowsTabState>,
    pub side_channel: Entity<SideChannelPanelView>,
    pub kms: Entity<KmsPanelView>,
    pub embedded: bool,
}

impl AutomationPageView {
    pub fn new(embedded: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let agents = cx.new(|cx| AgentsTabState::new(window, cx));
        let tasks = cx.new(|cx| TasksTabState::new(window, cx));
        let workflows = cx.new(|cx| WorkflowsTabState::new(window, cx));
        let side_channel = cx.new(|cx| SideChannelPanelView::new(window, cx));
        let kms = cx.new(|cx| KmsPanelView::new(window, cx));
        Self {
            tab: AutomationTab::Agents,
            agents,
            tasks,
            workflows,
            side_channel,
            kms,
            embedded,
        }
    }

    /// 供外部路由或设置页切换当前子分页并刷新数据。
    pub fn set_tab(&mut self, tab: AutomationTab, cx: &mut Context<Self>) {
        self.tab = tab;
        match tab {
            AutomationTab::Agents => self.agents.update(cx, |s, cx| s.refresh(cx)),
            AutomationTab::Tasks | AutomationTab::Squad => {
                self.tasks.update(cx, |s, cx| s.refresh(cx))
            }
            AutomationTab::Schedule | AutomationTab::Workflows => {
                self.workflows.update(cx, |s, cx| s.refresh(cx))
            }
            AutomationTab::SideChannel => self.side_channel.update(cx, |s, cx| s.refresh(cx)),
            AutomationTab::Kms => self.kms.update(cx, |s, cx| s.refresh(cx)),
        }
        cx.notify();
    }
}

impl Render for AutomationPageView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let lanes_running = cx
            .try_global::<AgentStoreHandle>()
            .and_then(|h| h.0.read(cx).state.subagents.last_status.as_ref())
            .map_or(0, |rows| {
                rows.iter()
                    .filter(|r| r.state == SubagentRunStateMirror::Running)
                    .count()
            });

        let tabs = [
            (AutomationTab::Agents, tr("agents.title", cx)),
            (AutomationTab::Tasks, tr("tasks.title", cx)),
            (AutomationTab::Squad, tr("squad.title", cx)),
            (AutomationTab::Schedule, tr("schedule.title", cx)),
            (AutomationTab::Workflows, tr("collaboration.title", cx)),
            (AutomationTab::SideChannel, "Side-Channel".to_string()),
            (AutomationTab::Kms, tr("kms.title", cx)),
        ];

        div()
            .id("automation-page-root")
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg)
            // 页头：返回/图标 + 分段标签栏 + 运行中子代理数量 + 刷新
            .child(
                div()
                    .px(px(if self.embedded { 12.0 } else { 20.0 }))
                    .py(px(12.0))
                    .border_b_1()
                    .border_color(t.line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .flex_wrap()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .when(!self.embedded, |this| {
                                this.child(
                                    icon_btn("auto-back", IconName::ArrowLeft, false, &t)
                                        .on_click(|_, _, cx| NavController::go_chat(cx)),
                                )
                            })
                            .child(Icon::new(IconName::Bot).size(px(16.0)).text_color(t.accent))
                            .child(
                                div()
                                    .text_size(px(t.fs_md))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(tr("nav.automation", cx)),
                            )
                            .when(lanes_running > 0, |this| {
                                this.child(badge_pill(
                                    tr_vars(
                                        "automation.lanesBadge",
                                        &[("count", lanes_running.to_string())],
                                        cx,
                                    ),
                                    t.accent_soft,
                                    t.accent,
                                    &t,
                                ))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .flex_wrap()
                            .children(tabs.into_iter().map(|(kind, label)| {
                                let active = self.tab == kind;
                                div()
                                    .id(gpui_kit::SharedString::from(format!("auto-tab-{kind:?}")))
                                    .px(px(9.0))
                                    .py(px(4.0))
                                    .rounded(px(RADIUS_SM))
                                    .bg(if active { t.accent_soft } else { t.surface })
                                    .border_1()
                                    .border_color(if active { t.accent_line } else { t.line })
                                    .text_size(px(t.fs_xs))
                                    .text_color(if active { t.accent } else { t.fg_2 })
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_tab(kind, cx);
                                    }))
                                    .child(label)
                            }))
                            .child(
                                pill_btn("auto-refresh", tr("common.refresh", cx), false, &t)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_tab(this.tab, cx);
                                    })),
                            ),
                    ),
            )
            // 内容滚动区
            .child(
                div()
                    .id("automation-body-scroll")
                    .flex_1()
                    .overflow_y_scrollbar()
                    .p(px(if self.embedded { 12.0 } else { 20.0 }))
                    .rounded(px(RADIUS_MD))
                    .child(match self.tab {
                        AutomationTab::Agents => div().child(self.agents.clone()),
                        AutomationTab::Tasks => {
                            self.tasks.update(cx, |s, _| s.show_squad = false);
                            div().child(self.tasks.clone())
                        }
                        AutomationTab::Squad => {
                            self.tasks.update(cx, |s, _| s.show_squad = true);
                            div().child(self.tasks.clone())
                        }
                        AutomationTab::Schedule => {
                            self.workflows.update(cx, |s, _| s.mode_workflows = false);
                            div().child(self.workflows.clone())
                        }
                        AutomationTab::Workflows => {
                            self.workflows.update(cx, |s, _| s.mode_workflows = true);
                            div().child(self.workflows.clone())
                        }
                        AutomationTab::SideChannel => div().child(self.side_channel.clone()),
                        AutomationTab::Kms => div().child(self.kms.clone()),
                    }),
            )
    }
}
