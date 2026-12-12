# Plan: SSH Remote Development (Desktop Agent Driving a Remote Project)

<p align="center">
  <a href="ssh-remote.md">中文</a> · <b>English</b>
</p>

> **Status**: v1 core loop is implemented in pure Rust `desktop-host` and `gpui` (host registry + SSH login-shell transport + handshake + foreground-slot submit routing + event pump + disconnect cleanup + one-click remote `zhuye` CLI bootstrap), with L3 end-to-end tests using stub `ssh` (`ZHUYE_REMOTE_SSH_BIN`). Currently **controlled-hidden** in nav and Settings UI pending real-device SSH acceptance.
> **TODO**: on-device acceptance (`macOS -> Linux` and `Windows -> Linux`); follow-up increments (reverse `RemoteTool` registration, remote files/git panels, sidebar "Remote" group, `serve --resume` on switch-back, first-connect `known_hosts` guidance).
> **Goal**: desktop connects over SSH to a remote host where the agent session executes natively (remote `cwd`, remote tool execution, remote rollout persistence) while GPUI consumes the unified event stream unchanged.
> **Related**: [remote-daemon.en.md](remote-daemon.en.md) (isomorphic long-lived daemon / TCP+Tailscale blueprint); [../architecture/capabilities.en.md](../architecture/capabilities.en.md) §2 ("Intentionally Unwired or Controlled-Hidden"); [../architecture/protocol-bridge.en.md](../architecture/protocol-bridge.en.md).

## 1. Seam Decision

**Session-layer seam**: the remote host runs `zhuye serve` (a long-lived stdio JSONL service, one process per `AgentThread`), and the desktop acts as a protocol client over OpenSSH child-process `stdin/stdout`.

Why other seams were rejected:

- **Tool layer**: built-in filesystem and shell tools target local processes and paths, and OS sandboxes (Seatbelt / Landlock) enforce kernel boundaries locally; tunneling tools across SSH would require virtualizing the entire `ToolContext`.
- **Host path URLization**: `WorkspaceState` / `AgentConfig.workspace` / `ToolContext.workspace` are typed around `PathBuf` end to end; retrofitting `ssh://` URLs would require major upstream engine surgery.

Session-layer advantages: `zhuye-protocol` envelopes are transport-agnostic, `zhuye serve` stdio framing already exists, **v1 needs zero upstream engine changes**, and sandboxing, approvals, rollouts, and memory all execute locally on the remote host with identical semantics.

## 2. Platform Matrix & Remote Bootstrap

| Desktop → Remote | Status | Notes |
|---|---|---|
| macOS → Linux | ✅ Primary target | System OpenSSH; key auth + remote `zhuye` (one-click bootstrap available) |
| Windows → Linux | 🟡 Usable with extra prerequisites | Windows OpenSSH client is optional (override with `ZHUYE_REMOTE_SSH_BIN`, e.g., Git's `ssh`); passphrase keys require `ssh-agent` |
| macOS/Windows → macOS remote | 🟡 Plausible, unverified on device | Upstream publishes Darwin binaries; bootstrap workflow also applies |
| Any → Windows remote | ⛔ Non-goal | Unsupported and unverified |

- **Shared prerequisites**: always uses `ssh -o BatchMode=yes -o ConnectTimeout=10` key authentication (interactive passwords are unsupported); **`known_hosts` must already contain the target host** before the first connection so BatchMode does not fail on host-key prompts.
- **No-sudo remote bootstrap**: `crates/desktop-host/src/state/remote/bootstrap.rs` streams a POSIX sh installer over `ssh` (all probes/launches execute via login shell `sh -lc` so `~/.local/bin` is on `PATH`), resolves OS/arch, installs the upstream release binary under `~/.local/bin`, and verifies its version.

## 3. Implemented Code Surface

1. **Host state & transport** (`crates/desktop-host/src/state/remote.rs`, `crates/desktop-host/src/state/remote/`):
   - `RemoteManager` tracks active `RemoteSessionHandle` instances (child process, `stdin`, async event pump, `CancellationToken`).
   - Host registry persists in `$ZHUYE_HOME/remote-hosts.json` via `zhuye_config::paths::data_path(&["remote-hosts.json"])`, keeping upstream `ZhuyeConfig` schema untouched.
   - When `foreground_remote` is set, `submit` / `submit_op` serialize `Submission` frames to remote `zhuye serve` `stdin`; remote `stdout` lines decode into `zhuye_protocol::Event` and feed `session_tx` (foreground) or `background_tx` (background).
   - `ZHUYE_REMOTE_SSH_BIN` overrides the OpenSSH executable in automated tests.
2. **Host services** (`crates/desktop-host/src/services/connect/remote.rs`):
   - `list_remote_hosts` / `save_remote_host` / `remove_remote_host` / `test_remote_host` / `bootstrap_remote_host`
   - `remote_connect` / `remote_bind` / `remote_disconnect` / `list_remote_sessions`
3. **GPUI view** (`crates/gpui/src/ui/connect/{remote_page,remote_ssh}.rs`):
   - `NavRoute::Remote` maps to `RemotePageView` (host CRUD, SSH connectivity probes, CLI bootstrap, and active remote session bind/disconnect). Controlled-hidden in the navigation chrome and Settings UI until real-device acceptance completes.

## 4. Follow-ups & Honest Boundaries

- **Workspace panel boundaries**: remote workspaces do not yet drive the local file tree, code editor, or Git panel; UI surfaces must show an explicit unsupported empty state rather than mixing local workspace files.
- **Reverse remote tools**: wire `Op::RegisterTools` / `Op::ToolExecutionResponse` / `EventMsg::ToolExecutionRequest` noted in [../architecture/capabilities.en.md](../architecture/capabilities.en.md) §2 so remote agents can invoke desktop-local capabilities explicitly.
- **Switch-back resume & sidebar grouping**: wire `zhuye serve --resume` reconnects and add a dedicated "Remote" group in the session sidebar.
- **Persistent TCP/TLS daemon evolution**: see [remote-daemon.en.md](remote-daemon.en.md).

## 5. Risks

- Strict BatchMode SSH fails immediately when keys or `known_hosts` are missing; error surfaces must direct users to key setup and an initial manual `ssh` handshake.
- Each remote session owns an external process boundary; dropped connections must mark the session disconnected in UI and expose rollout-backed recovery.
- Version skew between the remote `zhuye` CLI and desktop's bundled engine requires probe-time warnings when major compatibility diverges.
