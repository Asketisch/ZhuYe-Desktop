# Plan: Remote Daemon, Tailscale Integration & Mobile Blueprint

<p align="center">
  <a href="remote-daemon.md">中文</a> · <b>English</b>
</p>

> **Status**: **Same-user Tailscale identity verification, persistent config/secrets (`remote.toml` + `zhuye-secrets`), the multi-route P2P HTTP/WebSocket desktop server (default port `4732`), and cross-desktop shared workspace UI are implemented; standalone OS background service wrappers and native mobile apps remain planned work.**
> **Scope**: Documents the shipped Tailscale Desktop-to-Desktop shared workspace architecture alongside future OS daemon packaging and mobile companion plans.
> **Related**: [ssh-remote.en.md](ssh-remote.en.md) (SSH remote sessions & `gh-proxy` CLI provisioning); [../architecture/capabilities.en.md](../architecture/capabilities.en.md) §1/§2.

## 1. Shipped Foundation (Code Facts)

The following components are compiled in `zhuye-desktop-host` and `zhuye-desktop` (`gpui`), surfaced in `RemotePageView` (`NavRoute::Remote`), the sidebar `+` / `WorkspacePicker` menus, the Tailscale Peer Browser dialog, and `ChatView`:

| Component | Location & Responsibility | Current Scope / Limits |
|---|---|---|
| **Tailscale same-user identity & Whois verification** | `crates/desktop-host/src/domain/{tailscale,tailscale_whois}.rs`: parses `Self.UserID`, `User` profiles, and `Peer` topology; `verify_peer_ip` checks Tailnet CGNAT (`100.64.0.0/10`), Tailscale ULA (`fd7a:115c:a1e0::/48`), and loopback addresses while `tailscale whois --json` enforces `TailscaleTrustMode::{SameUserAuto, SameUserPlusToken, TokenOnly}` | Passwordless auto-trust for matching Tailscale `UserID` by default (configurable to `+ Token` or `TokenOnly`) |
| **Persistent remote config & secrets** | `crates/desktop-host/src/state/remote_config.rs`: persists `RemoteConfig` (`port`, `auto_start_daemon`, `share_workspaces`, `allow_remote_write`, `trust_mode`, `local_cli_pin_submodule`) to `$ZHUYE_HOME/remote.toml` and `auth_token` in `zhuye-secrets` (`remote.auth_token`) | Auto-starts the Tailscale server right after `AgentThread` installation when `auto_start_daemon` is enabled on a running Tailnet |
| **Tailscale P2P HTTP/WS host server** | `crates/desktop-host/src/tailscale_server/` (with `status_server.rs` facade): exposes `GET /status`, `/v1/identity`, `/v1/workspaces`, `/v1/fs/browse`, `POST /v1/fs/{list,read,write}`, `/v1/search`, `/v1/git/*`, `/v1/sessions*`, and `GET /v1/ws/{session,pty}` backed by isolated `HostedSessionPool` / `construct_hosted_thread` and path-scoped `*_at` helpers so peer GUI foreground state is never altered | Remote writes are gated by `allow_remote_write` & workspace boundary checks; lives inside the desktop process rather than a detached OS daemon |
| **Unified `RemoteTarget` routing & P2P client** | `crates/desktop-host/src/state/{remote_target.rs,tailscale_remote/}`, `services/connect/tailscale_mesh.rs`, `services/tailscale_pty.rs`: routes `ts:<node_id>` workspaces (`$ZHUYE_HOME/tailscale-peers.json`) seamlessly through `files` / `search` / `git` / PTY / session replay / WS event pumping (covered by a dual-`MinimalAgent` loopback E2E test) | Parity with SSH remote workspaces across explorer, Git panel, terminal, and chat turns |
| **GPUI shared-workspace UI** | `crates/gpui/src/ui/connect/remote_tailscale_mesh.rs`, `ui/harness/dialogs/tailscale_workspace_dialog.rs`, `sidebar_ws_{ops,row}.rs`, `workspace_picker.rs`, `chat_remote.rs` | Displays signed-in Tailscale profile, same-user peers & open workspaces, `TS` workspace badges, directory browser modal, and one-click "Add as SSH Host" |

## 2. Planned Deliverables

### 2.1 Standalone Persistent Daemon & OS Service Packaging

Optional detached OS service packaging extending the embedded GUI P2P server:

- **Service management**: add OS service templates (`launchd` on macOS, `systemd --user` on Linux, Windows Service), PID/health probing, and detach/reattach semantics so closing all desktop windows does not stop the P2P listener.
- **Additional transport options**: complement Tailscale WireGuard direct access with optional TLS reverse proxying and finer per-user ACLs when cross-user sharing is desired.

### 2.2 Mobile Companion (iOS / Tablet) Blueprint

1. **Discovery & read-only telemetry (server-ready)**: mobile clients over Tailscale MagicDNS can already query `GET /status`, `/v1/identity`, and `/v1/workspaces` for active workspace and model telemetry.
2. **Interactive control client (endpoints ready, native app unbuilt)**: a lightweight mobile client can connect directly to `/v1/ws/session` (`zhuye_protocol::{Submission, Event}`) to render streamed responses, diffs, and approval prompts while keeping execution and OS sandboxing on the desktop host.

## 3. Explicit Non-Claims

- No detached `zhuye daemon` OS service wrapper exists yet (closing the desktop application stops the embedded Tailscale server), nor is there a native iOS / Android client codebase or build script in this repository.
