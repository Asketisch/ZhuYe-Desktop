//! Sessions、Workspaces、Files、Search、Git、Shell、PTY 与 Preview 命令路由。

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Value, json};
use zhuye_desktop_host::domain::session_import::{ImportOptions, ImportSourceKind};
use zhuye_desktop_host::services::{
    export, files, git, preview, pty, search, sessions, shell, workspaces,
};
use zhuye_desktop_host::state::MinimalAgent;

use super::helpers::*;

pub async fn try_dispatch(
    agent: &MinimalAgent,
    cmd: &str,
    args: &Value,
) -> Option<Result<Value, Value>> {
    Some(match cmd {
        // ── Sessions & Export ───────────────────────────────────────────
        "zhuye_create_session" => Ok(json!(sessions::create_session())),
        "zhuye_bind_session" => {
            let id = match parse_thread_id(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(sessions::bind_session(agent, id).await)
        }
        "zhuye_list_sessions" => {
            let ws = opt_str(args, "workspace", "workspace");
            let limit = opt_usize(args, "limit", "limit");
            let offset = opt_usize(args, "offset", "offset");
            to_json_res(sessions::list_sessions(ws.as_deref(), limit, offset))
        }
        "zhuye_rename_session" => {
            let id = match parse_thread_id(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let name = match req_str(args, "newName", "new_name") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(sessions::rename_session(agent, id, &name).await)
        }
        "zhuye_fork_session" => {
            let id = match parse_thread_id(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let branch = opt_str(args, "branch", "branch");
            let up_to = match parse_opt_turn_id(args, "upToTurnId", "up_to_turn_id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(sessions::fork_session(agent, id, branch, up_to).await)
        }
        "zhuye_generate_session_title" => {
            let id = match parse_thread_id(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let force = opt_bool(args, "force", "force");
            to_json_res(sessions::generate_session_title(agent, id, force).await)
        }
        "zhuye_delete_session" => {
            let id = match parse_thread_id(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(sessions::delete_session(agent, id).await)
        }
        "zhuye_archive_session" => {
            let id = match parse_thread_id(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(sessions::archive_session(agent, id).await)
        }
        "zhuye_unarchive_session" => {
            let id = match parse_thread_id(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(sessions::unarchive_session(agent, id).await)
        }
        "zhuye_list_archived_sessions" => {
            let ws = opt_str(args, "workspace", "workspace");
            to_json_res(sessions::list_archived_sessions(ws.as_deref()))
        }
        "zhuye_replay_session" => {
            let id = match parse_thread_id(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(sessions::replay_session_records(id).await)
        }
        "zhuye_export_session" => {
            let id = match parse_thread_id(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(sessions::export_session_json(id).await)
        }
        "zhuye_export_session_markdown" => {
            let id = match parse_thread_id(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(export::export_session_markdown(id).await)
        }
        "zhuye_search_sessions" => {
            let query = match req_str(args, "query", "query") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let limit = opt_usize(args, "limit", "limit");
            to_json_res(sessions::search_sessions(&query, limit).await)
        }

        // ── Workspaces ──────────────────────────────────────────────────
        "zhuye_list_workspaces" => to_json_res(workspaces::list_workspaces(agent)),
        "zhuye_set_workspace" => {
            let path = match req_str(args, "path", "path") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let unhide = opt_bool(args, "unhide", "unhide");
            to_json_res(workspaces::set_workspace(agent, path, unhide).await)
        }
        "zhuye_remove_workspace" => {
            let path = match req_str(args, "path", "path") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(workspaces::remove_workspace(agent, path))
        }
        "zhuye_current_workspace" => Ok(json!(workspaces::current_workspace(agent))),
        // 仅测试驱动：对齐界面无归属会话入口 `clear_workspace`。
        "zhuye_clear_workspace" => to_json_res(workspaces::clear_workspace(agent).await),
        // 仅测试驱动：对齐导入向导的 `import_sessions`，不改变生产界面调用。
        "zhuye_import_sessions" => {
            let paths: Vec<PathBuf> = match parse_field(args, "paths", "paths") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let kind = opt_str(args, "kind", "kind")
                .and_then(|raw| ImportSourceKind::parse(&raw))
                .unwrap_or(ImportSourceKind::Auto);
            to_json_res(
                sessions::import_sessions(
                    Some(agent),
                    paths,
                    kind,
                    ImportOptions::default(),
                    None,
                )
                .await,
            )
        }
        "zhuye_set_workspace_dirs" => {
            let main = match req_str(args, "main", "main") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let additional: Vec<String> = match parse_opt_field(args, "additional", "additional") {
                Ok(v) => v.unwrap_or_default(),
                Err(e) => return Some(Err(e)),
            };
            to_json_res(workspaces::set_workspace_dirs(agent, main, additional).await)
        }
        "zhuye_current_workspace_dirs" => ok_json(workspaces::current_workspace_dirs(agent)),
        "zhuye_reveal_path" => {
            let path = match req_str(args, "path", "path") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(workspaces::reveal_path(&path))
        }

        // ── Files & Search ──────────────────────────────────────────────
        "zhuye_list_dir" => {
            let path = opt_str(args, "path", "path");
            let depth = opt_usize(args, "maxDepth", "max_depth");
            to_json_res(files::list_dir_async(agent, path.as_deref(), depth).await)
        }
        "zhuye_read_file" => {
            let path = match req_str(args, "path", "path") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(files::read_file_async(agent, &path).await)
        }
        "zhuye_write_file" => {
            let path = match req_str(args, "path", "path") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let content = match req_str(args, "content", "content") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(files::write_file_async(agent, &path, &content).await)
        }
        "zhuye_read_image_base64" => {
            let path = match req_str(args, "path", "path") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(files::read_image_base64(&path))
        }
        "zhuye_ingest_upload" => {
            let filename = match req_str(args, "filename", "filename") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let base64 = match req_str(args, "base64", "base64") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(files::ingest_upload(agent, &filename, &base64))
        }
        "zhuye_search_files" => {
            let query = match req_str(args, "query", "query") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let path = opt_str(args, "path", "path");
            let max = opt_usize(args, "maxResults", "max_results");
            let rank: Option<search::SearchRank> = match parse_opt_field(args, "rank", "rank") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(search::search_files_async(agent, &query, path.as_deref(), max, rank).await)
        }

        // ── Git & Worktrees ─────────────────────────────────────────────
        "zhuye_list_worktrees" => to_json_res(git::list_worktrees_async(agent).await),
        "zhuye_create_worktree" => {
            let name = match req_str(args, "name", "name") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let branch = opt_str(args, "branch", "branch");
            let path = opt_str(args, "path", "path");
            to_json_res(
                git::create_worktree_async(agent, &name, branch.as_deref(), path.as_deref()).await,
            )
        }
        "zhuye_remove_worktree" => {
            let path = match req_str(args, "path", "path") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let force = opt_bool(args, "force", "force").unwrap_or(false);
            to_json_res(git::remove_worktree_async(agent, &path, force).await)
        }
        "zhuye_prune_worktrees" => to_json_res(git::prune_worktrees_async(agent).await),
        "zhuye_git_status" => to_json_res(git::git_status_async(agent).await),
        "zhuye_git_diff" => {
            to_json_res(git::git_diff_async(agent, opt_bool(args, "staged", "staged")).await)
        }
        "zhuye_git_log" => {
            to_json_res(git::git_log_async(agent, opt_usize(args, "limit", "limit")).await)
        }
        "zhuye_git_stage" => {
            let paths: Vec<String> = match parse_field(args, "paths", "paths") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(git::git_stage_async(agent, &paths).await)
        }
        "zhuye_git_unstage" => {
            let paths: Vec<String> = match parse_field(args, "paths", "paths") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(git::git_unstage_async(agent, &paths).await)
        }
        "zhuye_git_commit" => {
            let msg = match req_str(args, "message", "message") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(git::git_commit_async(agent, &msg).await)
        }
        "zhuye_git_branches" => to_json_res(git::git_branches_async(agent).await),
        "zhuye_git_checkout" => {
            let branch = match req_str(args, "branch", "branch") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(git::git_checkout_async(agent, &branch).await)
        }
        "zhuye_gh_pr_list" => {
            to_json_res(git::gh_pr_list_async(agent, opt_usize(args, "limit", "limit")).await)
        }

        // ── Shell / PTY / Preview ───────────────────────────────────────
        "zhuye_run_shell" => {
            let cmd_str = match req_str(args, "cmd", "cmd") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let ssh_host = opt_str(args, "sshHost", "ssh_host");
            to_json_res(shell::run_shell(
                agent,
                &cmd_str,
                ssh_host.as_deref(),
                Arc::new(|_| {}),
            ))
        }
        "zhuye_kill_shell" => {
            let sid = match req_str(args, "sessionId", "session_id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            shell::kill_shell(agent, &sid).await;
            Ok(Value::Null)
        }
        "zhuye_list_shell_sessions" => ok_json(shell::list_shell_sessions(agent)),
        "zhuye_pty_start" => {
            let id = match req_str(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let cols = opt_u16(args, "cols", "cols").unwrap_or(80);
            let rows = opt_u16(args, "rows", "rows").unwrap_or(24);
            let ws = agent.workspace();
            to_json_res(pty::pty_start(&ws, id, cols, rows, |_| {}))
        }
        "zhuye_pty_write" => {
            let id = match req_str(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let data = match req_str(args, "data", "data") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(pty::pty_write(&id, data.as_bytes()))
        }
        "zhuye_pty_resize" => {
            let id = match req_str(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let cols = opt_u16(args, "cols", "cols").unwrap_or(80);
            let rows = opt_u16(args, "rows", "rows").unwrap_or(24);
            to_json_res(pty::pty_resize(&id, cols, rows))
        }
        "zhuye_pty_close" => {
            let id = match req_str(args, "id", "id") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(pty::pty_close(&id))
        }
        "zhuye_scan_local_ports" => {
            let ports: Vec<u16> = match parse_opt_field(args, "ports", "ports") {
                Ok(v) => v.unwrap_or_default(),
                Err(e) => return Some(Err(e)),
            };
            let recent = opt_str(args, "recentOutput", "recent_output");
            let extra = recent
                .as_deref()
                .map(preview::extract_ports_from_text)
                .unwrap_or_default();
            ok_json(preview::scan_ports(&ports, &extra))
        }
        _ => return None,
    })
}
