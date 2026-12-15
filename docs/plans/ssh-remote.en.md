# Plan: SSH Remote Development (Desktop Agent Driving a Remote Project)

<p align="center">
  <a href="ssh-remote.md">中文</a> · <b>English</b>
</p>

> **Status**: v2 capabilities are implemented in pure Rust `desktop-host` and `gpui` (all v1 capabilities plus **automatic full local `[[model_group]]` & encrypted secret sync** into remote `~/.zhuye/`, **first-connect `known_hosts` host-key verification / mismatch-blocking modal**, **`zhuye serve --resume` disconnect retention, remote history & one-click reconnect**, **async dual-mode remote workspace proxying** across Files / Search / Git / Worktree / Dock / Inspector / Composer `@` mentions with explicit remote local-LSP disabled notice and remote worktree `cwd` switching, and **Windows -> Linux hardening** with standalone `zhuye-ssh-askpass`, `ZHUYE_ASKPASS_SELF` portable fallback, `CREATE_NO_WINDOW`, explicit `UserKnownHostsFile`, and OpenSSH / Git Bash auto-discovery). Verified end to end on `macOS -> Linux`, with a Windows `ssh-windows-e2e` OpenSSH loopback CI job installing upstream GitHub `zhuye` releases.
> **TODO**: physical dual-machine `Windows -> Linux` on-device verification, dedicated sidebar "Remote" group, and reverse `RemoteTool` registration (`Op::RegisterTools`).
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
| Windows → Linux | ✅ Engineered & CI-backed, pending dual-machine device run | Native `zhuye-ssh-askpass.exe` + `ZHUYE_ASKPASS_SELF` fallback + `CREATE_NO_WINDOW` + OpenSSH / Git Bash auto-discovery; `windows-latest` CI installs upstream CLI and exercises real `ssh.exe`, plus `windows_ssh_acceptance.py` for on-device runs |
| macOS/Windows → macOS remote | 🟡 Plausible, unverified on device | Upstream publishes Darwin binaries; bootstrap & POSIX proxy flows apply |
| Any → Windows remote | ⛔ Non-goal | Remote proxy assumes POSIX shell & `zhuye serve` targets |

- **Authentication, host keys & prerequisites**: before any probe/bootstrap/connect/resume/history call, `known_hosts.rs` (`ssh-keygen -F` + `ssh-keyscan` + `ssh-keygen -lf -`) verifies host keys and blocks/prompts on untrusted or mismatched keys before passing secrets via `SSH_ASKPASS`. Passes explicit `UserKnownHostsFile` and `StrictHostKeyChecking=yes`; empty cwd resolves remote `$HOME`; `config_sync.rs` pushes referenced `secret://` entries via stdin (`zhuye secrets set`) and merges all local `[[model_group]]`, `[active]`, `[routing]`, `[context_windows]`, and `[model_discovery]` sections while keeping remote non-model sections and backing up `config.toml.bak`.
- **No-sudo auto & manual remote bootstrap**: `crates/desktop-host/src/state/remote/bootstrap.rs`, `bootstrap_relay.rs`, and `connect_flow.rs` coordinate seamless remote CLI provisioning—`browse_remote_dirs` probes remote `zhuye` presence and OS/arch alongside directory listing, `connect_or_resume_with_progress` injects `REMOTE_PATH_PRELUDE` (so `~/.local/bin` is always resolvable under `sh -lc`) and automatically triggers bootstrap whenever `zhuye` is missing (`not found` / exit 127). The POSIX sh installer respects `DownloadAccelerationOptions` to prioritize `gh-proxy.com` for `SHA256SUMS.txt` + Linux `.tar.gz` / macOS `.dmg` (`hdiutil attach`) checksum-verified installs under `~/.local/bin` (falling back to `releases.atom` / `/releases/latest` redirect / GitHub API), and if the remote host lacks internet access or `curl`/`wget` (exit 6/7), `bootstrap_relay.rs` transparently downloads & verifies via local `gh-proxy.com` and streams the package over SSH `stdin`.

## 3. Implemented Code Surface

1. **Host state & transport** (`crates/desktop-host/src/state/remote.rs`, `crates/desktop-host/src/state/remote/`):
   - Submodules: `transport` (cross-platform `ssh`/`ssh-keygen`/`ssh-keyscan` lookup, `CREATE_NO_WINDOW`, `< 100`-byte Unix ControlMaster, `REMOTE_PATH_PRELUDE`), `askpass` (Unix `0o700` script + Windows `zhuye-ssh-askpass.exe` preserving shell metacharacters), `known_hosts` (fingerprint inspection, mismatch block, atomic trust writes), `config_sync` (full `[[model_group]]` + `zhuye secrets set` stdin sync), `sessions` (`RemoteConnState::{Connected, Disconnected}`, remote `sessions/**/*.jsonl` enumeration & rollout replay), `pump` (disconnect retention emitting `TurnAborted` + `Error(remote_ssh_disconnected)`), `workspace_proxy` (POSIX canonical containment & command execution), `bootstrap` & `bootstrap_relay` (`gh-proxy.com` installer + desktop SSH stdin relay fallback), and `connect_flow` (stage updates and auto-bootstrap retry).
   - While `foreground_remote` is bound (including disconnected retention), submissions never fall back silently to local workspaces; `ZHUYE_REMOTE_SSH_BIN` and `ZHUYE_REMOTE_KNOWN_HOSTS` isolate automated tests.
2. **Host services** (`crates/desktop-host/src/services/{connect/{remote,remote_ops},files,search,git}/`):
   - Connect services add `save_remote_host_options`, `inspect_remote_host_key`, `trust_remote_host_key`, `remote_resume_with_password`, `list_remote_history_sessions`, `remote_switch_cwd`, and `clear_foreground_remote`.
   - `files` / `search` / `git` expose `*_async` dual-mode dispatchers that transparently proxy via SSH when `foreground_remote_target` is active.
3. **GPUI views** (`crates/gpui/src/ui/{connect,conversation,workbench,harness,input}/`):
   - `RemotePageView` (`known_hosts_dialog`, `remote_actions`, `remote_history`, `remote_ssh`): exposes `sync_local_models`, custom `ssh` path, empty `$HOME` cwd default, first-connect host-key verification dialog, and remote session history + `--resume`.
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
