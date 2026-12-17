//! 连接与控制面板宿主服务总成。
//!
//! 拆分为 `remote`（SSH 远程 / Tailscale / 只读状态服务器）、`misc`（Hooks / KMS / SideChannel）
//! 与 `sandbox`（OS 沙箱诊断与策略切换）。

pub mod local_cli;
pub mod misc;
pub mod remote;
pub mod remote_ops;
pub mod sandbox;
pub mod tailscale_mesh;

pub use crate::domain::submodule_cli::{
    BootstrapStrategy, CliPinPolicy, upstream_submodule_version,
};
pub use crate::state::{RemoteTransportKind, TailscalePeerEndpoint};
pub use local_cli::{
    LocalCliRunResult, LocalCliStatus, install_local_cli, local_cli_status, run_local_cli_command,
};
pub use tailscale_mesh::{
    DiscoveredTailscalePeer, TailscaleMeshDiscovery, auto_start_tailscale_server_if_enabled,
    browse_tailscale_peer_dirs, discover_tailscale_mesh, list_tailscale_peer_sessions,
    resolve_tailscale_endpoint, tailscale_resume_session,
};

pub use misc::{
    DreamResult, HookEventInfo, HookInfo, Page, SearchResult, SideChannelInfo,
    StartSideChannelResult, WikiInfo, cancel_side_channel, create_wiki, delete_wiki, get_page,
    get_side_channel, kms_dream, kms_search, list_hook_events, list_hooks, list_pages,
    list_side_channels, list_wikis, save_page, start_side_channel, toggle_hook,
};
pub use remote::{
    RemoteConfig, RemoteConfigSnapshot, RemoteConnectStage, RemoteHost, RemoteSessionInfo,
    TailscalePeerDevice, TailscaleStatus, TailscaleTrustMode, TailscaleUserProfile,
    bootstrap_remote_host, bootstrap_remote_host_with_password,
    bootstrap_remote_host_with_progress, clear_foreground_remote, get_remote_config,
    list_remote_hosts, list_remote_sessions, remote_bind, remote_connect,
    remote_connect_with_password, remote_connect_with_progress, remote_disconnect,
    remove_remote_host, save_remote_host, save_remote_host_full, save_remote_host_with_password,
    set_remote_config, status_server_start, status_server_state, status_server_stop,
    tailscale_daemon_command, tailscale_detect, test_remote_host, test_remote_host_with_password,
};
pub use remote_ops::{
    HostKeyCheckOutcome, HostKeyFingerprint, RemoteDirBrowseListing, RemoteDirEntry,
    RemoteHistorySession, browse_remote_dirs, inspect_remote_host_key,
    list_remote_history_sessions, remote_resume_with_password, remote_resume_with_progress,
    remote_switch_cwd, save_remote_host_options, trust_remote_host_key,
    update_remote_host_default_cwd,
};
pub use sandbox::{
    SandboxStatusInfo, ensure_full_access_network, sandbox_status, set_sandbox_enabled,
    set_sandbox_network, set_sandbox_network_policy, set_sandbox_protect_git,
};
