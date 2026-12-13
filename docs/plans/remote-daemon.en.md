# Plan: Remote Daemon, Tailscale Integration & Mobile Blueprint

<p align="center">
  <a href="remote-daemon.md">中文</a> · <b>English</b>
</p>

> **Status**: **Tailscale detection, in-memory remote config, and the read-only HTTP `/status` server are implemented; a standalone long-lived daemon and mobile companion app remain planned work.**
> **Scope**: Consolidates the former headless-daemon and mobile/Tailscale notes into one factual blueprint that separates shipped foundations from unbuilt deliverables.
> **Related**: [ssh-remote.en.md](ssh-remote.en.md) (SSH-based remote sessions wired and enabled in UI); [../architecture/capabilities.en.md](../architecture/capabilities.en.md) §1/§2.

## 1. Shipped Foundation (Code Facts)

The following components are compiled in `zhuye-desktop-host` and `zhuye-desktop` (`gpui`), with the UI surface located in `RemotePageView` (`NavRoute::Remote`, enabled via Settings and Command Palette):

| Component | Location & Responsibility | Current Scope / Limits |
|---|---|---|
| **Tailscale status probe** | `crates/desktop-host/src/domain/tailscale.rs`: `detect()` executes `tailscale status --json=true` (1.5s timeout), parses `dns_name` / `host_name` / `tailnet_name` / IPv4 / IPv6, and derives `suggested_remote_host` (`<dns_name>:4732`); degrades cleanly when uninstalled or stopped | Default constant `DEFAULT_DAEMON_PORT = 4732`; `daemon_command_preview()` emits a preview command string |
| **In-memory remote config** | `crates/desktop-host/src/state/remote_config.rs`: `RemoteConfig` (`host`, `port`, optional `auth_token`, `auto_connect`) and `RemoteStatus` | **In-process memory only** (resets on restart); TOML / OS Keychain persistence not yet added |
| **Read-only HTTP `/status` server** | `crates/desktop-host/src/status_server.rs` (exposed via `services::connect::remote::status_server_*`): `GET /status` serves read-only agent diagnostic JSON with optional `?token=` or `Authorization: Bearer` auth (`401` on mismatch, `404` off-path, `405` non-GET) | Diagnostic read-only snapshot; does not accept `Submission` / `Op` writes |
| **Remote control view** | `crates/gpui/src/ui/connect/{remote_page,remote_daemon}.rs`: `RemotePageView` hosts daemon config fields, Tailscale probe card, `/status` toggle, and SSH remote cards | Enabled in Settings (`Agent -> Remote`) and Command Palette (⌘K `nav.remote`), off primary sidebar chrome |

## 2. Planned Deliverables

### 2.1 Standalone Persistent Daemon & OS Service Packaging

Extend the host runtime from a single GUI-embedded lifecycle into an optional background service running independently of the desktop window:

- **Transport upgrade**: complement SSH stdio `zhuye serve` ([ssh-remote.en.md](ssh-remote.en.md)) with an authenticated TCP / WebSocket listener (over Tailscale WireGuard or TLS + Bearer token) speaking `zhuye_protocol::{Submission, Event}`.
- **Service management**: add OS service templates (`launchd` on macOS, `systemd --user` on Linux, Windows Service), PID/health probing, and detach/reattach semantics so closing the desktop window does not terminate running tasks.
- **Persistence & secret storage**: move `RemoteConfig` out of transient memory into `$ZHUYE_HOME/remote.toml` and store shared auth tokens in OS Keychain storage.

### 2.2 Mobile Companion (iOS / Tablet) Blueprint

1. **Discovery**: connect over Tailscale MagicDNS (`suggested_remote_host`) without public port forwarding or manual dynamic DNS setup.
2. **Read-only telemetry (prototype-ready)**: query `http://<magic-dns>:4732/status?token=...` to check active sessions, model status, and pending approval counts.
3. **Interactive control client (planned)**: connect a lightweight mobile client to the daemon's duplex protocol stream to inspect streamed responses, diffs, and approval takeovers (`ReviewDecision` / `AskUser`) while keeping execution and OS sandboxing pinned on the desktop host.

## 3. Explicit Non-Claims

- No standalone `zhuye daemon` executable exists in this repository today, nor is there a native iOS / Android app codebase or build script.
- The daemon panel and `/status` endpoint inside `RemotePageView` remain in-memory read-only inspection helpers; persistent background daemon service packaging and interactive mobile duplex control are not yet built.
