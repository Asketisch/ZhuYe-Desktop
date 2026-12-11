//! Agent 控制、Config、Model、Effort、Prompts 与 RuntimeStatus 命令路由。

use serde_json::{Value, json};
use zhuye_desktop_host::services::{
    agent as agent_svc, config, effort, health, models, prompts, runtime_status,
};
use zhuye_desktop_host::state::MinimalAgent;
use zhuye_protocol::{PlanApprovalChoice, PromptAction, ReviewDecision};

use super::helpers::*;

pub async fn try_dispatch(
    agent: &MinimalAgent,
    cmd: &str,
    args: &Value,
) -> Option<Result<Value, Value>> {
    Some(match cmd {
        "ping" => ok_json(health::ping(env!("CARGO_PKG_VERSION"))),

        // ── Agent Op 控制面 ─────────────────────────────────────────────
        "zhuye_submit" => {
            let sub = args.get("submission").cloned().unwrap_or(Value::Null);
            to_json_res(agent_svc::submit_json(agent, sub).await)
        }
        "zhuye_interrupt" => {
            let child_id = opt_str(args, "childId", "child_id");
            to_json_res(agent_svc::interrupt(agent, child_id).await)
        }
        "zhuye_compact" => {
            let instructions = opt_str(args, "instructions", "instructions");
            to_json_res(agent_svc::compact(agent, instructions).await)
        }
        "zhuye_rewind" => {
            let to_turn_id = opt_str(args, "toTurnId", "to_turn_id");
            to_json_res(agent_svc::rewind(agent, to_turn_id).await)
        }
        "zhuye_shutdown" => to_json_res(agent_svc::shutdown(agent).await),
        "zhuye_tool_approval" => {
            let id = match req_str(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let dec: ReviewDecision = match parse_field(args, "decision", "decision") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(agent_svc::tool_approval(agent, id, dec).await)
        }
        "zhuye_hook_approval" => {
            let id = match req_str(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let dec: ReviewDecision = match parse_field(args, "decision", "decision") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(agent_svc::hook_approval(agent, id, dec).await)
        }
        "zhuye_enter_plan_mode" => {
            let task = match req_str(args, "task", "task") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(agent_svc::enter_plan_mode(agent, task).await)
        }
        "zhuye_exit_plan_mode" => to_json_res(agent_svc::exit_plan_mode(agent).await),
        "zhuye_plan_approval" => {
            let id = match req_str(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let choice: PlanApprovalChoice = match parse_field(args, "choice", "choice") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(agent_svc::plan_approval(agent, id, choice).await)
        }
        "zhuye_ask_user_question_response" => {
            let id = match req_str(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let answers = args.get("answers").cloned().unwrap_or(Value::Null);
            to_json_res(agent_svc::ask_user_question_response(agent, id, answers).await)
        }
        "zhuye_ask_user_input_response" => {
            let id = match req_str(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let text = match req_str(args, "text", "text") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(agent_svc::ask_user_input_response(agent, id, text).await)
        }
        "zhuye_mcp_elicitation_response" => {
            let id = match req_str(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let action = match req_str(args, "action", "action") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let content = args.get("content").cloned().filter(|v| !v.is_null());
            to_json_res(agent_svc::mcp_elicitation_response(agent, id, action, content).await)
        }
        "zhuye_kill_background_task" => {
            let task_id = match req_str(args, "taskId", "task_id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(agent_svc::kill_background_task(agent, task_id).await)
        }
        "zhuye_set_permission_mode" => {
            let mode = match req_str(args, "mode", "mode") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(agent_svc::set_permission_mode(agent, &mode).await)
        }
        "zhuye_cycle_permission_mode" => to_json_res(agent_svc::cycle_permission_mode(agent).await),
        "zhuye_steer" => {
            let items = args.get("items").cloned().unwrap_or(Value::Null);
            let priority = opt_str(args, "priority", "priority");
            to_json_res(agent_svc::steer(agent, items, priority.as_deref()).await)
        }
        "zhuye_query_subagents" => {
            let child_id = opt_str(args, "childId", "child_id");
            to_json_res(agent_svc::query_subagents(agent, child_id).await)
        }
        "zhuye_enter_goal_mode" => {
            let goal = match req_str(args, "goal", "goal") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let verify = opt_str(args, "verifyCommand", "verify_command");
            let budget = opt_u64(args, "tokenBudget", "token_budget");
            to_json_res(agent_svc::enter_goal_mode(agent, goal, verify, budget).await)
        }
        "zhuye_exit_goal_mode" => to_json_res(agent_svc::exit_goal_mode(agent).await),
        "zhuye_goal_snapshot" => ok_json(agent_svc::goal_snapshot(agent)),

        // ── Config & Models & Effort & Prompts ──────────────────────────
        "zhuye_agent_status" => ok_json(config::agent_status(agent)),
        "zhuye_get_config" => to_json_res(config::get_config(agent)),
        "zhuye_get_user_instructions" => to_json_res(config::get_user_instructions()),
        "zhuye_save_user_instructions" => {
            let content = match req_str(args, "content", "content") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(config::save_user_instructions(&content))
        }
        "zhuye_set_menu_locale" => {
            let locale = match req_str(args, "locale", "locale") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(config::persist_menu_locale(agent, &locale).map(|_| ()))
        }
        "zhuye_save_config" => {
            let toml = match req_str(args, "toml", "toml") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(config::save_config(agent, &toml).await)
        }
        "zhuye_set_model" => {
            let group = match req_str(args, "group", "group") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let model = match req_str(args, "model", "model") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let label = opt_str(args, "label", "label");
            to_json_res(config::set_model(agent, group, model, label).await)
        }
        "zhuye_list_tools" => ok_json(config::list_tools(agent)),
        "zhuye_query_plan_quota" => {
            let base_url = match req_str(args, "baseUrl", "base_url") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let api_key = match req_str(args, "apiKey", "api_key") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let check_via = match req_str(args, "checkVia", "check_via") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(config::query_plan_quota(&base_url, &api_key, &check_via).await)
        }
        "zhuye_set_effort" => {
            let level = match req_str(args, "level", "level") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(effort::set_effort(agent, &level).await)
        }
        "zhuye_get_effort" => Ok(json!(effort::get_effort(agent))),
        "zhuye_effort_capability" => ok_json(effort::effort_capability(agent)),
        "zhuye_lookup_model_abilities" => {
            let model_id = match req_str(args, "modelId", "model_id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(models::lookup_model_abilities(&model_id))
        }
        "zhuye_list_provider_models" => {
            let base_url = match req_str(args, "baseUrl", "base_url") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let api_key = match req_str(args, "apiKey", "api_key") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let endpoint = match req_str(args, "endpoint", "endpoint") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(models::list_provider_models(agent, &base_url, &api_key, &endpoint).await)
        }
        "zhuye_test_provider_chat" => {
            let base_url = match req_str(args, "baseUrl", "base_url") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let api_key = match req_str(args, "apiKey", "api_key") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let endpoint = match req_str(args, "endpoint", "endpoint") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let model = match req_str(args, "model", "model") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(models::test_provider_chat(&base_url, &api_key, &endpoint, &model).await)
        }
        "zhuye_credential_pool_status" => ok_json(runtime_status::credential_pool_status(agent)),
        "zhuye_recovery_state" => ok_json(runtime_status::recovery_state(agent)),
        "zhuye_memory_sections" => {
            let expected: Option<zhuye_desktop_host::services::memory::MemoryContext> =
                match parse_opt_field(args, "expectedContext", "expected_context") {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                };
            to_json_res(runtime_status::memory_sections(agent, expected.as_ref()).await)
        }
        "zhuye_config_info" => ok_json(runtime_status::config_info(agent)),
        "zhuye_get_effective_prompt" => ok_json(prompts::get_effective_prompt(agent)),
        "zhuye_prompt_command" => {
            let action: PromptAction = match parse_field(args, "action", "action") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(prompts::prompt_command(agent, action).await)
        }
        _ => return None,
    })
}
