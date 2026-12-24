//! OS 沙箱实时诊断、策略切换与「完全访问（FullAccess）」联动服务。

use serde::Serialize;
use zhuye_sandbox::{
    CommandOrigin, DEFAULT_PROTECTED_ENTRIES, GateDecision, OsSandbox, OsSandboxStatus,
    UntrustedGate, detect_backend,
};

use crate::error::HostResult;
use crate::state::MinimalAgent;

/// OS 沙箱实时诊断快照（综合配置、env 覆盖、不可信来源闸门与平台后端）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxStatusInfo {
    pub enabled: bool,
    pub active: bool,
    pub backend: String,
    pub config_enabled: bool,
    pub allow_network: bool,
    /// `[sandbox].network_allowlist` 出站域名白名单。
    pub network_allowlist: Vec<String>,
    /// `[sandbox].strict_network` 严格 fail-closed 开关。
    pub strict_network: bool,
    /// `[sandbox].protect_git` 配置表态：`None` = 默认（仅 `FullAccess` 回合放开 `.git`），
    /// `Some(true)` = 始终只读保护 `.git`，`Some(false)` = 允许写入工作区 `.git`。
    pub protect_git: Option<bool>,
    /// 非 `FullAccess` 回合下 `.git` 默认是否处于只读保护态。
    pub git_protected_by_default: bool,
    /// 不可信来源闸门（`UntrustedGate`）是否对模型产出的 bash 命令强制启用 OS 沙箱。
    pub untrusted_gate_enforced: bool,
    /// `UntrustedGate::status_line()` 实时诊断文本。
    pub untrusted_gate_status: String,
    pub env_override: Option<String>,
    pub status_line: String,
    /// Agent `bash` 工具调用是否受 OS 沙箱约束（含 `os_level` 主动开启或 `UntrustedGate` 强制）。
    pub agent_bash_sandboxed: bool,
    /// 宿主 `run_shell` 命令是否受 OS 沙箱约束（当前直接以用户权限运行）。
    pub host_shell_sandboxed: bool,
    /// 交互式 PTY 终端是否受 OS 沙箱约束（当前直接以用户权限运行）。
    pub pty_sandboxed: bool,
    /// 沙箱实际作用域说明（避免用户误以为宿主 Shell / PTY 与 Agent bash 口径相同）。
    pub scope_note: String,
    pub protected_entries: Vec<String>,
}

/// 获取当前真实 OS 沙箱开关、网络权限、`.git` 保护策略与不可信来源闸门状态摘要。
pub fn sandbox_status(agent: &MinimalAgent) -> SandboxStatusInfo {
    let (
        config_enabled,
        writable_dirs,
        allow_network,
        network_allowlist,
        strict_network,
        protect_git,
    ) = agent.read_cfg(|guard| {
        (
            crate::domain::sandbox::normalize_os_level(guard.sandbox.os_level),
            guard.sandbox.writable_dirs.clone(),
            guard.sandbox.allow_network,
            guard.sandbox.network_allowlist.clone(),
            guard.sandbox.strict_network,
            guard.sandbox.protect_git,
        )
    });
    let env_override = crate::state::sandbox::env_override();
    let effective = crate::state::sandbox::effective_os_sandbox_enabled(config_enabled);
    let git_protected_by_default = protect_git != Some(false);
    let sandbox = OsSandbox::resolve(Some(config_enabled), writable_dirs, allow_network)
        .with_network_allowlist(network_allowlist.clone(), strict_network)
        .with_allow_git_write(!git_protected_by_default);
    let status = sandbox.status();
    let gate = UntrustedGate::from_env();
    let untrusted_gate_enforced = matches!(
        gate.decide(CommandOrigin::ModelAuthored),
        GateDecision::ForceSandbox
    );
    let active = !matches!(
        status,
        OsSandboxStatus::Disabled | OsSandboxStatus::NoBackend
    );
    let agent_bash_sandboxed = active || untrusted_gate_enforced;
    let backend = match detect_backend() {
        OsSandboxStatus::Seatbelt => "seatbelt",
        OsSandboxStatus::Landlock => "landlock",
        OsSandboxStatus::WindowsJobObject => "windows_job_object",
        OsSandboxStatus::Disabled => "disabled",
        OsSandboxStatus::NoBackend => "none",
    };
    let scope_note = if agent_bash_sandboxed {
        "OS 沙箱仅约束 Agent bash 工具调用；宿主 run_shell 与交互式 PTY 终端直接以用户权限运行，不受上述网络/目录策略限制。"
    } else {
        "当前未对 Agent bash 启用 OS 沙箱；宿主 run_shell 与交互式 PTY 终端同样直接以用户权限运行。"
    };
    SandboxStatusInfo {
        enabled: effective,
        active,
        backend: backend.to_string(),
        config_enabled,
        allow_network,
        network_allowlist,
        strict_network,
        protect_git,
        git_protected_by_default,
        untrusted_gate_enforced,
        untrusted_gate_status: gate.status_line(),
        env_override,
        status_line: sandbox.status_line(),
        agent_bash_sandboxed,
        host_shell_sandboxed: false,
        pty_sandboxed: false,
        scope_note: scope_note.to_string(),
        protected_entries: DEFAULT_PROTECTED_ENTRIES
            .iter()
            .filter(|entry| **entry != ".git" || git_protected_by_default)
            .map(|s| s.to_string())
            .collect(),
    }
}

/// 修改 `[sandbox].os_level` 配置并立即原子落盘、更新内存配置，返回最新状态。
pub async fn set_sandbox_enabled(
    agent: &MinimalAgent,
    enabled: bool,
) -> HostResult<SandboxStatusInfo> {
    crate::state::config_tx::mutate_config(
        agent,
        crate::state::config_tx::ReloadMode::PersistOnly,
        crate::state::config_tx::CatalogSync::ReconcileFromConfig,
        |cfg| {
            cfg.sandbox.os_level = Some(enabled);
            Ok(())
        },
    )
    .await?;
    Ok(sandbox_status(agent))
}

/// 修改 `[sandbox].allow_network` 配置并立即热重绑当前绑定会话线程，使出站网络权限即时生效。
pub async fn set_sandbox_network(
    agent: &MinimalAgent,
    allow: bool,
) -> HostResult<SandboxStatusInfo> {
    crate::state::config_tx::mutate_config_checked(
        agent,
        crate::state::config_tx::ReloadMode::BestEffort,
        crate::state::config_tx::CatalogSync::ReconcileFromConfig,
        |cfg| {
            if cfg.sandbox.allow_network == allow {
                return Ok(crate::state::config_tx::TxStep::Unchanged(()));
            }
            cfg.sandbox.allow_network = allow;
            Ok(crate::state::config_tx::TxStep::Commit(()))
        },
    )
    .await?;
    Ok(sandbox_status(agent))
}

/// 更新 `[sandbox].network_allowlist` 出站域名白名单与 `strict_network` 开关，并热重绑当前会话线程。
pub async fn set_sandbox_network_policy(
    agent: &MinimalAgent,
    network_allowlist: Vec<String>,
    strict_network: bool,
) -> HostResult<SandboxStatusInfo> {
    let cleaned: Vec<String> = network_allowlist
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    crate::state::config_tx::mutate_config_checked(
        agent,
        crate::state::config_tx::ReloadMode::BestEffort,
        crate::state::config_tx::CatalogSync::ReconcileFromConfig,
        |cfg| {
            if cfg.sandbox.network_allowlist == cleaned
                && cfg.sandbox.strict_network == strict_network
            {
                return Ok(crate::state::config_tx::TxStep::Unchanged(()));
            }
            cfg.sandbox.network_allowlist = cleaned;
            cfg.sandbox.strict_network = strict_network;
            Ok(crate::state::config_tx::TxStep::Commit(()))
        },
    )
    .await?;
    Ok(sandbox_status(agent))
}

/// 修改 `[sandbox].protect_git` 配置（`None`=默认随完全访问放开，`Some(true)`=始终只读，`Some(false)`=允许写入）并立即热重绑当前线程。
pub async fn set_sandbox_protect_git(
    agent: &MinimalAgent,
    protect: Option<bool>,
) -> HostResult<SandboxStatusInfo> {
    crate::state::config_tx::mutate_config_checked(
        agent,
        crate::state::config_tx::ReloadMode::BestEffort,
        crate::state::config_tx::CatalogSync::ReconcileFromConfig,
        |cfg| {
            if cfg.sandbox.protect_git == protect {
                return Ok(crate::state::config_tx::TxStep::Unchanged(()));
            }
            cfg.sandbox.protect_git = protect;
            Ok(crate::state::config_tx::TxStep::Commit(()))
        },
    )
    .await?;
    Ok(sandbox_status(agent))
}

/// 在启用或以「完全访问（FullAccess）」提交时，若 `[sandbox].allow_network` 仍为关闭则自动放行并热重绑线程。
pub async fn ensure_full_access_network(agent: &MinimalAgent) -> HostResult<bool> {
    if agent.read_cfg(|c| c.sandbox.allow_network) {
        return Ok(false);
    }
    set_sandbox_network(agent, true).await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_status_reports_defaults_and_untrusted_gate() {
        let agent = MinimalAgent::new_empty_isolated();
        let sb = sandbox_status(&agent);
        assert!(!sb.status_line.is_empty());
        assert!(!sb.allow_network);
        assert_eq!(sb.protect_git, None);
        assert!(sb.git_protected_by_default);
        assert!(!sb.untrusted_gate_status.is_empty());
        assert!(!sb.host_shell_sandboxed);
        assert!(!sb.pty_sandboxed);
        assert!(sb.scope_note.contains("run_shell"));
        assert!(sb.scope_note.contains("PTY"));
        assert!(sb.protected_entries.iter().any(|p| p == ".git"));
    }

    #[tokio::test]
    async fn ensure_full_access_network_rebinds_bound_thread_and_updates_status() {
        let agent = MinimalAgent::new_empty_isolated();
        agent.install_agent_thread().await;
        let sid = zhuye_protocol::ThreadId::new();
        agent.sessions().rebind(&agent, sid, vec![], None).unwrap();

        let thread_before = agent.current_thread().unwrap();
        assert_eq!(thread_before.config().sandbox_network, Some(false));
        assert!(!sandbox_status(&agent).allow_network);

        let changed = ensure_full_access_network(&agent).await.unwrap();
        assert!(changed);
        let thread_after = agent.current_thread().unwrap();
        assert!(!std::sync::Arc::ptr_eq(&thread_before, &thread_after));
        assert_eq!(thread_after.config().sandbox_network, Some(true));
        let st_after = sandbox_status(&agent);
        assert!(st_after.allow_network);
        if cfg!(target_os = "macos") && st_after.active {
            assert!(
                st_after.status_line.contains("网络:允许"),
                "放行出站网络后诊断行应更新: {}",
                st_after.status_line
            );
        }
        assert!(!ensure_full_access_network(&agent).await.unwrap());

        let restricted = set_sandbox_network(&agent, false).await.unwrap();
        assert!(!restricted.allow_network);
        let thread_restricted = agent.current_thread().unwrap();
        assert_eq!(thread_restricted.config().sandbox_network, Some(false));
    }

    #[tokio::test]
    async fn set_sandbox_protect_git_rebinds_thread_and_updates_protected_entries() {
        let agent = MinimalAgent::new_empty_isolated();
        agent.install_agent_thread().await;
        let sid = zhuye_protocol::ThreadId::new();
        agent.sessions().rebind(&agent, sid, vec![], None).unwrap();

        let thread_before = agent.current_thread().unwrap();
        assert_eq!(thread_before.config().sandbox_protect_git, None);

        let allowed = set_sandbox_protect_git(&agent, Some(false)).await.unwrap();
        assert_eq!(allowed.protect_git, Some(false));
        assert!(!allowed.git_protected_by_default);
        assert!(!allowed.protected_entries.iter().any(|p| p == ".git"));
        let thread_after = agent.current_thread().unwrap();
        assert!(!std::sync::Arc::ptr_eq(&thread_before, &thread_after));
        assert_eq!(thread_after.config().sandbox_protect_git, Some(false));

        let locked = set_sandbox_protect_git(&agent, Some(true)).await.unwrap();
        assert_eq!(locked.protect_git, Some(true));
        assert!(locked.git_protected_by_default);
        assert!(locked.protected_entries.iter().any(|p| p == ".git"));
        assert_eq!(
            agent.current_thread().unwrap().config().sandbox_protect_git,
            Some(true)
        );
    }

    #[tokio::test]
    async fn set_sandbox_network_policy_updates_allowlist_and_strict_flag() {
        let agent = MinimalAgent::new_empty_isolated();
        agent.install_agent_thread().await;
        let sid = zhuye_protocol::ThreadId::new();
        agent.sessions().rebind(&agent, sid, vec![], None).unwrap();

        let st = set_sandbox_network_policy(
            &agent,
            vec![
                " api.example.com ".into(),
                "".into(),
                "*.example.org".into(),
            ],
            true,
        )
        .await
        .unwrap();
        assert_eq!(
            st.network_allowlist,
            vec!["api.example.com", "*.example.org"]
        );
        assert!(st.strict_network);
        assert!(
            agent
                .current_thread()
                .unwrap()
                .config()
                .sandbox_strict_network
        );
    }
}
