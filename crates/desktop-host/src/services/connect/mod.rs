//! 连接与控制面板宿主服务总成。
//!
//! 拆分为 `remote`（远程扩展门控 / Config / Tailscale P2P / 统一会话 / 状态服务）、
//! `remote_ssh`（SSH 主机注册表 / 指纹核验 / 目录浏览 / bootstrap / `--resume`）、
//! `local_cli`（本机 CLI 安装运行）、`misc` 与 `sandbox`。

pub mod local_cli;
pub mod misc;
pub mod remote;
pub mod remote_ssh;
pub mod sandbox;

pub use crate::domain::submodule_cli::{
    BootstrapStrategy, CliPinPolicy, upstream_submodule_version,
};
pub use crate::state::{RemoteTransportKind, TailscalePeerEndpoint};
pub use local_cli::{
    LocalCliRunResult, LocalCliStatus, install_local_cli, local_cli_status, run_local_cli_command,
};
pub use misc::{
    DreamResult, HookEventInfo, HookInfo, Page, SearchResult, SideChannelInfo,
    StartSideChannelResult, WikiInfo, cancel_side_channel, create_wiki, delete_wiki, get_page,
    get_side_channel, kms_dream, kms_search, list_hook_events, list_hooks, list_pages,
    list_side_channels, list_wikis, save_page, start_side_channel, toggle_hook,
};
pub use remote::{
    DiscoveredTailscalePeer, LiveSessionSummary, QrMatrix, RemoteConfig, RemoteConfigSnapshot,
    RemoteConnectStage, RemoteExtensionHealth, RemoteHost, RemoteSessionInfo,
    RemoteWorkspaceSessionEntry, TailscaleMeshDiscovery, TailscalePeerDevice, TailscaleStatus,
    TailscaleTrustMode, TailscaleUserProfile, browse_tailscale_peer_dirs, clear_foreground_remote,
    discover_tailscale_mesh, encode_qr, fetch_tailscale_peer_snapshot, get_remote_config,
    is_remote_extension_ready, list_remote_sessions, list_remote_workspace_sessions,
    list_tailscale_peer_live_sessions, list_tailscale_peer_sessions, probe_manual_tailscale_peer,
    remote_bind, remote_connect, remote_connect_with_password, remote_connect_with_progress,
    remote_disconnect, remote_extension_health, resolve_tailscale_endpoint, set_remote_config,
    status_server_start, status_server_state, status_server_stop, sync_remote_extension_runtime,
    tailscale_daemon_command, tailscale_detect, tailscale_resume_session,
};
pub use remote_ssh::{
    HostKeyCheckOutcome, HostKeyFingerprint, RemoteDirBrowseListing, RemoteDirEntry,
    RemoteHistorySession, bootstrap_remote_host, bootstrap_remote_host_with_password,
    bootstrap_remote_host_with_progress, browse_remote_dirs, inspect_remote_host_key,
    list_remote_history_sessions, list_remote_hosts, remote_resume_with_password,
    remote_resume_with_progress, remote_switch_cwd, remove_remote_host, save_remote_host,
    save_remote_host_full, save_remote_host_options, save_remote_host_with_password,
    test_remote_host, test_remote_host_with_password, trust_remote_host_key,
    update_remote_host_default_cwd,
};
pub use sandbox::{
    SandboxStatusInfo, ensure_full_access_network, sandbox_status, set_sandbox_enabled,
    set_sandbox_network, set_sandbox_network_policy, set_sandbox_protect_git,
};
