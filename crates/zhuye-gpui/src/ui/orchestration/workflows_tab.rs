//! Cron 定时调度、Autopilot、多 Agent Discussion 与 DAG Pipeline 工作流视图。

use std::path::PathBuf;

use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::{AppContext as _, Context, Entity, IntoElement, Render, Window};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::orchestration::{
    AutopilotConfig, AutopilotRun, CronJobSpec, DiscussionSessionInfo, PipelineConfigFile,
    ScheduleStatus,
};

use crate::app::HostRuntime;
use crate::i18n::I18nState;
use crate::ui::primitives::{theme, tr};

/// Workflows / Schedule / Autopilot 状态实体。
pub struct WorkflowsTabState {
    pub mode_workflows: bool,
    pub(super) jobs: Vec<CronJobSpec>,
    pub(super) sched_status: Option<ScheduleStatus>,
    pub(super) autopilot_cfg: AutopilotConfig,
    pub(super) autopilot_history: Vec<AutopilotRun>,
    pub(super) discussions: Vec<DiscussionSessionInfo>,
    pub(super) pipelines: Vec<PipelineConfigFile>,
    pub(super) discussion_path: Option<PathBuf>,
    pub(super) discussion_running: bool,
    pub(super) last_report: Option<String>,
    pub(super) cron_expr_in: Entity<InputState>,
    pub(super) cron_prompt_in: Entity<InputState>,
    pub(super) cron_name_in: Entity<InputState>,
    pub(super) ap_expr_in: Entity<InputState>,
    pub(super) ap_tpl_in: Entity<TextareaState>,
    pub(super) pipe_name_in: Entity<InputState>,
    pub(super) pipe_topic_in: Entity<InputState>,
    pub(super) pipe_toml_in: Entity<TextareaState>,
    error: Option<String>,
}

impl WorkflowsTabState {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            mode_workflows: false,
            jobs: Vec::new(),
            sched_status: None,
            autopilot_cfg: AutopilotConfig::default(),
            autopilot_history: Vec::new(),
            discussions: Vec::new(),
            pipelines: Vec::new(),
            discussion_path: None,
            discussion_running: false,
            last_report: None,
            cron_expr_in: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value("0 * * * *")
                    .placeholder("0 * * * *")
            }),
            cron_prompt_in: cx.new(|cx| {
                InputState::new(window, cx).placeholder(tr("workflows.phCronPrompt", cx))
            }),
            cron_name_in: cx
                .new(|cx| InputState::new(window, cx).placeholder(tr("workflows.phCronName", cx))),
            ap_expr_in: cx.new(|cx| InputState::new(window, cx).placeholder("0 */2 * * *")),
            ap_tpl_in: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(4)
                    .auto_grow(3, 8)
                    .placeholder(tr("workflows.phAutopilotTpl", cx))
            }),
            pipe_name_in: cx.new(|cx| InputState::new(window, cx).placeholder("pipeline-name")),
            pipe_topic_in: cx
                .new(|cx| InputState::new(window, cx).placeholder(tr("workflows.phPipeTopic", cx))),
            pipe_toml_in: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(6)
                    .auto_grow(4, 12)
                    .placeholder(tr("workflows.phPipeToml", cx))
            }),
            error: None,
        };
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let ph_cp = tr("workflows.phCronPrompt", cx);
            let ph_cn = tr("workflows.phCronName", cx);
            let ph_ap = tr("workflows.phAutopilotTpl", cx);
            let ph_pt = tr("workflows.phPipeTopic", cx);
            let ph_pm = tr("workflows.phPipeToml", cx);
            this.cron_prompt_in
                .update(cx, |st, cx| st.set_placeholder(ph_cp, window, cx));
            this.cron_name_in
                .update(cx, |st, cx| st.set_placeholder(ph_cn, window, cx));
            this.ap_tpl_in
                .update(cx, |st, cx| st.set_placeholder(ph_ap, window, cx));
            this.pipe_topic_in
                .update(cx, |st, cx| st.set_placeholder(ph_pt, window, cx));
            this.pipe_toml_in
                .update(cx, |st, cx| st.set_placeholder(ph_pm, window, cx));
            cx.notify();
        })
        .detach();
        this.refresh_sync(window, cx);
        this
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.error = None;
        self.jobs = services::orchestration::list_schedules(&host.agent).unwrap_or_default();
        self.sched_status = services::orchestration::schedule_status(&host.agent).ok();
        if let Ok(cfg) = services::orchestration::get_autopilot_config(&host.agent) {
            self.autopilot_cfg = cfg;
        }
        self.autopilot_history =
            services::orchestration::list_autopilot_history(&host.agent).unwrap_or_default();
        self.discussions = services::orchestration::list_discussions(None).unwrap_or_default();
        self.pipelines = services::orchestration::list_pipeline_configs();
        cx.notify();
    }

    fn refresh_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh(cx);
        let sched = self.autopilot_cfg.schedule.clone();
        let tpl = self.autopilot_cfg.task_template.clone();
        self.ap_expr_in
            .update(cx, |s, cx| s.set_value(sched, window, cx));
        self.ap_tpl_in
            .update(cx, |s, cx| s.set_value(tpl, window, cx));
    }
}

impl Render for WorkflowsTabState {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        if self.mode_workflows {
            self.render_workflows(&t, cx)
        } else {
            self.render_schedule_and_autopilot(&t, cx)
        }
    }
}
