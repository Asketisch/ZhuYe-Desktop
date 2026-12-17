//! Remote、Tailscale 与 StatusServer 命令路由。

use serde_json::Value;
use zhuye_desktop_host::services::connect::{self, remote};
use zhuye_desktop_host::state::{MinimalAgent, RemoteConfig};

use super::helpers::*;

pub async fn try_dispatch(
    agent: &MinimalAgent,
    cmd: &str,
    args: &Value,
) -> Option<Result<Value, Value>> {
    Some(match cmd {
        "zhuye_get_remote_config" => ok_json(remote::get_remote_config(agent)),
        "zhuye_update_remote_config" => {
            let host = match req_str(args, "host", "host") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let prev = agent.remote_config();
            let next = RemoteConfig {
                host: host.trim().to_string(),
                port: opt_u16(args, "port", "port").unwrap_or(4732),
                auth_token: opt_str(args, "authToken", "auth_token")
                    .map(|t| t.trim().to_string())
                    .filter(|t| !t.is_empty()),
                auto_connect: opt_bool(args, "autoConnect", "auto_connect").unwrap_or(false),
                ..prev
            };
            ok_json(remote::set_remote_config(agent, next))
        }
        "zhuye_tailscale_status" => ok_json(remote::tailscale_detect().await),
        "zhuye_tailscale_daemon_command_preview" => {
            ok_json(remote::tailscale_daemon_command().await)
        }
        "zhuye_remote_hosts" => ok_json(remote::list_remote_hosts()),
        "zhuye_remote_host_save" => {
            let name = match req_str(args, "name", "name") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let host = match req_str(args, "host", "host") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(remote::save_remote_host_with_password(
                name,
                host,
                opt_u16(args, "port", "port"),
                opt_str(args, "user", "user"),
                opt_str(args, "password", "password"),
            ))
        }
        "zhuye_remote_host_remove" => {
            let name = match req_str(args, "name", "name") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(remote::remove_remote_host(&name))
        }
        "zhuye_remote_test" => {
            let host = match req_str(args, "host", "host") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(
                remote::test_remote_host_with_password(
                    opt_str(args, "name", "name"),
                    host,
                    opt_u16(args, "port", "port"),
                    opt_str(args, "user", "user"),
                    opt_str(args, "password", "password"),
                )
                .await,
            )
        }
        "zhuye_remote_bootstrap" => {
            let host = match req_str(args, "host", "host") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(
                remote::bootstrap_remote_host_with_password(
                    agent,
                    &host,
                    opt_str(args, "password", "password"),
                )
                .await,
            )
        }
        "zhuye_remote_host_save_options" => {
            let name = match req_str(args, "name", "name") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let host = match req_str(args, "host", "host") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(connect::save_remote_host_options(
                name,
                host,
                opt_u16(args, "port", "port"),
                opt_str(args, "user", "user"),
                opt_str(args, "password", "password"),
                opt_bool(args, "syncLocalModels", "sync_local_models").unwrap_or(true),
                opt_str(args, "defaultCwd", "default_cwd"),
                opt_str(args, "sshBin", "ssh_bin"),
            ))
        }
        "zhuye_remote_inspect_host_key" => {
            let host = match req_str(args, "host", "host") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(
                connect::inspect_remote_host_key(
                    opt_str(args, "name", "name"),
                    host,
                    opt_u16(args, "port", "port"),
                    opt_str(args, "sshBin", "ssh_bin"),
                )
                .await,
            )
        }
        "zhuye_remote_trust_host_key" => {
            let host = match req_str(args, "host", "host") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let lines: Vec<String> = match parse_field(args, "rawLines", "raw_lines") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(connect::trust_remote_host_key(
                host,
                opt_u16(args, "port", "port"),
                lines,
            ))
        }
        "zhuye_remote_connect" => {
            let host = match req_str(args, "host", "host") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let cwd = opt_str(args, "cwd", "cwd").unwrap_or_default();
            to_json_res(
                remote::remote_connect_with_password(
                    agent,
                    &host,
                    &cwd,
                    opt_str(args, "password", "password"),
                )
                .await,
            )
        }
        "zhuye_remote_resume" => {
            let host = match req_str(args, "host", "host") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let sid = match req_str(args, "sid", "sid") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(
                connect::remote_resume_with_password(
                    agent,
                    host,
                    sid,
                    opt_str(args, "cwd", "cwd"),
                    opt_str(args, "password", "password"),
                )
                .await,
            )
        }
        "zhuye_remote_history" => {
            let host = match req_str(args, "host", "host") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(
                connect::list_remote_history_sessions(
                    &host,
                    opt_usize(args, "limit", "limit"),
                    opt_str(args, "password", "password"),
                )
                .await,
            )
        }
        "zhuye_remote_switch_cwd" => {
            let sid = match req_str(args, "sid", "sid") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let cwd = match req_str(args, "cwd", "cwd") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(connect::remote_switch_cwd(agent, &sid, cwd).await)
        }
        "zhuye_remote_bind" => {
            let sid = match req_str(args, "sid", "sid") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(remote::remote_bind(agent, &sid).await)
        }
        "zhuye_remote_disconnect" => {
            let sid = match req_str(args, "sid", "sid") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(remote::remote_disconnect(agent, &sid).await)
        }
        "zhuye_remote_sessions" => ok_json(remote::list_remote_sessions(agent).await),
        "zhuye_status_server_start" => {
            to_json_res(remote::status_server_start(agent, opt_u16(args, "port", "port")).await)
        }
        "zhuye_status_server_stop" => {
            remote::status_server_stop().await;
            Ok(Value::Null)
        }
        "zhuye_status_server_state" => ok_json(remote::status_server_state()),
        _ => return None,
    })
}
