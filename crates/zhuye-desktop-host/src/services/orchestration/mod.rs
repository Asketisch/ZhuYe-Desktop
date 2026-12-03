//! 多智能体编排宿主服务总成。
//!
//! 拆分为 `tasks`（Task 看板 / Team / Squad）与 `workflows`（Cron 定时 / Autopilot / Discussion / DAG Pipeline）。

pub mod tasks;
pub mod workflows;

pub use tasks::{
    Actor, SquadSpec, Task, TaskId, TaskPatch, TaskStatus, TaskUpdateSummary, TeamFile,
    TeamMemberSpec, assign_squad_task, claim_task, create_squad, create_task, delegate_next,
    delete_squad, delete_task, delete_team, get_squad, get_task, get_task_output, get_team,
    list_squads, list_tasks, list_teams, release_task, stop_task, update_task, upsert_team,
};
pub use workflows::{
    AutopilotConfig, AutopilotRun, AutopilotRunStatus, CronJobSpec, CronStatus,
    DiscussionRunOutcome, DiscussionSessionInfo, PipelineConfigFile, PipelineConfigSummary,
    PipelineReport, ScheduleStatus, cancel_discussions, clear_autopilot_history, create_schedule,
    get_autopilot_config, list_autopilot_history, list_discussions, list_pipeline_configs,
    list_schedules, remove_schedule, run_discussion, run_pipeline, run_team_pipeline,
    save_autopilot_config, save_pipeline_config, schedule_status, update_schedule,
    validate_pipeline,
};
