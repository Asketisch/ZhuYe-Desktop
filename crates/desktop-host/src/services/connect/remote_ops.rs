//! SSH 远程进阶宿主服务：`known_hosts` 指纹核验/信任、主机选项保存、`--resume` 恢复、历史枚举与目录切换。

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;
pub use crate::state::remote::known_hosts::{HostKeyCheckOutcome, HostKeyFingerprint};
pub use crate::state::remote::sessions::RemoteHistorySession;
pub use crate::state::remote::{RemoteConnectStage, RemoteHost};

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
    let existing_entry = hosts
        .iter()
        .find(|h| h.name == name_trimmed)
        .cloned();
    let existing_has_pw = existing_entry.as_ref().is_some_and(|h| h.has_password);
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
        auto_upgrade_cli: existing_entry.as_ref().is_none_or(|h| h.auto_upgrade_cli),
        bootstrap_strategy: existing_entry
            .as_ref()
            .map(|h| h.bootstrap_strategy)
            .unwrap_or_default(),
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

/// 使用 `zhuye serve --resume <sid>` 恢复已断开或历史远端会话并设为前台（缺失 `zhuye` 时自动安装）。
pub async fn remote_resume_with_password(
    agent: &MinimalAgent,
    host_name: String,
    sid: String,
    cwd: Option<String>,
    password: Option<String>,
) -> HostResult<String> {
    remote_resume_with_progress(agent, host_name, sid, cwd, password, None).await
}

/// 同 [`remote_resume_with_password`]，支持推送建连与自动安装进度阶段。
pub async fn remote_resume_with_progress(
    agent: &MinimalAgent,
    host_name: String,
    sid: String,
    cwd: Option<String>,
    password: Option<String>,
    progress_tx: Option<&tokio::sync::mpsc::UnboundedSender<RemoteConnectStage>>,
) -> HostResult<String> {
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
    if crate::state::parse_tailscale_peer_key(&host_name).is_some() {
        let ep = crate::state::tailscale_remote::resolve_endpoint(agent, &host_name)
            .await
            .ok_or_else(|| HostError {
                msg: format!("Tailscale 节点端点未找到或已离线: {host_name}"),
            })?;
        let resumed = crate::state::tailscale_remote::connect_or_resume_with_progress(
            agent,
            &ep,
            &target_cwd,
            Some(&sid),
            progress_tx,
        )
        .await
        .map_err(HostError::from)?;
        crate::state::remote::bind_foreground_remote(agent, &resumed).await;
        return Ok(resumed);
    }
    let entry = find_host(&host_name)?;
    let pw = load_pw(&entry, password);
    let resumed_sid = crate::state::remote::connect_or_resume_with_progress(
        agent,
        &entry,
        &target_cwd,
        pw.as_deref(),
        Some(&sid),
        progress_tx,
    )
    .await
    .map_err(HostError::from)?;
    crate::state::remote::bind_foreground_remote(agent, &resumed_sid).await;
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

/// 远端目录列表单条子目录项（供 SSH 连接后工作区目录选择器展示）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDirEntry {
    pub name: String,
    pub path: String,
}

/// 远端目录浏览结果（含规范化当前路径、上级目录、排序子目录清单与远端 `zhuye` 状态探测）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDirBrowseListing {
    pub current_dir: String,
    pub parent_dir: Option<String>,
    pub dirs: Vec<RemoteDirEntry>,
    /// 远端是否已检测到 `zhuye` 可执行文件（旧 stub 未输出对应标记时为 `None`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zhuye_installed: Option<bool>,
    /// 远端 OS 与架构摘要（如 `"Linux aarch64"`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_platform: Option<String>,
    /// 远端已安装的 `zhuye` 版本号。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zhuye_version: Option<String>,
    /// 桌面侧 submodule 预期 `zhuye` 版本号。
    pub submodule_version: String,
    /// 远端已有 `zhuye` 但与 submodule 版本不匹配（建议升级）。
    pub needs_cli_upgrade: bool,
}

fn normalize_posix_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed == "/" {
        return "/".to_string();
    }
    let collapsed = if let Some(rest) = trimmed.strip_prefix("//") {
        format!("/{}", rest.trim_start_matches('/'))
    } else {
        trimmed.to_string()
    };
    let no_trail = collapsed.trim_end_matches('/');
    if no_trail.is_empty() && collapsed.starts_with('/') {
        "/".to_string()
    } else {
        no_trail.to_string()
    }
}

pub(crate) fn compute_parent_dir(cur: &str) -> Option<String> {
    if cur == "/" || cur.is_empty() {
        return None;
    }
    if let Some((parent, _)) = cur.rsplit_once('/') {
        if parent.is_empty() {
            Some("/".to_string())
        } else {
            Some(parent.to_string())
        }
    } else {
        None
    }
}

/// 解析 SSH 远端目录探测脚本 stdout（提取 `__ZHUYE_PWD__`、`__ZHUYE_DIR__`、`__ZHUYE_CLI__` 与 `__ZHUYE_SYS__` 行）。
pub(crate) fn parse_remote_browse_output(stdout: &str) -> Result<RemoteDirBrowseListing, String> {
    let mut current_dir = String::new();
    let mut dirs = Vec::new();
    let mut zhuye_installed = None;
    let mut remote_platform = None;
    let mut zhuye_version = None;
    for line in stdout.lines() {
        let trimmed = line.trim_end_matches('\r');
        if let Some(pwd) = trimmed.strip_prefix("__ZHUYE_PWD__\t") {
            let norm = normalize_posix_path(pwd);
            if !norm.is_empty() {
                current_dir = norm;
            }
            continue;
        }
        if let Some(flag) = trimmed.strip_prefix("__ZHUYE_CLI__\t") {
            zhuye_installed = match flag.trim() {
                "1" => Some(true),
                "0" => Some(false),
                _ => zhuye_installed,
            };
            continue;
        }
        if let Some(ver_raw) = trimmed.strip_prefix("__ZHUYE_CLI_VER__\t") {
            zhuye_version = crate::domain::submodule_cli::parse_cli_version_output(ver_raw);
            continue;
        }
        if let Some(sys_raw) = trimmed.strip_prefix("__ZHUYE_SYS__\t") {
            let mut parts = sys_raw.splitn(2, '\t');
            let os = parts.next().unwrap_or("").trim();
            let arch = parts.next().unwrap_or("").trim();
            if !os.is_empty() && os != "unknown" {
                let label = if !arch.is_empty() && arch != "unknown" {
                    format!("{os} {arch}")
                } else {
                    os.to_string()
                };
                remote_platform = Some(label);
            }
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("__ZHUYE_DIR__\t") {
            let mut parts = rest.splitn(2, '\t');
            let name = parts.next().unwrap_or("").trim();
            let full = parts.next().unwrap_or("").trim();
            if name.is_empty() || matches!(name, "." | "..") || full.is_empty() {
                continue;
            }
            dirs.push(RemoteDirEntry {
                name: name.to_string(),
                path: normalize_posix_path(full),
            });
        }
    }
    if current_dir.is_empty() {
        return Err("未能解析远端当前目录".to_string());
    }
    dirs.sort_by(|a, b| {
        let a_dot = a.name.starts_with('.');
        let b_dot = b.name.starts_with('.');
        a_dot
            .cmp(&b_dot)
            .then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
            .then_with(|| a.name.cmp(&b.name))
    });
    let parent_dir = compute_parent_dir(&current_dir);
    let submodule_version = crate::domain::submodule_cli::upstream_submodule_version().to_string();
    let needs_cli_upgrade = zhuye_installed == Some(true)
        && zhuye_version.as_deref().is_some_and(|v| {
            !crate::domain::submodule_cli::is_cli_version_compatible(v, &submodule_version)
        });
    Ok(RemoteDirBrowseListing {
        current_dir,
        parent_dir,
        dirs,
        zhuye_installed,
        remote_platform,
        zhuye_version,
        submodule_version,
        needs_cli_upgrade,
    })
}

/// 浏览已保存 SSH 主机上的任意目录与子目录列表（`path = None` / 空 / `"~"` 默认定位远端 `$HOME`）。
pub async fn browse_remote_dirs(
    host_name: &str,
    path: Option<String>,
    password: Option<String>,
) -> HostResult<RemoteDirBrowseListing> {
    let req = path.as_deref().map(str::trim).unwrap_or("");
    if req.chars().any(|c| matches!(c, '\0' | '\n' | '\r')) {
        return Err(HostError {
            msg: "目录路径包含非法控制字符".into(),
        });
    }
    let entry = find_host(host_name)?;
    let pw = load_pw(&entry, password);
    let script = format!(
        "req={}\n\
         if [ -z \"$req\" ] || [ \"$req\" = \"~\" ]; then\n\
           target=\"$HOME\"\n\
         else\n\
           case \"$req\" in\n\
             \"~/\"*) target=\"$HOME/${{req#\\~/}}\" ;;\n\
             *) target=\"$req\" ;;\n\
           esac\n\
         fi\n\
         cur=$(cd -P -- \"$target\" 2>/dev/null && pwd -P) || {{ echo \"无法进入远端目录: $target\" >&2; exit 42; }}\n\
         printf '__ZHUYE_PWD__\\t%s\\n' \"$cur\"\n\
         prefix=\"$cur\"; [ \"$cur\" = \"/\" ] && prefix=\"\"\n\
         for d in \"$prefix\"/* \"$prefix\"/.[!.]* \"$prefix\"/..?*; do\n\
           [ -d \"$d\" ] || continue\n\
           name=$(basename -- \"$d\")\n\
           printf '__ZHUYE_DIR__\\t%s\\t%s\\n' \"$name\" \"$d\"\n\
         done | head -n 300\n\
         {}\n\
         if command -v zhuye >/dev/null 2>&1; then printf '__ZHUYE_CLI__\\t1\\n'; v=$(zhuye --version 2>/dev/null | head -n 1 || true); [ -n \"$v\" ] && printf '__ZHUYE_CLI_VER__\\t%s\\n' \"$v\"; else printf '__ZHUYE_CLI__\\t0\\n'; fi\n\
         printf '__ZHUYE_SYS__\\t%s\\t%s\\n' \"$(uname -s 2>/dev/null || echo unknown)\" \"$(uname -m 2>/dev/null || echo unknown)\"\n",
        crate::state::remote::sh_quote(req),
        crate::state::remote::REMOTE_PATH_PRELUDE,
    );
    let out = crate::state::remote::workspace_proxy::run_remote_ws_cmd(
        &entry,
        pw.as_deref(),
        &script,
        None,
        std::time::Duration::from_secs(15),
    )
    .await
    .map_err(HostError::from)?;
    if !out.success {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(HostError {
            msg: if stderr.is_empty() {
                format!("浏览远端目录失败（退出码 {:?}）", out.code)
            } else {
                stderr
            },
        });
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_remote_browse_output(&stdout).map_err(HostError::from)
}

/// 更新已保存远程主机的 `default_cwd`（在用户在目录浏览器中选定工作区后持久化记忆）。
pub fn update_remote_host_default_cwd(host_name: &str, cwd: &str) -> HostResult<()> {
    let trimmed = cwd.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let mut hosts = crate::state::remote::load_hosts();
    if let Some(entry) = hosts.iter_mut().find(|h| h.name == host_name) {
        entry.default_cwd = Some(trimmed.to_string());
        crate::state::remote::save_hosts(&hosts).map_err(HostError::from)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "remote_ops_tests.rs"]
mod tests;
