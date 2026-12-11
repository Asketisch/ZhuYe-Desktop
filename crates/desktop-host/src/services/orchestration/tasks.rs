//! Task 看板、Team 与 Squad Leader 委派服务。

use serde::Serialize;
pub use zhuye_task::{
    Actor, SquadSpec, Task, TaskId, TaskPatch, TaskStatus, TeamFile, TeamMemberSpec,
};

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

/// 任务更新后的审计摘要。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskUpdateSummary {
    pub task: Task,
    pub updated_fields: Vec<String>,
    pub from_status: Option<String>,
    pub to_status: Option<String>,
}

/// 列出指定 list 下全部未软删任务（按 id 升序）。
pub async fn list_tasks(agent: &MinimalAgent, list: &str) -> HostResult<Vec<Task>> {
    Ok(agent
        .task_manager()
        .list_tasks(&list.to_string(), false)
        .await?)
}

/// 在指定 list 创建一条新任务。
pub async fn create_task(
    agent: &MinimalAgent,
    list: &str,
    subject: String,
    description: String,
    active_form: Option<String>,
    owner: Option<String>,
) -> HostResult<Task> {
    Ok(agent
        .task_manager()
        .create_task(
            &list.to_string(),
            subject,
            description,
            active_form,
            owner,
            serde_json::json!({}),
        )
        .await?)
}

/// 查询单条任务详情。
pub async fn get_task(agent: &MinimalAgent, list: &str, id: TaskId) -> HostResult<Task> {
    Ok(agent
        .task_manager()
        .get_task(&list.to_string(), id, false)
        .await?)
}

/// 按补丁更新任务字段。
pub async fn update_task(
    agent: &MinimalAgent,
    list: &str,
    id: TaskId,
    patch: TaskPatch,
) -> HostResult<TaskUpdateSummary> {
    let outcome = agent
        .task_manager()
        .update_task(&list.to_string(), id, patch)
        .await?;
    Ok(TaskUpdateSummary {
        task: outcome.task,
        updated_fields: outcome.updated_fields,
        from_status: outcome.status_change.map(|(from, _)| from.to_string()),
        to_status: outcome.status_change.map(|(_, to)| to.to_string()),
    })
}

/// 原子认领 list 下首个 `Pending` 且无前置阻塞的任务。
pub async fn claim_task(
    agent: &MinimalAgent,
    list: &str,
    claimer: &str,
) -> HostResult<Option<Task>> {
    Ok(agent
        .task_manager()
        .claim_next_available(&list.to_string(), claimer)
        .await?)
}

/// 物理删除任务文件。
pub async fn delete_task(agent: &MinimalAgent, list: &str, id: TaskId) -> HostResult<()> {
    Ok(agent
        .task_manager()
        .delete_task(&list.to_string(), id)
        .await?)
}

/// 读取任务产出文件内容（非阻塞，未写入返回空串）。
pub async fn get_task_output(agent: &MinimalAgent, list: &str, id: TaskId) -> HostResult<String> {
    let task = agent
        .task_manager()
        .get_task(&list.to_string(), id, false)
        .await?;
    let Some(path) = task.output_path else {
        return Ok(String::new());
    };
    Ok(tokio::fs::read_to_string(path).await.unwrap_or_default())
}

/// 停止进行中的任务（回退为 Pending 并清空 owner）。
pub async fn stop_task(
    agent: &MinimalAgent,
    list: &str,
    id: TaskId,
) -> HostResult<TaskUpdateSummary> {
    let mgr = agent.task_manager();
    let current = mgr.get_task(&list.to_string(), id, false).await?;
    if current.status != TaskStatus::InProgress {
        return Err(HostError {
            msg: format!(
                "stop requires status=in_progress; current status is {}",
                current.status
            ),
        });
    }
    update_task(
        agent,
        list,
        id,
        TaskPatch {
            status: Some(TaskStatus::Pending),
            owner: Some(None),
            ..Default::default()
        },
    )
    .await
}

/// 释放已认领的任务（回退为 Pending 并清空 `claimed_by` / `claimed_at`）。
pub async fn release_task(
    agent: &MinimalAgent,
    list: &str,
    id: TaskId,
) -> HostResult<TaskUpdateSummary> {
    let mgr = agent.task_manager();
    let current = mgr.get_task(&list.to_string(), id, false).await?;
    if current.claimed_by.is_none() {
        return Err(HostError {
            msg: format!("task #{id} is not claimed (nothing to release)"),
        });
    }
    update_task(
        agent,
        list,
        id,
        TaskPatch {
            status: Some(TaskStatus::Pending),
            claimed_by: Some(None),
            claimed_at: Some(None),
            ..Default::default()
        },
    )
    .await
}

/// 列出全部已保存 Team。
pub async fn list_teams(agent: &MinimalAgent) -> HostResult<Vec<TeamFile>> {
    Ok(agent.task_manager().list_teams().await?)
}

/// 新增或更新 Team。
pub async fn upsert_team(agent: &MinimalAgent, team: TeamFile) -> HostResult<()> {
    Ok(agent.task_manager().upsert_team(team).await?)
}

/// 获取单个 Team 详情。
pub async fn get_team(agent: &MinimalAgent, name: &str) -> HostResult<TeamFile> {
    Ok(agent.task_manager().get_team(name).await?)
}

/// 删除 Team 文件（不级联删关联 task）。
pub async fn delete_team(agent: &MinimalAgent, name: &str) -> HostResult<()> {
    Ok(agent.task_manager().delete_team(name).await?)
}

/// 列出全部 Squad。
pub async fn list_squads(agent: &MinimalAgent) -> HostResult<Vec<SquadSpec>> {
    Ok(agent.squad_manager().list_squads().await?)
}

/// 创建或更新 Squad。
pub async fn create_squad(agent: &MinimalAgent, spec: SquadSpec) -> HostResult<()> {
    Ok(agent.squad_manager().create_squad(spec).await?)
}

/// 读取单个 Squad。
pub async fn get_squad(agent: &MinimalAgent, name: &str) -> HostResult<SquadSpec> {
    Ok(agent.squad_manager().get_squad(name).await?)
}

/// 删除 Squad。
pub async fn delete_squad(agent: &MinimalAgent, name: &str) -> HostResult<()> {
    Ok(agent.squad_manager().delete_squad(name).await?)
}

/// Leader 自动认领下一个可执行任务。
pub async fn delegate_next(
    agent: &MinimalAgent,
    name: &str,
    leader_actor_id: &str,
) -> HostResult<Option<Task>> {
    Ok(agent
        .squad_manager()
        .delegate_next(name, leader_actor_id)
        .await?)
}

/// 将任务分配给具体 Squad 成员（`None` 清空分配）。
pub async fn assign_squad_task(
    agent: &MinimalAgent,
    name: &str,
    task_id: u32,
    assignee: Option<String>,
) -> HostResult<Task> {
    Ok(agent
        .squad_manager()
        .assign_task(name, task_id, assignee)
        .await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::MinimalAgent;

    #[tokio::test]
    async fn task_lifecycle_create_claim_stop_and_delete() {
        let agent = MinimalAgent::new_empty();
        let list_id = format!("wave3-test-{}", std::process::id());
        let created = create_task(
            &agent,
            &list_id,
            "编写 Wave 3 服务".into(),
            "下沉任务管理".into(),
            None,
            None,
        )
        .await
        .expect("create");
        let list = list_tasks(&agent, &list_id).await.expect("list");
        assert!(list.iter().any(|t| t.id == created.id));
        let claimed = claim_task(&agent, &list_id, "worker-1")
            .await
            .expect("claim")
            .expect("claimed");
        assert_eq!(claimed.status, TaskStatus::InProgress);
        let stopped = stop_task(&agent, &list_id, claimed.id).await.expect("stop");
        assert_eq!(stopped.task.status, TaskStatus::Pending);
        delete_task(&agent, &list_id, created.id)
            .await
            .expect("delete");
    }
}
