//! Agents、SubagentSpecs、Tasks、Teams 与 Squads 命令路由。

use serde_json::{Value, json};
use zhuye_desktop_host::services::{agents, orchestration::tasks};
use zhuye_desktop_host::state::MinimalAgent;

use super::helpers::*;

fn task_update_to_json(
    res: Result<tasks::TaskUpdateSummary, zhuye_desktop_host::HostError>,
) -> Result<Value, Value> {
    match res {
        Ok(s) => {
            let status_change = s
                .from_status
                .as_ref()
                .zip(s.to_status.as_ref())
                .map(|(from, to)| json!({ "from": from, "to": to }));
            Ok(json!({
                "task": s.task,
                "updatedFields": s.updated_fields,
                "statusChange": status_change,
            }))
        }
        Err(e) => Err(from_host_err(e)),
    }
}

pub async fn try_dispatch(
    agent: &MinimalAgent,
    cmd: &str,
    args: &Value,
) -> Option<Result<Value, Value>> {
    Some(match cmd {
        // ── Agents & SubagentSpecs ──────────────────────────────────────
        "zhuye_list_agent_defs" => to_json_res(agents::list_agent_defs(agent).await),
        "zhuye_get_agent_def" => {
            let name = match req_str(args, "name", "name") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(agents::get_agent_def(&name))
        }
        "zhuye_save_agent_def" => {
            let def = match parse_field(args, "def", "def") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let create_only = opt_bool(args, "createOnly", "create_only").unwrap_or(false);
            to_json_res(agents::save_agent_def(def, create_only))
        }
        "zhuye_delete_agent_def" => {
            let name = match req_str(args, "name", "name") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(agents::delete_agent_def(&name))
        }
        "zhuye_parse_agent_md" => {
            let text = match req_str(args, "text", "text") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(agents::parse_agent_md(&text))
        }
        "zhuye_get_active_agent" => ok_json(agents::active_agent_info(agent)),
        "zhuye_set_active_agent" => {
            let name = match req_str(args, "name", "name") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(agents::set_active_agent(agent, &name).await)
        }
        "zhuye_list_subagent_specs" => ok_json(agents::list_subagent_specs(agent)),
        "zhuye_get_subagent_spec" => {
            let role = match req_str(args, "role", "role") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(agents::get_subagent_spec(agent, &role))
        }
        "zhuye_save_subagent_spec" => {
            let role = match req_str(args, "role", "role") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let markdown = match req_str(args, "markdown", "markdown") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(agents::save_subagent_spec(agent, &role, &markdown))
        }
        "zhuye_delete_subagent_spec" => {
            let role = match req_str(args, "role", "role") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(agents::delete_subagent_spec(agent, &role))
        }

        // ── Tasks / Teams / Squads ──────────────────────────────────────
        "zhuye_list_tasks" => {
            let list = match req_str(args, "list", "list") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(tasks::list_tasks(agent, &list).await)
        }
        "zhuye_create_task" => {
            let list = match req_str(args, "list", "list") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let subject = match req_str(args, "subject", "subject") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let description = match req_str(args, "description", "description") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let active_form = opt_str(args, "activeForm", "active_form");
            let owner = opt_str(args, "owner", "owner");
            let metadata = args.get("metadata").cloned().unwrap_or_else(|| json!({}));
            match agent
                .task_manager()
                .create_task(&list, subject, description, active_form, owner, metadata)
                .await
            {
                Ok(t) => ok_json(t),
                Err(e) => Err(err_msg(e.to_string())),
            }
        }
        "zhuye_get_task" => {
            let list = match req_str(args, "list", "list") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let id = match parse_field(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(tasks::get_task(agent, &list, id).await)
        }
        "zhuye_update_task" => {
            let list = match req_str(args, "list", "list") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let id = match parse_field(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let patch = match parse_field(args, "patch", "patch") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            task_update_to_json(tasks::update_task(agent, &list, id, patch).await)
        }
        "zhuye_claim_task" => {
            let list = match req_str(args, "list", "list") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let claimer = match req_str(args, "claimer", "claimer") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(tasks::claim_task(agent, &list, &claimer).await)
        }
        "zhuye_delete_task" => {
            let list = match req_str(args, "list", "list") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let id = match parse_field(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(tasks::delete_task(agent, &list, id).await)
        }
        "zhuye_get_task_output" => {
            let list = match req_str(args, "list", "list") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let id = match parse_field(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(tasks::get_task_output(agent, &list, id).await)
        }
        "zhuye_stop_task" => {
            let list = match req_str(args, "list", "list") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let id = match parse_field(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            task_update_to_json(tasks::stop_task(agent, &list, id).await)
        }
        "zhuye_release_task" => {
            let list = match req_str(args, "list", "list") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let id = match parse_field(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            task_update_to_json(tasks::release_task(agent, &list, id).await)
        }
        "zhuye_list_teams" => to_json_res(tasks::list_teams(agent).await),
        "zhuye_upsert_team" => {
            let team = match parse_field(args, "team", "team") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(tasks::upsert_team(agent, team).await)
        }
        "zhuye_get_team" => {
            let name = match req_str(args, "name", "name") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(tasks::get_team(agent, &name).await)
        }
        "zhuye_delete_team" => {
            let name = match req_str(args, "name", "name") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(tasks::delete_team(agent, &name).await)
        }
        "zhuye_list_squads" => to_json_res(tasks::list_squads(agent).await),
        "zhuye_create_squad" => {
            let spec = match parse_field(args, "spec", "spec") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(tasks::create_squad(agent, spec).await)
        }
        "zhuye_get_squad" => {
            let name = match req_str(args, "name", "name") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(tasks::get_squad(agent, &name).await)
        }
        "zhuye_delete_squad" => {
            let name = match req_str(args, "name", "name") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(tasks::delete_squad(agent, &name).await)
        }
        "zhuye_delegate_next" => {
            let name = match req_str(args, "name", "name") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let leader = match req_str(args, "leaderActorId", "leader_actor_id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(tasks::delegate_next(agent, &name, &leader).await)
        }
        "zhuye_assign_squad_task" => {
            let name = match req_str(args, "name", "name") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let task_id = match opt_u32(args, "taskId", "task_id") {
                Some(v) => v,
                None => return Some(Err(err_msg("missing taskId"))),
            };
            let assignee = opt_str(args, "assignee", "assignee");
            to_json_res(tasks::assign_squad_task(agent, &name, task_id, assignee).await)
        }
        _ => return None,
    })
}
