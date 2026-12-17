# Plan: SSH Remote Development (Desktop Agent Driving a Remote Project)

<p align="center">
  <a href="ssh-remote.md">中文</a> · <b>English</b>
</p>

> **Status**: v2 capabilities (including submodule-pinned & `gh-proxy`-accelerated local/remote CLI provisioning) are factored out into the optional `remote-connect` Sidecar extension (`crates/remote-ipc/` + `crates/remote-host/` / `zhuye-remote-host[.exe]` + standalone `remote-connect` package in `Asketisch/ZhuYe-Plugins`, managed lazily by `crates/desktop-host/src/remote_ext/` so clean desktop installs run zero probes/listeners at startup, and retiring the standalone askpass binary into `zhuye-remote-host` `ZHUYE_ASKPASS_SELF`). When installed & enabled, it provides **upstream `zhuye-agent` submodule version SSOT & `CliPinPolicy`**, **automatic full local `[[model_group]]` & encrypted secret sync**, **first-connect `known_hosts` verification/mismatch blocking modal**, **`zhuye serve --resume` disconnect retention & reconnect**, **async dual-mode remote workspace proxying** across Files / Search / Git / Worktree / Dock / Inspector / Composer `@` mentions, **local `$ZHUYE_HOME/bin/zhuye[.exe]` runner + SSH version-mismatch auto-upgrade & `DesktopRelayFirst` relay**, and **Windows -> Linux hardening**. Verified end to end on `macOS -> Linux`, with a Windows `ssh-windows-e2e` OpenSSH loopback CI job installing upstream GitHub `zhuye` releases + `zhuye-remote-host.exe`.
> **TODO**: physical dual-machine `Windows -> Linux` on-device verification, physical SSH bootstrap check against remote Windows OpenSSH, and reverse `RemoteTool` registration (`Op::RegisterTools`).
> **Goal**: desktop connects over SSH to a remote host where the agent session executes natively (remote `cwd`, remote tool execution, remote rollout persistence) while GPUI consumes the unified event stream unchanged.
> **Related**: [remote-daemon.en.md](remote-daemon.en.md) (isomorphic long-lived daemon / TCP+Tailscale blueprint); [../architecture/capabilities.en.md](../architecture/capabilities.en.md) §1/§2; [../architecture/protocol-bridge.en.md](../architecture/protocol-bridge.en.md).

## 1. Seam Decision

**Session-layer seam**: the remote host runs `zhuye serve` (a long-lived stdio JSONL service, one process per `AgentThread`), and the desktop acts as a protocol client over OpenSSH child-process `stdin/stdout`.

Why other seams were rejected:

- **Tool layer**: built-in filesystem and shell tools target local processes and paths, and OS sandboxes (Seatbelt / Landlock) enforce kernel boundaries locally; tunneling tools across SSH would require virtualizing the entire `ToolContext`.
- **Host path URLization**: `WorkspaceState` / `AgentConfig.workspace` / `ToolContext.workspace` are typed around `PathBuf` end to end; retrofitting `ssh://` URLs would require major upstream engine surgery.

Session-layer advantages: `zhuye-protocol` envelopes are transport-agnostic, `zhuye serve` stdio framing already exists, **v1 needs zero upstream engine changes**, and sandboxing, approvals, rollouts, and memory all execute locally on the remote host with identical semantics.

## 2. Platform Matrix & Remote Bootstrap

| Desktop → Remote | Status | Notes |
|---|---|---|
| macOS → Linux | ✅ Verified on device (v2) | System OpenSSH + bounded ControlMaster; verified `known_hosts` prompt, full `[[model_group]]` sync, remote files/git proxy, and `--resume` end to end |
| Windows → Linux | ✅ Engineered & CI-backed, pending dual-machine device run | `zhuye-remote-host.exe` built-in `ZHUYE_ASKPASS_SELF` + `CREATE_NO_WINDOW` + OpenSSH / Git Bash auto-discovery (standalone askpass binary retired); `windows-latest` CI installs upstream CLI + local extension and exercises real `ssh.exe`, plus `windows_ssh_acceptance.py` for on-device runs |
| macOS/Windows → macOS remote | 🟡 Plausible, unverified on device | Upstream publishes Darwin binaries; bootstrap & POSIX proxy flows apply |
| Any → Windows remote | ⛔ Non-goal | Remote proxy assumes POSIX shell & `zhuye serve` targets |

- **Authentication, host keys & prerequisites**: before any probe/bootstrap/connect/resume/history call, `known_hosts.rs` (`ssh-keygen -F` + `ssh-keyscan` + `ssh-keygen -lf -`) verifies host keys and blocks/prompts on untrusted or mismatched keys before passing secrets via `SSH_ASKPASS`. Passes explicit `UserKnownHostsFile` and `StrictHostKeyChecking=yes`; empty cwd resolves remote `$HOME`; `config_sync.rs` pushes referenced `secret://` entries via stdin (`zhuye secrets set`) and merges all local `[[model_group]]`, `[active]`, `[routing]`, `[context_windows]`, and `[model_discovery]` sections while keeping remote non-model sections and backing up `config.toml.bak`.
- **Submodule pinning & `gh-proxy` local/remote provisioning**: `domain/submodule_cli.rs` embeds `zhuye-agent/Cargo.toml` at compile time (`CliPinPolicy::{SubmodulePinned, SubmoduleStrict, TrackLatest}`, 6 target triples covering Linux `.tar.gz`, macOS `.dmg`, and Windows `.zip`); `services/connect/local_cli.rs` installs & runs `$ZHUYE_HOME/bin/zhuye[.exe]`; over SSH, `BootstrapStrategy::{DesktopRelayFirst, RemoteDirectFirst, RelayOnly}`, `connect_flow.rs`, and `bootstrap_win.rs` automatically install or upgrade mismatched CLIs by downloading & verifying via `gh-proxy.com` / `gh-proxy.org` / `ghfast.top` (using global `DownloadAccelerationOptions` + `cache/remote-cli/`) and relaying packages cleanly over SSH / PowerShell when outbound access is restricted.

## 3. Implemented Code Surface

1. **Extension IPC, Sidecar & host bridge** (`crates/remote-ipc/`, `crates/remote-host/`, `crates/desktop-host/src/{remote_ext,state/remote.rs}`):
   - `crates/remote-host/src/ssh/` implements `transport`, `askpass` (`ZHUYE_ASKPASS_SELF`), `known_hosts`, `config_sync`, `sessions`, `pump`, `workspace_proxy`, `cli_archive` (`.tar.gz` / `.zip` / `.dmg` extraction & cache reuse), `bootstrap`, `bootstrap_win`, `bootstrap_relay`, and `connect_flow` (version check & `DesktopRelayFirst` fallback); the desktop host holds only the lightweight `remote.rs` target slot and communicates over length-prefixed JSON IPC via `remote_ext/`.
   - While `foreground_remote` is bound (including disconnected retention), submissions never fall back silently to local workspaces; `ZHUYE_REMOTE_SSH_BIN` and `ZHUYE_REMOTE_KNOWN_HOSTS` isolate automated tests.
2. **Host services** (`crates/desktop-host/src/services/{plugins/remote_connect,connect/{local_cli,remote,remote_ops},files,search,git}/`):
   - Extension management exposes `remote_connect_status` / `install_remote_connect_via_mirror` (`gh-proxy.com` + `SHA256SUMS.txt`) / `install_remote_connect_local` / enable-disable / uninstall; connect services expose `local_cli_status` / `install_local_cli*` / `run_local_cli_command`, `save_remote_host_full`, `inspect_remote_host_key`, `trust_remote_host_key`, `remote_resume_with_password`, `list_remote_history_sessions`, `remote_switch_cwd`, and `clear_foreground_remote`.
   - `files` / `search` / `git` expose `*_async` dual-mode dispatchers routing over `RemoteTarget::{Ssh, TailscalePeer}` through the extension when enabled.
3. **GPUI views** (`crates/gpui/src/ui/{knowledge/extensions,connect,conversation,settings,workbench,harness,input}/`):
   - When `remote-connect` is not installed/enabled, Sidebar `+` / `⋯` and `WorkspacePicker` hide SSH & Tailscale items and `RemotePageView` directs users to `RemoteConnectCard` in the Extension Center.
   - Once enabled, `RemotePageView` (`mirror_accel_bar`, `remote_local_cli`, `known_hosts_dialog`, `remote_actions`, `remote_history`, `remote_ssh`) exposes the pinned local CLI runner card, `gh-proxy` mirror presets & custom prefix (shared with `Settings`), model sync, custom `ssh` binary, host-key verification dialog, and `--resume` history; `ssh_workspace_dir` shows CLI mismatch warnings.
   - `ChatView` (`chat_remote` / `chat_header`): shows `[SSH · host · cwd]` header pill, disconnected fallback-blocked banner with one-click `--resume` reconnect, and `known_hosts` modal integration.
   - `FilesPageView`, `GitPageView`, `GitWorktreeSection`, `Dock`, `Inspector`, and Composer `@`/branch pickers all consume async dual-mode services; remote file view marks local LSP explicitly disabled, and opening a remote worktree switches remote session `cwd`.

## 4. Follow-ups & Honest Boundaries

- **Workspace panel boundaries**: local LSP servers are not tunneled remotely yet and `FilesPageView` marks them explicitly disabled in remote mode; remote browsing/editing/searching and Git staging/committing/branching/worktrees are all live.
- **Reverse remote tools**: wire `Op::RegisterTools` / `Op::ToolExecutionResponse` / `EventMsg::ToolExecutionRequest` noted in [../architecture/capabilities.en.md](../architecture/capabilities.en.md) §2 so remote agents can invoke desktop-local capabilities explicitly.
- **Sidebar grouping**: optionally surface a dedicated collapsible "Remote" section in the session sidebar.
- **Persistent TCP/TLS daemon evolution**: see [remote-daemon.en.md](remote-daemon.en.md).

## 5. Risks

- Pure key `BatchMode` SSH fails immediately when keys or `known_hosts` are missing (and password mode still requires trusted `known_hosts`); on early exit `askpass.rs` captures `stderr` diagnostics for the UI.
- Each remote session owns an external process boundary; dropped connections must mark the session disconnected in UI and expose rollout-backed recovery.
- The remote `zhuye` CLI requires a configured model group (`~/.zhuye/config.toml`) to launch `zhuye serve`; missing config surfaces directly via early-EOF diagnostics.
