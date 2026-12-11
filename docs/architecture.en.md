# ZhuYe — Architecture

<p align="center">
  <a href="architecture.md">中文</a> · <b>English</b>
</p>

> **What this covers**: the system-level architecture of the pure-Rust GPUI desktop app — top-level layout, host/UI contract, build pipeline, state flow, and submodule organization.
> **Audience**: readers who need to understand the internals or do secondary development; for day-to-day "to change X, edit Y" see [codebase-map.md](codebase-map.md).
> **Division of labor**: [README.md](../README.md) covers installation and usage; the root [AGENTS.md](../AGENTS.md) carries the development contracts and layered navigation; [protocol-bridge.md](protocol-bridge.md) is the authoritative wire-format spec.

## 1. Top-level layout

```
ZhuYe-Desktop/
├── zhuye-agent/                  # git submodule: ZhuYe agent engine (package dirs drop zhuye- prefix; lib names & Cargo aliases stay zhuye-*; see SUBMODULE.md)
├── crates/
│   ├── desktop-host/           # Pure-Rust desktop host runtime, services/ and domain/ layer (MinimalAgent + examples/desktop_ipc_bridge)
│   ├── gpui/                   # Pure-Rust GPUI native frontend (gpui-kit + gpui-fast)
│   ├── browser-ipc/            # Host ↔ Sidecar IPC protocol & shared-memory triple buffer ring
│   └── browser-host/           # Standalone CEF OSR / SHM browser rendering Sidecar
│       └── src/
│           ├── main.rs / app/    # Binary entry point, Tokio HostRuntime, GpuiPlatformSink
│           ├── stores/           # AgentStore + 66-variant exhaustive reduce_event + background projections
│           ├── theme/ / i18n/    # ZhuyeTheme warm-graphite system + embedded locales/strings.json
│           ├── widgets/          # Markdown / VTE PTY / Browser / Code+Diff / emblem controls
│           ├── os/               # Native menu, tray, hotkeys, Dock badge, file pickers, notifications
│           └── ui/               # harness / conversation / input / workbench / knowledge / settings / orchestration / connect / telemetry
├── assets/                       # App icons (icons/), macOS Entitlements.plist, Windows manifest
├── archive/tauri/                # Archived pre-refactor Tauri 2 + React 19 source (read-only, excluded from the workspace)
├── docs/                         # Architecture / protocol / capability matrix / user guide / changelog
├── tests/                        # Layered release gate L1–L6 + headless e2e-gateway + unified runner (tests/AGENTS.md)
├── scripts/                      # Native build / release / icon / install / target-governance scripts (scripts/AGENTS.md)
├── Cargo.toml                    # Workspace root (crates/desktop-host + crates/gpui + crates/browser-host + crates/browser-ipc)
└── Cargo.lock
```

The full map of views and files is deliberately not maintained here (hard-coding a mutable set guarantees drift): the module layout lives in the `crates/gpui/AGENTS.md` overview, and the file-level path mapping lives in [codebase-map.md](codebase-map.md).

## 2. Host & protocol contract

The wire format still follows `zhuye-protocol::Event` / `Submission` exactly (see [protocol-bridge.md](protocol-bridge.md)), sharing one protocol model with the headless CLI and `examples/desktop_ipc_bridge`:

- **UI → host**: `crates/gpui` calls `zhuye_desktop_host::services::*` functions directly, or submits `zhuye_protocol::Submission { id, op }` to `MinimalAgent`, from `HostRuntime` on its own multi-threaded Tokio runtime (zero WebView JSON-IPC serialization cost).
- **Host → UI**: `MinimalAgent` and the background-thread table push `zhuye_protocol::Event`, background session events, `HostEventGap`, terminal output chunks and browser CDP frames to the abstract trait `HostPlatformSink`; `GpuiPlatformSink` batches high-frequency output into an 8 ms (120 Hz) window for `AgentStore`, while control commands and interaction gates (approval / question / plan) pass through with 0 ms delay.

## 3. Build pipeline

```text
           bash scripts/build.sh
                     │
                     ▼
   cargo build --release -p gpui --bin zhuye-desktop
                     │
                     ▼
        target/release/...
        ├── zhuye-desktop
        ├── bundle/macos/ZhuYe.app (+ Entitlements codesign)
        └── bundle/{dmg,deb,exe}/...
```

`scripts/install.sh` consumes the `zhuye-desktop` binary and `ZhuYe.app`. Core crates are referenced via the git submodule (`zhuye-agent/`) and upgraded with `git submodule update --remote zhuye-agent` (full procedure in [../SUBMODULE.md](../SUBMODULE.md)).

## 4. State flow

```text
┌─────────────────── Pure-Rust GPUI (crates/gpui)────────────────────────┐
│ ui/harness/HarnessAppShell (TitleBar / ActivityBar / Sidebar / Main /  │
│   BottomDock / Inspector / CommandPalette / SettingsView / StatusBar)  │
│   ↑ cx.observe(&agent_store) / cx.notify()                              │
│   │                                                                      │
│ stores/agent.rs (AgentStore) — the single source of foreground truth     │
│   ├─ reducer.rs (exhaustively matches all 66 EventMsg variants)         │
│   ├─ background_sessions.rs / replay.rs / pending_gates.rs               │
│   └─ receives the 8ms/120Hz batched delivery and 0ms passthrough signals │
└─────────────────────────┬──────────────────────────▲─────────────────────┘
                          │ Tokio spawn + Arc        │ GpuiPlatformSink
                          ▼                          │
┌─────────────────── Pure-Rust host (crates/desktop-host)────────────────┐
│ services/* (33 domain modules) + state::MinimalAgent                     │
│   ├─ mpsc Sender<Submission> + broadcast Receiver<Event> fan-out        │
│   ├─ shell_sessions / hook_store / memory_store / workspace_state        │
│   └─ browser_backend / lsp_runtime / mcp / remote / quota / sandbox      │
│                                                                          │
│     ↔ zhuye_core::AgentThread + BuiltinTools + ModelRegistry +           │
│       ConfigWatcher + zhuye_rollout::JsonlRolloutWriter                  │
└──────────────────────────────────────────────────────────────────────────┘
```

## 5. Core submodule

`zhuye-agent/` is a **read-only** git submodule mirror of the ZhuYe agent engine crates (package dirs omit the `zhuye-` prefix while keeping `zhuye_*` `[lib].name` and `zhuye-*` Cargo aliases). The submodule model lets the GUI keep its own release cadence, independent of the engine repo's CI, while still receiving bug fixes from zhuye-protocol / zhuye-core and the rest.

Upgrading:

```bash
# Pull the latest core from the ZhuYe engine repository
git submodule update --remote zhuye-agent
git diff --submodule zhuye-agent   # review
git add zhuye-agent
git commit -m "chore: bump zhuye-agent submodule"
```

The submodule intentionally excludes the parts the GUI does not depend on (such as the `zhuye` top-level binary and other TUI/CLI-only artifacts). The full crate set kept in sync is in the root `Cargo.toml`'s `[workspace].dependencies]` and in `SUBMODULE.md`.

## 6. Runtime & session invariants

**Protocol invariants**:

- `Event` / `Submission` protocol invariants are jointly locked by `zhuye-protocol` and `tests/contracts/{events,ops}.json`.
- `crates/gpui/src/stores/reducer.rs` forbids a `_ =>` wildcard swallowing unknown events; all 66 `EventMsg` variants are matched explicitly.
- `Submission.id` ↔ `Event.id` pairing drives stream correlation; `EVENT_ID_NONE = ""` marks lifecycle events.

**AgentThread host-state invariants**:

- `MinimalAgent` is constructed in two stages: `new_empty()` is created synchronously early in app startup, and `install_agent_thread()` installs the `AgentThread` inside the async context of `HostRuntime::boot`.
- When a slow subscriber hits `RecvError::Lagged(n)`, a `HostEventGap` is emitted to trigger incremental convergence via `replay_session`, while background tasks keep running.
- On macOS the close button hides the window to the tray (close-to-tray) via `configure_main_window_lifecycle`; clicking the Dock icon brings the main window back via `install_reopen_handler`.

**Session hierarchy invariants**:

- `zhuye_desktop_host::services::sessions::list_sessions` and `replay_session_records` are the single source of truth for session indexing and full-tree JSONL replay.
- **Switching away must degrade, switching back must restore**: when leaving a session that has in-flight turns or pending interaction gates, it is degraded and saved into `BackgroundSessions`, and merged back on return, so half-rendered stream text, run state and approval dialogs are never lost.

## 7. Scenario commands (uncommon; the root AGENTS.md keeps only the daily four)

```bash
# Release build and install
bash scripts/build.sh                  # Per-OS default native bundles (app,dmg / deb / exe)
bash scripts/build.sh --bundles=app    # macOS .app only
bash scripts/build.sh --sync-app       # Quickly swap the binary into a packaged ZhuYe.app and re-sign
bash scripts/install.sh                # → /usr/local/bin/zhuye-desktop + ~/Applications/ZhuYe.app

# Icon regeneration (source art lives read-only in the submodule; output lands in assets/icons/)
bash scripts/gen-icons.sh
bash scripts/gen-icons.sh --check      # Verify only: completeness / sizes / tray transparency / freshness

# Submodule upgrade (details in SUBMODULE.md)
git submodule update --remote zhuye-agent
git diff --submodule zhuye-agent
git add zhuye-agent && git commit -m "chore: bump zhuye-agent submodule"

# Disk governance
bash scripts/gc.sh                     # Clear target/**/incremental + llvm-cov-target + examples
bash scripts/gc.sh gc-deep             # Also clear target/debug/deps
```

Icon / gc / version-sync contracts live in [scripts/AGENTS.md](../scripts/AGENTS.md).
