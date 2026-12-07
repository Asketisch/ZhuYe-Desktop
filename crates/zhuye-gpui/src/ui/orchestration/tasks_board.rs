//! Task 看板（列表 / 3 列 Kanban）、Team 团队快捷创建与任务产出预览面板。

use gpui_kit::component::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::{
    Context, ParentElement as _, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::orchestration::{Task, TaskId, TaskStatus, TeamFile};

use super::tasks_tab::{TaskAction, TasksTabState};
use crate::app::HostRuntime;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{ToastDispatch, badge_pill, icon_btn, pill_btn, tr, tr_vars};

impl TasksTabState {
    fn quick_create_team(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let name = self.team_name_in.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        self.team_name_in
            .update(cx, |s, cx| s.set_value("", window, cx));
        let lead = format!("team-lead@{name}");
        let team = TeamFile {
            name,
            description: None,
            lead_agent_id: lead,
            lead_session_id: None,
            members: Vec::new(),
            created_at: std::time::SystemTime::now(),
        };
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::orchestration::upsert_team(&agent, team).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Ok(Err(e)) = res {
                    ToastDispatch::error(cx, e.msg);
                } else {
                    this.refresh(cx);
                }
            });
        })
        .detach();
    }

    fn render_task_card(
        &self,
        task: &Task,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let id = task.id;
        div()
            .p(px(10.0))
            .rounded(px(RADIUS_MD))
            .bg(t.surface)
            .border_1()
            .border_color(t.line)
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(t.fs_sm))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(t.fg)
                            .child(format!("#{} {}", id, task.subject)),
                    )
                    .child(badge_pill(task.status.to_string(), t.fill, t.fg_3, t)),
            )
            .when(!task.description.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_3)
                        .child(task.description.clone()),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(4.0))
                    .when(task.status == TaskStatus::Pending, |row| {
                        row.child(
                            pill_btn(
                                gpui_kit::SharedString::from(format!("t-claim-{id}")),
                                "认领",
                                false,
                                t,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| this.mutate_task(TaskAction::Claim(id), cx),
                            )),
                        )
                        .child(
                            pill_btn(
                                gpui_kit::SharedString::from(format!("t-start-{id}")),
                                "开始",
                                true,
                                t,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.mutate_task(
                                        TaskAction::SetStatus(id, TaskStatus::InProgress),
                                        cx,
                                    )
                                },
                            )),
                        )
                    })
                    .when(task.status == TaskStatus::InProgress, |row| {
                        row.child(
                            pill_btn(
                                gpui_kit::SharedString::from(format!("t-done-{id}")),
                                "完成",
                                true,
                                t,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.mutate_task(
                                        TaskAction::SetStatus(id, TaskStatus::Completed),
                                        cx,
                                    )
                                },
                            )),
                        )
                        .child(
                            pill_btn(
                                gpui_kit::SharedString::from(format!("t-stop-{id}")),
                                "停止",
                                false,
                                t,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| this.mutate_task(TaskAction::Stop(id), cx),
                            )),
                        )
                    })
                    .when(task.claimed_by.is_some(), |row| {
                        row.child(
                            pill_btn(
                                gpui_kit::SharedString::from(format!("t-rel-{id}")),
                                "释放",
                                false,
                                t,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| this.mutate_task(TaskAction::Release(id), cx),
                            )),
                        )
                    })
                    .child(
                        pill_btn(
                            gpui_kit::SharedString::from(format!("t-out-{id}")),
                            "产出",
                            false,
                            t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.mutate_task(TaskAction::Output(id), cx)
                        })),
                    )
                    .child(
                        icon_btn(
                            gpui_kit::SharedString::from(format!("t-del-{id}")),
                            IconName::Delete,
                            false,
                            t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.mutate_task(TaskAction::Delete(id), cx)
                        })),
                    ),
            )
    }

    fn render_create_task_form(&self, t: &ZhuyeTheme, cx: &mut Context<Self>) -> gpui_kit::Div {
        div()
            .p(px(10.0))
            .rounded(px(RADIUS_MD))
            .bg(t.surface)
            .border_1()
            .border_color(t.accent_line)
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(Input::new(&self.subject_in))
            .child(Input::new(&self.desc_in))
            .child(
                div()
                    .flex()
                    .gap(px(6.0))
                    .child(div().flex_1().child(Input::new(&self.owner_in)))
                    .child(
                        pill_btn("task-submit", tr("common.create", cx), true, t).on_click(
                            cx.listener(|this, _, window, cx| this.create_task(window, cx)),
                        ),
                    ),
            )
    }

    fn render_task_output_panel(
        &self,
        id: TaskId,
        txt: String,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        div()
            .p(px(10.0))
            .rounded(px(RADIUS_MD))
            .bg(t.surface_2)
            .border_1()
            .border_color(t.line)
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_2)
                            .child(tr_vars("tasks.outputTitle", &[("id", id.to_string())], cx)),
                    )
                    .child(icon_btn("t-out-close", IconName::Close, false, t).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.selected_output = None;
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div()
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_3)
                    .child(if txt.is_empty() {
                        tr("tasks.noOutputYet", cx)
                    } else {
                        txt
                    }),
            )
    }

    /// 渲染 Tasks & Teams 看板/列表视图。
    pub(super) fn render_tasks_board(
        &mut self,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let cols = [
            (tr("tasks.pending", cx), TaskStatus::Pending),
            (tr("tasks.in_progress", cx), TaskStatus::InProgress),
            (tr("tasks.completed", cx), TaskStatus::Completed),
        ];
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .flex_wrap()
                    .child(div().w(px(210.0)).child(Input::new(&self.list_in)))
                    .child(
                        pill_btn("tasks-load-list", tr("tasks.switchListBtn", cx), false, t)
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    )
                    .child(
                        pill_btn(
                            "tasks-mode-board",
                            if self.board_mode {
                                tr("tasks.boardView", cx)
                            } else {
                                tr("tasks.listView", cx)
                            },
                            self.board_mode,
                            t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.board_mode = !this.board_mode;
                            cx.notify();
                        })),
                    )
                    .child(
                        pill_btn("tasks-toggle-new", tr("tasks.add", cx), true, t).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.show_create = !this.show_create;
                                cx.notify();
                            }),
                        ),
                    ),
            )
            .when(!self.teams.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.0))
                        .children(self.teams.iter().map(|team| {
                            let active = self.list_id == team.name;
                            let nm = team.name.clone();
                            pill_btn(
                                gpui_kit::SharedString::from(format!("team-chip-{}", team.name)),
                                tr_vars("tasks.teamChip", &[("name", team.name.clone())], cx),
                                active,
                                t,
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.list_id = nm.clone();
                                    this.list_in
                                        .update(cx, |s, cx| s.set_value(nm.clone(), window, cx));
                                    this.refresh(cx);
                                },
                            ))
                        })),
                )
            })
            .when(self.show_create, |d| {
                d.child(self.render_create_task_form(t, cx))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(div().w(px(210.0)).child(Input::new(&self.team_name_in)))
                    .child(
                        pill_btn("team-quick-create", tr("tasks.newTeamBtn", cx), false, t)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.quick_create_team(window, cx)
                            })),
                    ),
            )
            .when_some(self.error.clone(), |d, err| {
                d.child(
                    div()
                        .p(px(8.0))
                        .rounded(px(RADIUS_SM))
                        .bg(t.danger_bg)
                        .text_color(t.danger)
                        .text_size(px(t.fs_xs))
                        .child(err),
                )
            })
            .when_some(self.selected_output.clone(), |d, (id, txt)| {
                d.child(self.render_task_output_panel(id, txt, t, cx))
            })
            .child(if self.board_mode {
                div()
                    .grid()
                    .grid_cols(3)
                    .gap(px(10.0))
                    .children(cols.into_iter().map(|(label, status)| {
                        let cards: Vec<gpui_kit::Div> = self
                            .tasks
                            .iter()
                            .filter(|tk| tk.status == status)
                            .map(|tk| self.render_task_card(tk, t, cx))
                            .collect();
                        div()
                            .p(px(8.0))
                            .rounded(px(RADIUS_MD))
                            .bg(t.bg_2)
                            .border_1()
                            .border_color(t.line)
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(t.fs_xs))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg_2)
                                    .child(format!("{label} ({})", cards.len())),
                            )
                            .children(cards)
                    }))
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .children(self.tasks.iter().map(|tk| self.render_task_card(tk, t, cx)))
            })
    }
}
