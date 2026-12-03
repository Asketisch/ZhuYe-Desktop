//! Task 看板（列表 / 3 列 Kanban）、Team 团队配置与 Squad Leader 委派视图。

use gpui_kit::component::input::InputState;
use gpui_kit::{AppContext as _, Context, Entity, IntoElement, Render, Window};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::orchestration::{
    SquadSpec, Task, TaskId, TaskPatch, TaskStatus, TeamFile,
};

use crate::app::HostRuntime;
use crate::i18n::I18nState;
use crate::ui::nav::NavController;
use crate::ui::primitives::{ToastDispatch, theme, tr};

/// 任务看板与 Squad 控制器视图实体。
pub struct TasksTabState {
    pub show_squad: bool,
    pub(super) board_mode: bool,
    pub(super) list_id: String,
    pub(super) tasks: Vec<Task>,
    pub(super) teams: Vec<TeamFile>,
    pub(super) squads: Vec<SquadSpec>,
    pub(super) selected_squad: Option<String>,
    pub(super) selected_output: Option<(TaskId, String)>,
    pub(super) list_in: Entity<InputState>,
    pub(super) subject_in: Entity<InputState>,
    pub(super) desc_in: Entity<InputState>,
    pub(super) owner_in: Entity<InputState>,
    pub(super) team_name_in: Entity<InputState>,
    pub(super) squad_name_in: Entity<InputState>,
    pub(super) show_create: bool,
    pub(super) error: Option<String>,
}

#[derive(Clone)]
pub(super) enum TaskAction {
    SetStatus(TaskId, TaskStatus),
    Claim(TaskId),
    Stop(TaskId),
    Release(TaskId),
    Delete(TaskId),
    Output(TaskId),
}

impl TasksTabState {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let active_sid = NavController::entity(cx)
            .read(cx)
            .active_session_id
            .clone()
            .unwrap_or_else(|| "default".to_string());
        let ph_list = tr("tasks.phListId", cx);
        let ph_subj = tr("tasks.phTitle", cx);
        let ph_desc = tr("tasks.phDesc", cx);
        let ph_owner = tr("tasks.phOwner", cx);
        let ph_team = tr("tasks.phTeam", cx);
        let ph_squad = tr("tasks.phSquad", cx);
        let mut this = Self {
            show_squad: false,
            board_mode: true,
            list_id: active_sid.clone(),
            tasks: Vec::new(),
            teams: Vec::new(),
            squads: Vec::new(),
            selected_squad: None,
            selected_output: None,
            list_in: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(active_sid)
                    .placeholder(ph_list)
            }),
            subject_in: cx.new(|cx| InputState::new(window, cx).placeholder(ph_subj)),
            desc_in: cx.new(|cx| InputState::new(window, cx).placeholder(ph_desc)),
            owner_in: cx.new(|cx| InputState::new(window, cx).placeholder(ph_owner)),
            team_name_in: cx.new(|cx| InputState::new(window, cx).placeholder(ph_team)),
            squad_name_in: cx.new(|cx| InputState::new(window, cx).placeholder(ph_squad)),
            show_create: false,
            error: None,
        };
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let ph_list = tr("tasks.phListId", cx);
            let ph_subj = tr("tasks.phTitle", cx);
            let ph_desc = tr("tasks.phDesc", cx);
            let ph_owner = tr("tasks.phOwner", cx);
            let ph_team = tr("tasks.phTeam", cx);
            let ph_squad = tr("tasks.phSquad", cx);
            this.list_in
                .update(cx, |st, cx| st.set_placeholder(ph_list, window, cx));
            this.subject_in
                .update(cx, |st, cx| st.set_placeholder(ph_subj, window, cx));
            this.desc_in
                .update(cx, |st, cx| st.set_placeholder(ph_desc, window, cx));
            this.owner_in
                .update(cx, |st, cx| st.set_placeholder(ph_owner, window, cx));
            this.team_name_in
                .update(cx, |st, cx| st.set_placeholder(ph_team, window, cx));
            this.squad_name_in
                .update(cx, |st, cx| st.set_placeholder(ph_squad, window, cx));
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
        let list_id = self.list_in.read(cx).value().trim().to_string();
        if !list_id.is_empty() {
            self.list_id = list_id;
        }
        let target_list = self.list_id.clone();
        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(async move {
                    let tasks =
                        services::orchestration::list_tasks(&host.agent, &target_list).await?;
                    let teams = services::orchestration::list_teams(&host.agent).await?;
                    let squads = services::orchestration::list_squads(&host.agent).await?;
                    Ok::<_, zhuye_desktop_host::error::HostError>((tasks, teams, squads))
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                match res {
                    Ok(Ok((tasks, teams, squads))) => {
                        this.tasks = tasks;
                        this.teams = teams;
                        this.squads = squads;
                        if this.selected_squad.is_none() {
                            this.selected_squad = this.squads.first().map(|s| s.name.clone());
                        }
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

    pub(super) fn create_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let subject = self.subject_in.read(cx).value().trim().to_string();
        if subject.is_empty() {
            return;
        }
        let description = self.desc_in.read(cx).value().trim().to_string();
        let owner_raw = self.owner_in.read(cx).value().trim().to_string();
        let owner = (!owner_raw.is_empty()).then_some(owner_raw);
        let list = self.list_id.clone();
        self.subject_in
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.desc_in.update(cx, |s, cx| s.set_value("", window, cx));
        self.show_create = false;
        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(async move {
                    services::orchestration::create_task(
                        &host.agent,
                        &list,
                        subject,
                        description,
                        None,
                        owner,
                    )
                    .await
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

    pub(super) fn mutate_task(&mut self, action: TaskAction, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let list = self.list_id.clone();
        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(async move {
                    match action {
                        TaskAction::SetStatus(id, status) => services::orchestration::update_task(
                            &host.agent,
                            &list,
                            id,
                            TaskPatch {
                                status: Some(status),
                                ..Default::default()
                            },
                        )
                        .await
                        .map(|_| None),
                        TaskAction::Claim(id) => {
                            let _ = id;
                            services::orchestration::claim_task(&host.agent, &list, "desktop-user")
                                .await
                                .map(|_| None)
                        }
                        TaskAction::Stop(id) => {
                            services::orchestration::stop_task(&host.agent, &list, id)
                                .await
                                .map(|_| None)
                        }
                        TaskAction::Release(id) => {
                            services::orchestration::release_task(&host.agent, &list, id)
                                .await
                                .map(|_| None)
                        }
                        TaskAction::Delete(id) => {
                            services::orchestration::delete_task(&host.agent, &list, id)
                                .await
                                .map(|()| None)
                        }
                        TaskAction::Output(id) => {
                            services::orchestration::get_task_output(&host.agent, &list, id)
                                .await
                                .map(|txt| Some((id, txt)))
                        }
                    }
                })
                .await;
            let _ = weak.update(cx, |this, cx| match res {
                Ok(Ok(Some((id, out)))) => {
                    this.selected_output = Some((id, out));
                    cx.notify();
                }
                Ok(Ok(None)) => this.refresh(cx),
                Ok(Err(e)) => ToastDispatch::error(cx, e.msg),
                Err(e) => ToastDispatch::error(cx, e.to_string()),
            });
        })
        .detach();
    }
}

impl Render for TasksTabState {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        if self.show_squad {
            self.render_squad(&t, cx)
        } else {
            self.render_tasks_board(&t, cx)
        }
    }
}
