//! 连接与控制面板宿主服务总成。
//!
//! 拆分为 `remote`（SSH 远程 / Tailscale / 只读状态服务器）与 `misc`（Hooks / KMS / SideChannel / OS 沙箱）。

pub mod misc;
pub mod remote;

pub use misc::{
    DreamResult, HookEventInfo, HookInfo, Page, SandboxStatusInfo, SearchResult, SideChannelInfo,
    StartSideChannelResult, WikiInfo, cancel_side_channel, create_wiki, delete_wiki,
    ensure_full_access_network, get_page, get_side_channel, kms_dream, kms_search,
    list_hook_events, list_hooks, list_pages, list_side_channels, list_wikis, sandbox_status,
    save_page, set_sandbox_enabled, set_sandbox_network, start_side_channel, toggle_hook,
};
pub use remote::{
    RemoteConfig, RemoteConfigSnapshot, RemoteHost, RemoteSessionInfo, TailscaleStatus,
    bootstrap_remote_host, get_remote_config, list_remote_hosts, list_remote_sessions, remote_bind,
    remote_connect, remote_disconnect, remove_remote_host, save_remote_host, set_remote_config,
    status_server_hint, status_server_start, status_server_state, status_server_stop,
    tailscale_daemon_command, tailscale_detect, test_remote_host,
};
