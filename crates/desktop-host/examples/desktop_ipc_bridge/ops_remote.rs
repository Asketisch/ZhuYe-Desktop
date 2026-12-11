//! Remote、Tailscale 与 StatusServer 命令路由。

use serde_json::Value;
use zhuye_desktop_host::services::connect::remote;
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
            let next = RemoteConfig {
                host: host.trim().to_string(),
                port: opt_u16(args, "port", "port").unwrap_or(4732),
                auth_token: opt_str(args, "authToken", "auth_token")
                    .map(|t| t.trim().to_string())
                    .filter(|t| !t.is_empty()),
                auto_connect: opt_bool(args, "autoConnect", "auto_connect").unwrap_or(false),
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
            to_json_res(remote::save_remote_host(
                name,
                host,
                opt_u16(args, "port", "port"),
                opt_str(args, "user", "user"),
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
                remote::test_remote_host(
                    host,
                    opt_u16(args, "port", "port"),
                    opt_str(args, "user", "user"),
                )
                .await,
            )
        }
        "zhuye_remote_bootstrap" => {
            let host = match req_str(args, "host", "host") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(remote::bootstrap_remote_host(agent, &host).await)
        }
        "zhuye_remote_connect" => {
            let host = match req_str(args, "host", "host") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let cwd = match req_str(args, "cwd", "cwd") {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            to_json_res(remote::remote_connect(agent, &host, &cwd).await)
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
