//! Wave 3 连接与安全控制视图族：
//! - `HooksPageView`（`/hooks` 与设置 `hooks` 档）
//! - `RemotePageView`（`/remote` 与设置 `remote` 档，含 iOS daemon / Tailscale / SSH / 状态服务器）
//! - `SandboxPageView`（`/sandbox` OS 沙箱实时诊断与开关）
//! - `KmsPanelView`（本地 Markdown KMS 知识库检索 / 编辑 / `/dream` 固化）
//! - `SideChannelPanelView`（引擎原生旁路 agent 启动 / 状态 / 取消）

pub mod arena_panel;
pub mod hooks_page;
pub mod kms_panel;
pub(crate) mod known_hosts_dialog;
mod mirror_accel_bar;
mod remote_actions;
mod remote_daemon;
mod remote_history;
mod remote_local_cli;
#[cfg(all(test, feature = "test-support"))]
mod remote_mesh_cli_tests;
mod remote_mobile_card;
mod remote_overview;
pub mod remote_page;
#[cfg(all(test, feature = "test-support"))]
mod remote_page_tests;
#[cfg(all(test, feature = "test-support"))]
mod remote_resume_tests;
mod remote_ssh;
mod remote_ssh_form;
mod remote_tailscale_mesh;
mod remote_tailscale_peer;
pub mod sandbox_page;
#[cfg(all(test, feature = "test-support"))]
mod sandbox_page_tests;
pub mod side_channel_panel;

pub use hooks_page::HooksPageView;
pub use kms_panel::KmsPanelView;
pub use remote_page::RemotePageView;
pub use sandbox_page::SandboxPageView;
pub use side_channel_panel::SideChannelPanelView;
