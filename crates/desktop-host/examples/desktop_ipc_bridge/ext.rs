//! Memory、Notes、KMS、Permissions/Allowlist、Hooks、Sandbox、Extensions、Telemetry 与 Browser 命令路由。

use std::path::Path;

use serde_json::{Value, json};
use zhuye_desktop_host::services::{
    browser,
    connect::{misc, sandbox},
    lsp, maintenance, mcp, memory, notes, permissions, plugins, skills, telemetry,
};
use zhuye_desktop_host::state::MinimalAgent;

use super::helpers::*;

pub async fn try_dispatch(
    agent: &MinimalAgent,
    cmd: &str,
    args: &Value,
) -> Option<Result<Value, Value>> {
    Some(match cmd {
        // ── Memory / Notes / KMS ────────────────────────────────────────
        "zhuye_list_memory" => {
            let ctx: Option<memory::MemoryContext> =
                match parse_opt_field(args, "expectedContext", "expected_context") {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                };
            to_json_res(memory::list_memory(agent, ctx.as_ref()).await)
        }
        "zhuye_add_memory" => {
            let scope = match req_str(args, "scope", "scope") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let key = match req_str(args, "key", "key") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let value = match req_str(args, "value", "value") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let expected_ctx: Option<memory::MemoryContext> =
                match parse_opt_field(args, "expectedContext", "expected_context") {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                };
            let opts = memory::AddMemoryOptions {
                replace_document: opt_bool(args, "replaceDocument", "replace_document")
                    .unwrap_or(false),
                create_only: opt_bool(args, "createOnly", "create_only").unwrap_or(false),
                expected_context: expected_ctx.as_ref(),
                expected_value: opt_str(args, "expectedValue", "expected_value"),
            };
            to_json_res(memory::add_memory(agent, scope, key, value, opts).await)
        }
        "zhuye_remove_memory" => {
            let scope = match req_str(args, "scope", "scope") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let key = match req_str(args, "key", "key") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let replace_doc =
                opt_bool(args, "replaceDocument", "replace_document").unwrap_or(false);
            let expected_ctx: Option<memory::MemoryContext> =
                match parse_opt_field(args, "expectedContext", "expected_context") {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                };
            let expected_val = opt_str(args, "expectedValue", "expected_value");
            to_json_res(
                memory::remove_memory(
                    agent,
                    scope,
                    key,
                    replace_doc,
                    expected_ctx.as_ref(),
                    expected_val,
                )
                .await,
            )
        }
        "zhuye_list_session_notes" => {
            let id = match parse_thread_id(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(notes::list_session_notes(&id))
        }
        "zhuye_list_note_sessions" => to_json_res(notes::list_note_sessions()),
        "zhuye_kms_list" => to_json_res(misc::list_wikis(agent)),
        "zhuye_kms_create" => {
            let name = match req_str(args, "name", "name") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(misc::create_wiki(
                agent,
                &name,
                opt_str(args, "description", "description"),
            ))
        }
        "zhuye_kms_delete" => {
            let name = match req_str(args, "name", "name") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(misc::delete_wiki(agent, &name))
        }
        "zhuye_kms_save_page" => {
            let wiki = match req_str(args, "wiki", "wiki") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let page = match req_str(args, "page", "page") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let content = match req_str(args, "content", "content") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let title = opt_str(args, "title", "title");
            let tags: Vec<String> = match parse_opt_field(args, "tags", "tags") {
                Ok(v) => v.unwrap_or_default(),
                Err(e) => return Some(Err(e)),
            };
            let create_only = opt_bool(args, "createOnly", "create_only").unwrap_or(false);
            let expected_content = opt_str(args, "expectedContent", "expected_content");
            to_json_res(misc::save_page_with_options(
                agent,
                &wiki,
                &page,
                &content,
                title,
                tags,
                create_only,
                expected_content,
            ))
        }
        "zhuye_kms_get_page" => {
            let wiki = match req_str(args, "wiki", "wiki") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let page = match req_str(args, "page", "page") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(misc::get_page(agent, &wiki, &page))
        }
        "zhuye_kms_list_pages" => {
            let wiki = match req_str(args, "wiki", "wiki") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(misc::list_pages(agent, &wiki))
        }
        "zhuye_kms_search" => {
            let q = match req_str(args, "query", "query") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(misc::kms_search(agent, &q))
        }
        "zhuye_dream" => {
            let insights: Vec<String> = match parse_field(args, "insights", "insights") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let sessions = opt_usize(args, "sessionsAnalyzed", "sessions_analyzed").unwrap_or(0);
            to_json_res(misc::kms_dream(agent, insights, sessions))
        }

        // ── Permissions / Allowlist / Hooks / Sandbox ───────────────────
        "zhuye_list_permission_rules" => {
            to_json_res(permissions::list_permission_rules(agent).await)
        }
        "zhuye_add_permission_rule" => {
            let rule = match parse_field(args, "rule", "rule") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(permissions::add_permission_rule(rule).await)
        }
        "zhuye_load_allowlist" => to_json_res(permissions::load_allowlist()),
        "zhuye_save_allowlist" => {
            let list = match parse_field(args, "list", "list") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(permissions::save_allowlist(list))
        }
        "zhuye_check_allowlist" => {
            let prefix = match req_str(args, "prefix", "prefix") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(permissions::check_allowlist(&prefix))
        }
        "zhuye_list_hooks" => to_json_res(misc::list_hooks(agent)),
        "zhuye_toggle_hook" => {
            let name = match req_str(args, "name", "name") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let enabled = opt_bool(args, "enabled", "enabled").unwrap_or(true);
            to_json_res(misc::toggle_hook(agent, &name, enabled))
        }
        "zhuye_list_hook_events" => ok_json(misc::list_hook_events()),
        "zhuye_sandbox_status" => ok_json(sandbox::sandbox_status(agent)),

        // ── Plugins / Skills / MCP / LSP / Maintenance ──────────────────
        "zhuye_list_plugin_commands" => ok_json(plugins::list_plugin_commands(agent).await),
        "zhuye_list_bundled_plugins" => ok_json(plugins::list_bundled_plugins(agent).await),
        "zhuye_list_plugins" => to_json_res(plugins::list_plugins(agent).await),
        // 仅测试驱动：对齐界面 `query_plugins`，发出 Op::QueryPlugins。
        "zhuye_query_plugins" => to_json_res(plugins::query_plugins(agent).await),
        "zhuye_list_preferences" => {
            ok_json(zhuye_desktop_host::services::preference::list_preferences())
        }
        "zhuye_accept_preference" => {
            let key = match req_str(args, "key", "key") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(zhuye_desktop_host::services::preference::accept_preference(
                &key,
            ))
        }
        "zhuye_save_plugin_config" => {
            let id = match req_str(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let config = args
                .get("config")
                .cloned()
                .unwrap_or_else(|| serde_json::json!({}));
            to_json_res(plugins::save_plugin_config(agent, id, config).await)
        }
        "zhuye_list_marketplaces" => ok_json(plugins::list_marketplaces(agent)),
        "zhuye_toggle_plugin" => {
            let id = match req_str(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let enabled = opt_bool(args, "enabled", "enabled").unwrap_or(true);
            to_json_res(plugins::toggle_plugin(agent, id, enabled).await)
        }
        "zhuye_install_plugin" => {
            let path = match req_str(args, "path", "path") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let mkt = match req_str(args, "marketplace", "marketplace") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let scope = match parse_field(args, "scope", "scope") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(plugins::install_plugin(agent, &path, &mkt, scope).await)
        }
        "zhuye_uninstall_plugin" => {
            let id = match req_str(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let scope = match parse_field(args, "scope", "scope") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(plugins::uninstall_plugin(agent, &id, scope).await)
        }
        "zhuye_browse_marketplace" => {
            let name = match req_str(args, "name", "name") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(plugins::browse_marketplace(&name))
        }
        "zhuye_install_from_marketplace" => {
            let mkt = match req_str(args, "marketplace", "marketplace") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let plugin = match req_str(args, "plugin", "plugin") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(plugins::install_from_marketplace(agent, &mkt, &plugin).await)
        }
        "zhuye_list_skills" => to_json_res(skills::list_skills(agent).await),
        "zhuye_rescan_extensions" => {
            let s = opt_bool(args, "skills", "skills");
            let c = opt_bool(args, "commands", "commands");
            to_json_res(skills::rescan_extensions(agent, s, c).await)
        }
        "zhuye_query_guard_stats" => to_json_res(skills::query_guard_stats(agent).await),
        "zhuye_list_mcp_servers" => to_json_res(mcp::list_mcp_servers(agent).await),
        "zhuye_mcp_catalog" => ok_json(mcp::mcp_catalog()),
        "zhuye_upsert_mcp_server" => {
            let name = match req_str(args, "name", "name") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let entry = match parse_field(args, "entry", "entry") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(mcp::upsert_mcp_server(agent, name, entry).await)
        }
        "zhuye_delete_mcp_server" => {
            let name = match req_str(args, "name", "name") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(mcp::delete_mcp_server(agent, &name).await)
        }
        "zhuye_list_mcp_resources" => ok_json(mcp::list_mcp_resources(agent).await),
        "zhuye_list_mcp_prompts" => ok_json(mcp::list_mcp_prompts(agent).await),
        "zhuye_lsp_status" => ok_json(lsp::lsp_status(agent).await),
        "zhuye_lsp_set_enabled" => {
            let enabled = opt_bool(args, "enabled", "enabled").unwrap_or(true);
            to_json_res(lsp::lsp_set_enabled(agent, enabled).await)
        }
        "zhuye_lsp_warmup" => {
            let path = match req_str(args, "path", "path") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(lsp::lsp_warmup(agent, &path).await)
        }
        "zhuye_lsp_diagnostics" => {
            let path = match req_str(args, "path", "path") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(lsp::lsp_diagnostics(agent, &path).await)
        }
        "zhuye_check_update" => ok_json(maintenance::check_update(env!("CARGO_PKG_VERSION")).await),

        // ── Telemetry / Activity / Traces / Stats / Media / Browser ─────
        "zhuye_list_activity" => {
            let filter: telemetry::ActivityQueryFilter =
                match parse_opt_field(args, "filter", "filter") {
                    Ok(v) => v.unwrap_or_default(),
                    Err(e) => return Some(Err(e)),
                };
            ok_json(telemetry::list_activity(agent, filter))
        }
        "zhuye_search_activity" => {
            let query = match req_str(args, "query", "query") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            ok_json(telemetry::search_activity(agent, &query))
        }
        "zhuye_clear_activity" => {
            telemetry::clear_activity(agent);
            Ok(Value::Null)
        }
        "zhuye_activity_count" => Ok(json!(telemetry::activity_count(agent))),
        "zhuye_session_stats" => {
            let id = match req_str(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(telemetry::session_stats(&id))
        }
        "zhuye_all_model_usage" => ok_json(telemetry::all_model_usage()),
        "zhuye_model_rate_cards" => {
            let models: Vec<String> = match parse_field(args, "models", "models") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            ok_json(telemetry::rate_cards(&models))
        }
        "zhuye_list_traces" => ok_json(telemetry::list_traces(opt_usize(args, "limit", "limit"))),
        "zhuye_get_trace" => {
            let id = match req_str(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(telemetry::get_trace(&id))
        }
        "zhuye_list_span_logs" => {
            ok_json(telemetry::list_span_logs(opt_usize(args, "days", "days")))
        }
        "zhuye_read_span_log" => {
            let day = match req_str(args, "day", "day") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let sid = opt_str(args, "sessionId", "session_id");
            ok_json(telemetry::read_span_log(&day, sid.as_deref()))
        }
        "zhuye_list_media" => {
            let dir = match req_str(args, "dir", "dir") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(telemetry::list_media(Path::new(&dir)))
        }
        "zhuye_image_process" => {
            let spec = match parse_field(args, "spec", "spec") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(telemetry::process_image(&spec))
        }
        "zhuye_media_capabilities" => ok_json(telemetry::media_capabilities()),
        "zhuye_browser_env" => {
            let env = browser::browser_env();
            Ok(json!({
                "executableOverride": env.executable_override,
                "profileDir": env.profile_dir.display().to_string(),
            }))
        }
        "zhuye_browser_status" => match browser::status(agent).await {
            Ok(s) => ok_json(s),
            Err(e) => Err(err_msg(e)),
        },
        _ => return None,
    })
}
