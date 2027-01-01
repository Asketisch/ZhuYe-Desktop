//! 自动化编排中心（任务与团队 / Squad / 定时与 Autopilot / 讨论与流水线 / Side-Channel）。
//!
//! 子智能体定义/规格与 KMS 知识库已独立拆出到设置中的「子智能体」与「知识库」面板，保持职责边界清晰。

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use super::tasks_tab::TasksTabState;
use super::workflows_tab::WorkflowsTabState;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM};
use crate::ui::connect::SideChannelPanelView;
use crate::ui::nav::NavController;
use crate::ui::primitives::{icon_btn, pill_btn, theme, tr};

/// Automation 主分页索引。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutomationTab {
    Tasks,
    Squad,
    Schedule,
    Workflows,
    SideChannel,
}

/// 编排中心主视图实体。
pub struct AutomationPageView {
    pub tab: AutomationTab,
    pub tasks: Entity<TasksTabState>,
    pub workflows: Entity<WorkflowsTabState>,
    pub side_channel: Entity<SideChannelPanelView>,
    pub embedded: bool,
}

impl AutomationPageView {
    pub fn new(embedded: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let tasks = cx.new(|cx| TasksTabState::new(window, cx));
        let workflows = cx.new(|cx| WorkflowsTabState::new(window, cx));
        let side_channel = cx.new(|cx| SideChannelPanelView::new(window, cx));
        Self {
            tab: AutomationTab::Tasks,
            tasks,
            workflows,
            side_channel,
            embedded,
        }
    }

    /// 供外部路由或设置页切换当前子分页并刷新数据。
    pub fn set_tab(&mut self, tab: AutomationTab, cx: &mut Context<Self>) {
        self.tab = tab;
        match tab {
            AutomationTab::Tasks | AutomationTab::Squad => {
                self.tasks.update(cx, |s, cx| s.refresh(cx))
            }
            AutomationTab::Schedule | AutomationTab::Workflows => {
                self.workflows.update(cx, |s, cx| s.refresh(cx))
            }
            AutomationTab::SideChannel => self.side_channel.update(cx, |s, cx| s.refresh(cx)),
        }
        cx.notify();
    }
}

impl Render for AutomationPageView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);

        let tabs = [
            (AutomationTab::Tasks, tr("auto.tab.tasks", cx)),
            (AutomationTab::Squad, tr("auto.tab.squad", cx)),
            (AutomationTab::Schedule, tr("auto.tab.schedule", cx)),
            (AutomationTab::Workflows, tr("auto.tab.workflows", cx)),
            (AutomationTab::SideChannel, tr("auto.tab.sideChannel", cx)),
        ];

        div()
            .id("automation-page-root")
            .size_full()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .bg(if self.embedded { t.bg_2 } else { t.bg })
            // 页头：返回/图标 + 分段标签栏 + 刷新
            .child(
                div()
                    .px(px(20.0))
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
                            .child(
                                Icon::new(IconName::Play)
                                    .size(px(16.0))
                                    .text_color(t.accent),
                            )
                            .child(
                                div()
                                    .text_size(px(t.fs_md))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(tr("nav.automation", cx)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .flex_wrap()
                            .children(tabs.into_iter().map(|(kind, label)| {
                                let active = self.tab == kind;
                                crate::ui::primitives::named_debug_selector(
                                    div().id(gpui_kit::SharedString::from(format!(
                                        "auto-tab-{kind:?}"
                                    ))),
                                    &gpui_kit::ElementId::Name(
                                        format!("auto-tab-{kind:?}").into(),
                                    ),
                                )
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
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_y_scrollbar()
                    .p(px(20.0))
                    .rounded(px(RADIUS_MD))
                    .child(match self.tab {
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
                    }),
            )
    }
}
