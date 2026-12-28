# Plan: Remote Daemon, Tailscale Integration & Mobile Blueprint

<p align="center">
  <a href="remote-daemon.md">中文</a> · <b>English</b>
</p>

> **Status**: **Same-user Tailscale identity verification (multi-path CLI probe + WHOIS), manual peer IP/host probing, persistent config/secrets (`remote.toml` + `zhuye-secrets`), the multi-route P2P HTTP/WebSocket server (default port `4732`), and cross-desktop shared workspace UI are implemented inside the optional `remote-connect` Sidecar extension (`crates/remote-ipc/` + `crates/remote-host/` + `plugins/remote-connect/`) — clean desktop installs bind zero ports and run zero probes until installed & enabled; the native mobile client is maintained in the sibling repository `Asketisch/ZhuYe-Mobile` (iOS / Android), while standalone OS background service wrappers remain planned work.**
> **Scope**: Documents the shipped Tailscale Desktop-to-Desktop shared workspace architecture alongside future OS daemon packaging and mobile companion plans.
> **Related**: [ssh-remote.en.md](ssh-remote.en.md) (SSH remote sessions & `gh-proxy` CLI provisioning); [../architecture/capabilities.en.md](../architecture/capabilities.en.md) §1/§2.

## 1. Shipped Foundation (Code Facts)

The following components are decoupled into the standalone `remote-connect` Sidecar extension (`crates/remote-ipc/`, `crates/remote-host/` / `zhuye-remote-host[.exe]`, and `plugins/remote-connect/`), managed lazily by `crates/desktop-host/src/{remote_ext,services/plugins/remote_connect}.rs`. When installed and enabled, they surface in `RemotePageView` (`NavRoute::Remote`), the sidebar `+` / `WorkspacePicker` menus, the Tailscale Peer Browser dialog, and `ChatView` (while clean installs expose only `RemoteConnectCard` inside the Extension Center):

| Component | Location & Responsibility | Current Scope / Limits |
|---|---|---|
| **Tailscale same-user identity, Whois & CLI discovery** | `crates/remote-host/src/tailscale/`: discovers `tailscale` CLI across OS paths (incl. macOS `Tailscale.app`), parses `Self.UserID`, `User` profiles, and `Peer` topology (plus candidate IPs/DNS/hostnames and local-node matching); `verify_peer_ip` checks Tailnet CGNAT (`100.64.0.0/10`), Tailscale ULA (`fd7a:115c:a1e0::/48`), and loopback addresses while `tailscale whois --json` enforces `TailscaleTrustMode::{SameUserAuto, SameUserPlusToken, TokenOnly}` | Passwordless auto-trust for matching Tailscale `UserID` by default (configurable to `+ Token` or `TokenOnly`); supports manual peer IP probing when peers do not surface automatically |
| **Persistent remote config & secrets** | `crates/desktop-host/src/state/remote_config.rs`: persists `RemoteConfig` (`port`, `auto_start_daemon`, `share_workspaces`, `allow_remote_write`, `trust_mode`, `manual_peers`, `local_cli_pin_submodule`) to `$ZHUYE_HOME/remote.toml` and `auth_token` in `zhuye-secrets` (`remote.auth_token`) | Starts the Sidecar server automatically only once `remote-connect` is installed, enabled, and `auto_start_daemon` is active |
| **Tailscale P2P HTTP/WS Sidecar server** | `crates/remote-host/src/server/` (with per-instance `SidecarStateInner` isolation): exposes `GET /status`, `/v1/identity`, `/v1/workspaces`, `/v1/fs/browse`, `POST /v1/fs/{list,read,write}`, `/v1/search`, `/v1/git/*`, `/v1/sessions*`, and `GET /v1/ws/{session,pty}`, dispatching host requests back over IPC to `desktop-host` (`HostedSessionPool` / `construct_hosted_thread` and path-scoped `*_at` helpers) so peer GUI foreground state is never altered | Remote writes are gated by `allow_remote_write` & workspace boundary checks; lives in the `zhuye-remote-host` Sidecar rather than a detached OS daemon |
| **Unified `RemoteTarget` routing & P2P client** | `crates/desktop-host/src/{state/remote_target.rs,remote_ext/,services/connect/tailscale_mesh.rs,services/tailscale_pty.rs}` and `crates/remote-host/src/p2p/`: routes `ts:<node_id>` workspaces (`$ZHUYE_HOME/tailscale-peers.json`) seamlessly through `files` / `search` / `git` / PTY / session replay / WS event pumping | Parity with SSH remote workspaces across explorer, Git panel, terminal, and chat turns |
| **GPUI extension card & shared-workspace UI** | `crates/gpui/src/ui/knowledge/extensions/remote_connect_card.rs` (`gh-proxy.com` install/local build/toggle), `ui/connect/{remote_tailscale_mesh,remote_tailscale_peer}.rs`, `ui/harness/dialogs/tailscale_workspace_dialog.rs`, `sidebar_ws_ops.rs`, `workspace_picker.rs`, `chat_remote.rs` | Zero default noise when uninstalled; displays signed-in Tailscale profile, same-user peers, manual IP probe, open workspaces, `TS` workspace badges, and "Add as SSH Host" |

## 2. Planned Deliverables

### 2.1 Standalone Persistent Daemon & OS Service Packaging

Optional detached OS service packaging extending the embedded GUI P2P server:

- **Service management**: add OS service templates (`launchd` on macOS, `systemd --user` on Linux, Windows Service), PID/health probing, and detach/reattach semantics so closing all desktop windows does not stop the P2P listener.
- **Additional transport options**: complement Tailscale WireGuard direct access with optional TLS reverse proxying and finer per-user ACLs when cross-user sharing is desired.

### 2.2 Mobile Companion (iOS / Android)

1. **Discovery & read-only telemetry (server-ready)**: mobile clients over Tailscale MagicDNS can already query `GET /status`, `/v1/identity`, and `/v1/workspaces` for active workspace and model telemetry.
2. **Interactive control client (separate repository)**: the native pure-Rust mobile client is maintained in the sibling repository `Asketisch/ZhuYe-Mobile`, connecting directly to `/v1/ws/session` and `/v1/ws/pty` (`zhuye_protocol::{Submission, Event}`) while keeping execution and OS sandboxing on the desktop host.

## 3. Explicit Non-Claims

- No detached `zhuye daemon` OS service wrapper exists yet (closing the desktop application stops the embedded Tailscale server). The native iOS / Android client codebase and build scripts live in the separate `Asketisch/ZhuYe-Mobile` repository rather than in this repository.
