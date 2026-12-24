//! Remote、Tailscale 与 StatusServer 命令路由。

use serde_json::Value;
use zhuye_desktop_host::services::{
    connect::{self, remote},
    plugins,
};
use zhuye_desktop_host::state::{MinimalAgent, RemoteConfig};

use super::helpers::*;

pub async fn try_dispatch(
    agent: &MinimalAgent,
    cmd: &str,
    args: &Value,
) -> Option<Result<Value, Value>> {
    Some(match cmd {
        "zhuye_remote_connect_status" => ok_json(plugins::remote_connect_status(agent).await),
        "zhuye_remote_connect_install_local" => {
            let src = opt_str(args, "sourcePath", "source_path");
            let path = src.as_deref().map(std::path::Path::new);
            let auto_enable = opt_bool(args, "autoEnable", "auto_enable").unwrap_or(true);
            to_json_res(plugins::install_remote_connect_local(agent, path, auto_enable).await)
        }
        "zhuye_get_remote_config" => ok_json(remote::get_remote_config(agent)),
        "zhuye_update_remote_config" => {
            let host = match req_str(args, "host", "host") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let prev = agent.remote_config();
            let trust_mode = match opt_str(args, "trustMode", "trust_mode")
                .map(|s| s.trim().to_ascii_lowercase())
                .as_deref()
            {
                Some("token-only" | "token_only") => remote::TailscaleTrustMode::TokenOnly,
                Some("same-user-plus-token" | "same_user_plus_token") => {
                    remote::TailscaleTrustMode::SameUserPlusToken
                }
                Some("same-user-auto" | "same_user_auto") => {
                    remote::TailscaleTrustMode::SameUserAuto
                }
                Some(other) => {
                    return Some(Err(serde_json::Value::String(format!(
                        "invalid trustMode: {other}"
                    ))));
                }
                None => prev.trust_mode,
            };
            let next = RemoteConfig {
                host: host.trim().to_string(),
                port: opt_u16(args, "port", "port").unwrap_or(4732),
                auth_token: opt_str(args, "authToken", "auth_token")
                    .map(|t| t.trim().to_string())
                    .filter(|t| !t.is_empty()),
                auto_connect: opt_bool(args, "autoConnect", "auto_connect").unwrap_or(false),
                share_workspaces: opt_bool(args, "shareWorkspaces", "share_workspaces")
                    .unwrap_or(prev.share_workspaces),
                trust_mode,
                ..prev
            };
            ok_json(remote::set_remote_config(agent, next))
        }
        "zhuye_tailscale_status" => to_json_res(remote::tailscale_detect(agent).await),
        "zhuye_tailscale_daemon_command_preview" => {
            to_json_res(remote::tailscale_daemon_command(agent).await)
        }
        "zhuye_remote_hosts" => to_json_res(connect::list_remote_hosts(agent).await),
        "zhuye_remote_host_save" => {
            let name = match req_str(args, "name", "name") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let host = match req_str(args, "host", "host") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(
                connect::save_remote_host_with_password(
                    agent,
                    name,
                    host,
                    opt_u16(args, "port", "port"),
                    opt_str(args, "user", "user"),
                    opt_str(args, "password", "password"),
                )
                .await,
            )
        }
        "zhuye_remote_host_remove" => {
            let name = match req_str(args, "name", "name") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(connect::remove_remote_host(agent, &name).await)
        }
        "zhuye_remote_test" => {
            let host = match req_str(args, "host", "host") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(
                connect::test_remote_host_with_password(
                    agent,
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
                connect::bootstrap_remote_host_with_password(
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
            let sync_local_models =
                opt_bool(args, "syncLocalModels", "sync_local_models").unwrap_or(true);
            let port = opt_u16(args, "port", "port");
            let user = opt_str(args, "user", "user");
            let password = opt_str(args, "password", "password");
            let default_cwd = opt_str(args, "defaultCwd", "default_cwd");
            let ssh_bin = opt_str(args, "sshBin", "ssh_bin");
            if let Some(auto_upgrade) = opt_bool(args, "autoUpgradeCli", "auto_upgrade_cli") {
                let entry = connect::RemoteHost {
                    name,
                    host,
                    port: port.unwrap_or(22),
                    user,
                    sync_local_models,
                    default_cwd,
                    ssh_bin,
                    auto_upgrade_cli: auto_upgrade,
                    ..Default::default()
                };
                to_json_res(connect::save_remote_host_full(agent, entry, password).await)
            } else {
                to_json_res(
                    connect::save_remote_host_options(
                        agent,
                        name,
                        host,
                        port,
                        user,
                        password,
                        sync_local_models,
                        default_cwd,
                        ssh_bin,
                    )
                    .await,
                )
            }
        }
        "zhuye_remote_inspect_host_key" => {
            let host = match req_str(args, "host", "host") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(
                connect::inspect_remote_host_key(
                    agent,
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
            to_json_res(
                connect::trust_remote_host_key(agent, host, opt_u16(args, "port", "port"), lines)
                    .await,
            )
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
                    agent,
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
            remote::status_server_stop(agent).await;
            Ok(Value::Null)
        }
        "zhuye_status_server_state" => ok_json(remote::status_server_state(agent)),
        _ => return None,
    })
}
