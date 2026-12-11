//! Schedules、Autopilot、Discussions、Pipelines 与 SideChannel 命令路由。

use std::collections::HashMap;
use std::path::Path;

use serde_json::{Value, json};
use zhuye_desktop_host::services::{connect::misc, orchestration::workflows};
use zhuye_desktop_host::state::MinimalAgent;

use super::helpers::*;

pub async fn try_dispatch(
    agent: &MinimalAgent,
    cmd: &str,
    args: &Value,
) -> Option<Result<Value, Value>> {
    Some(match cmd {
        // ── Schedules / Autopilot / Discussions / Pipelines / SideChannel
        "zhuye_list_schedules" => to_json_res(workflows::list_schedules(agent)),
        "zhuye_add_schedule" => {
            let schedule = match req_str(args, "schedule", "schedule") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let prompt = match req_str(args, "prompt", "prompt") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let name = opt_str(args, "name", "name");
            to_json_res(workflows::create_schedule(agent, &schedule, &prompt, name))
        }
        "zhuye_update_schedule" => {
            let id = match req_str(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let schedule = opt_str(args, "schedule", "schedule");
            let prompt = opt_str(args, "prompt", "prompt");
            let name = opt_str(args, "name", "name");
            let enabled = opt_bool(args, "enabled", "enabled");
            to_json_res(workflows::update_schedule(
                agent,
                &id,
                schedule.as_deref(),
                prompt.as_deref(),
                name.as_deref(),
                enabled,
            ))
        }
        "zhuye_remove_schedule" => {
            let id = match req_str(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(workflows::remove_schedule(agent, &id))
        }
        "zhuye_get_schedule_status" => to_json_res(workflows::schedule_status(agent)),
        "zhuye_get_autopilot_config" => to_json_res(workflows::get_autopilot_config(agent)),
        "zhuye_update_autopilot_config" => {
            let cfg = match parse_field(args, "config", "config") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(workflows::save_autopilot_config(agent, &cfg))
        }
        "zhuye_autopilot_history" => to_json_res(workflows::list_autopilot_history(agent)),
        "zhuye_list_discussions" => {
            let id = opt_str(args, "discussionId", "discussion_id");
            to_json_res(workflows::list_discussions(id.as_deref()))
        }
        "zhuye_run_discussion" => {
            let path = match req_str(args, "configPath", "config_path") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(workflows::run_discussion(agent, Path::new(&path)).await)
        }
        "zhuye_cancel_discussions" => Ok(json!(workflows::cancel_discussions(agent))),
        "zhuye_run_team_pipeline" => {
            let team = match req_str(args, "teamName", "team_name") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let topic = match req_str(args, "topic", "topic") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(workflows::run_team_pipeline(agent, &team, &topic).await)
        }
        "zhuye_run_pipeline" => {
            let path = match req_str(args, "configPath", "config_path") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let topic = match req_str(args, "topic", "topic") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let policy = opt_str(args, "failurePolicy", "failure_policy");
            let inputs: HashMap<String, String> = match parse_opt_field(args, "inputs", "inputs") {
                Ok(v) => v.unwrap_or_default(),
                Err(e) => return Some(Err(e)),
            };
            to_json_res(
                workflows::run_pipeline(agent, Path::new(&path), &topic, policy.as_deref(), inputs)
                    .await,
            )
        }
        "zhuye_validate_pipeline" => {
            let src = match req_str(args, "tomlSrc", "toml_src") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(workflows::validate_pipeline(agent, &src).await)
        }
        "zhuye_list_pipeline_configs" => ok_json(workflows::list_pipeline_configs()),
        "zhuye_save_pipeline_config" => {
            let name = match req_str(args, "name", "name") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let src = match req_str(args, "tomlSrc", "toml_src") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(workflows::save_pipeline_config(agent, &name, &src).await)
        }
        "zhuye_start_side_channel" => {
            let name = match req_str(args, "agentName", "agent_name") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let prompt = match req_str(args, "prompt", "prompt") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(misc::start_side_channel(agent, name, prompt).await)
        }
        "zhuye_cancel_side_channel" => {
            let id = match req_str(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(misc::cancel_side_channel(agent, &id).await)
        }
        "zhuye_list_side_channels" => to_json_res(misc::list_side_channels(agent).await),
        "zhuye_get_side_channel" => {
            let id = match req_str(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(misc::get_side_channel(agent, &id).await)
        }
        _ => return None,
    })
}
