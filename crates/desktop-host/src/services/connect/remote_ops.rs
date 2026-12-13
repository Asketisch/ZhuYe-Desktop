//! SSH 远程进阶宿主服务：`known_hosts` 指纹核验/信任、主机选项保存、`--resume` 恢复、历史枚举与目录切换。

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;
pub use crate::state::remote::RemoteHost;
pub use crate::state::remote::known_hosts::{HostKeyCheckOutcome, HostKeyFingerprint};
pub use crate::state::remote::sessions::RemoteHistorySession;

fn find_host(host_name: &str) -> HostResult<RemoteHost> {
    crate::state::remote::load_hosts()
        .into_iter()
        .find(|h| h.name == host_name)
        .ok_or_else(|| HostError {
            msg: format!("远程主机不存在: {host_name}"),
        })
}

fn load_pw(entry: &RemoteHost, explicit: Option<String>) -> Option<String> {
    if let Some(pw) = explicit.filter(|s| !s.trim_end_matches(['\r', '\n']).is_empty()) {
        return Some(pw);
    }
    if entry.has_password {
        return crate::state::remote::askpass::load_ssh_password(&entry.name);
    }
    None
}

/// 更新已保存主机的扩展配置（模型同步开关 / 默认工作目录 / 自定义 ssh 路径）并支持可选密码更新。
#[allow(clippy::too_many_arguments)]
pub fn save_remote_host_options(
    name: String,
    host: String,
    port: Option<u16>,
    user: Option<String>,
    password: Option<String>,
    sync_local_models: bool,
    default_cwd: Option<String>,
    ssh_bin: Option<String>,
) -> HostResult<Vec<RemoteHost>> {
    let name_trimmed = name.trim().to_string();
    let valid_host = crate::state::remote::validate_ssh_target(&host)
        .map_err(|msg| HostError { msg })?
        .to_string();
    if name_trimmed.is_empty() {
        return Err(HostError {
            msg: "name 与 host 不能为空".into(),
        });
    }
    let clean_user = match user.map(|u| u.trim().to_string()).filter(|u| !u.is_empty()) {
        Some(u) => Some(
            crate::state::remote::validate_ssh_user(&u)
                .map_err(|msg| HostError { msg })?
                .to_string(),
        ),
        None => None,
    };
    let mut hosts = crate::state::remote::load_hosts();
    let existing_has_pw = hosts
        .iter()
        .find(|h| h.name == name_trimmed)
        .is_some_and(|h| h.has_password);
    let clean_pw = password
        .as_deref()
        .map(|s| s.trim_end_matches(['\r', '\n']))
        .filter(|s| !s.is_empty());
    let has_password = if let Some(pw) = clean_pw {
        crate::state::remote::askpass::store_ssh_password(&name_trimmed, pw)
            .map_err(HostError::from)?;
        true
    } else {
        existing_has_pw
    };
    let entry = RemoteHost {
        name: name_trimmed,
        host: valid_host,
        port: port.unwrap_or(22),
        user: clean_user,
        has_password,
        sync_local_models,
        default_cwd: default_cwd
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        ssh_bin: ssh_bin
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
    };
    match hosts.iter_mut().find(|h| h.name == entry.name) {
        Some(slot) => *slot = entry,
        None => hosts.push(entry),
    }
    crate::state::remote::save_hosts(&hosts).map_err(HostError::from)?;
    Ok(hosts)
}

/// 预检目标主机在 `known_hosts` 中的公钥信任状态。
pub async fn inspect_remote_host_key(
    host_name: Option<String>,
    host: String,
    port: Option<u16>,
    ssh_bin: Option<String>,
) -> HostResult<HostKeyCheckOutcome> {
    let valid_host = crate::state::remote::validate_ssh_target(&host)
        .map_err(|msg| HostError { msg })?
        .to_string();
    let saved = host_name.as_deref().and_then(|n| find_host(n).ok());
    let entry = RemoteHost {
        name: host_name.unwrap_or_else(|| "probe".into()),
        host: valid_host,
        port: port.or(saved.as_ref().map(|h| h.port)).unwrap_or(22),
        ssh_bin: ssh_bin
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| saved.and_then(|h| h.ssh_bin)),
        ..Default::default()
    };
    crate::state::remote::known_hosts::inspect_host_key(&entry)
        .await
        .map_err(HostError::from)
}

/// 将用户确认后的 SSH 主机公钥行原子写入 `known_hosts`。
pub fn trust_remote_host_key(
    host: String,
    port: Option<u16>,
    raw_lines: Vec<String>,
) -> HostResult<String> {
    let valid_host = crate::state::remote::validate_ssh_target(&host)
        .map_err(|msg| HostError { msg })?
        .to_string();
    let entry = RemoteHost {
        host: valid_host,
        port: port.unwrap_or(22),
        ..Default::default()
    };
    crate::state::remote::known_hosts::trust_host_key_lines(&entry, &raw_lines)
        .map_err(HostError::from)
}

/// 使用 `zhuye serve --resume <sid>` 恢复已断开或历史远端会话并设为前台。
pub async fn remote_resume_with_password(
    agent: &MinimalAgent,
    host_name: String,
    sid: String,
    cwd: Option<String>,
    password: Option<String>,
) -> HostResult<String> {
    let entry = find_host(&host_name)?;
    let pw = load_pw(&entry, password);
    let existing_cwd = crate::state::remote::active_sessions(agent)
        .await
        .into_iter()
        .find(|s| s.sid == sid)
        .map(|s| s.cwd)
        .unwrap_or_default();
    let target_cwd = cwd
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or(existing_cwd);
    let resumed_sid = crate::state::remote::connect_or_resume_with_password(
        agent,
        &entry,
        &target_cwd,
        pw.as_deref(),
        Some(&sid),
    )
    .await
    .map_err(HostError::from)?;
    crate::state::remote::set_foreground_remote(agent, Some(resumed_sid.clone()));
    Ok(resumed_sid)
}

/// 列举远端主机 `$ZHUYE_HOME/sessions/` 下的近期历史主会话。
pub async fn list_remote_history_sessions(
    host_name: &str,
    limit: Option<usize>,
    password: Option<String>,
) -> HostResult<Vec<RemoteHistorySession>> {
    let entry = find_host(host_name)?;
    let pw = load_pw(&entry, password);
    let kh = crate::state::remote::known_hosts::ensure_host_trusted_for_cli(&entry)
        .await
        .map_err(HostError::from)?;
    crate::state::remote::sessions::fetch_remote_history_sessions(
        &entry,
        pw.as_deref(),
        kh,
        limit.unwrap_or(25),
    )
    .await
    .map_err(HostError::from)
}

/// 将指定远程会话工作目录切换至目标远端路径（如 Worktree 目录）。
pub async fn remote_switch_cwd(agent: &MinimalAgent, sid: &str, new_cwd: String) -> HostResult<()> {
    let trimmed = new_cwd.trim();
    if trimmed.is_empty() {
        return Err(HostError {
            msg: "远端目标路径不能为空".into(),
        });
    }
    if crate::state::remote::update_session_cwd(agent, sid, trimmed.to_string()).await {
        Ok(())
    } else {
        Err(HostError {
            msg: format!("远程会话不存在: {sid}"),
        })
    }
}
