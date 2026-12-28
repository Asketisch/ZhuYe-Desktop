# ZhuYe — Architecture

<p align="center">
  <a href="architecture.md">中文</a> · <b>English</b>
</p>

> **What this covers**: the system-level architecture of the pure-Rust GPUI desktop app — top-level layout, host/UI contract, build pipeline, state flow, and submodule organization.
> **Audience**: readers who need to understand the internals or do secondary development; for day-to-day "to change X, edit Y" see [codebase-map.en.md](codebase-map.en.md).
> **Division of labor**: [README.en.md](../../README.en.md) covers installation and usage; the root [AGENTS.md](../../AGENTS.md) carries the development contracts and layered navigation; [protocol-bridge.en.md](protocol-bridge.en.md) is the authoritative wire-format and headless-channel spec.

## 1. Top-level layout

```text
ZhuYe-Desktop/
├── zhuye-agent/                  # git submodule: ZhuYe agent engine (package dirs drop zhuye- prefix; lib names & Cargo aliases stay zhuye-*; see SUBMODULE.md)
├── crates/
│   ├── desktop-host/           # Pure-Rust desktop host runtime, services/ (36 modules) and domain/ layer (MinimalAgent + examples/desktop_ipc_bridge)
│   ├── gpui/                   # Pure-Rust GPUI native frontend (gpui-kit + gpui-fast)
│   │   └── src/
│   │       ├── main.rs / app/    # Binary entry point, Tokio HostRuntime, GpuiPlatformSink
│   │       ├── stores/           # AgentStore / BrowserStore + 76-variant exhaustive reduce_event + background projections
│   │       ├── theme/ / i18n/    # ZhuyeTheme warm-graphite system + embedded locales/strings.json (97 namespaces, 3,464 bilingual strings)
│   │       ├── widgets/          # Markdown / VTE PTY / Browser / Code+Diff / emblem controls
│   │       ├── os/               # Native menu, tray, hotkeys, Dock badge, file pickers, update check, notifications
│   │       └── ui/               # harness / conversation / input / workbench / knowledge / settings / orchestration / connect / telemetry / plugins / motion (19 NavRoute variants)
│   ├── plugin-api/             # Zero GUI/Wasm desktop plugin contract, permissions & native SDUI node AST
│   ├── remote-ipc/             # Remote extension Sidecar length-prefixed JSON IPC protocol & MCP contract types
│   ├── remote-host/            # Optional remote-connect extension Sidecar (SSH/Askpass/Tailscale/P2P server & --mcp)
│   ├── browser-ipc/            # Host ↔ Sidecar IPC protocol & shared-memory triple buffer ring
│   └── browser-host/           # Standalone CEF OSR / SHM browser rendering Sidecar
├── plugins/                    # Standalone extension manifests (e.g., remote-connect/ plugin.toml, .mcp.json, commands/, skills/)
├── assets/                       # App icons (icons/), macOS Entitlements.plist, Windows manifests
├── docs/                         # Architecture / protocol / capability matrix / codebase map / guides / development / plans (docs/AGENTS.md)
├── tests/                        # Layered release gate L1–L6 + headless e2e-gateway + unified runner (tests/AGENTS.md)
├── scripts/                      # Native build / release / icon / install / target-governance scripts (scripts/AGENTS.md)
├── Cargo.toml                    # Workspace root (plugin-api + desktop-host + gpui + browser-ipc + browser-host + remote-ipc + remote-host)
└── Cargo.lock
```

The full map of views and files is deliberately not maintained here (hard-coding a mutable set guarantees drift): the module layout lives in [crates/gpui/AGENTS.md](../../crates/gpui/AGENTS.md) and [crates/desktop-host/AGENTS.md](../../crates/desktop-host/AGENTS.md), and the task-oriented file mapping lives in [codebase-map.en.md](codebase-map.en.md).

## 2. Host & protocol contract

The wire format follows `zhuye_protocol::Event` / `Submission` directly (see [protocol-bridge.en.md](protocol-bridge.en.md)), sharing one protocol model with the headless CLI and `examples/desktop_ipc_bridge`:

- **UI → host**: `crates/gpui` calls `zhuye_desktop_host::services::*` functions directly, or submits `zhuye_protocol::Submission { id, op }` to `MinimalAgent`, from `HostRuntime` on its own multi-threaded Tokio runtime (zero WebView JSON-IPC serialization cost).
- **Host → UI**: `MinimalAgent` and the background-thread table push `zhuye_protocol::Event`, background session events, `HostEventGap`, terminal output chunks, and zero-Base64 browser frames (`BrowserFramePayload` and `BrowserWorkbenchSnapshot`) to `HostPlatformSink`; `GpuiPlatformSink` batches high-frequency output into an 8 ms (120 Hz) window for `AgentStore`, while control commands and interaction gates (approval / question / plan) pass through with 0 ms delay.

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
        └── bundle/{dmg,deb,setup,msi,exe}/...
```

`scripts/install.sh` consumes the `zhuye-desktop` binary and `ZhuYe.app`. Core crates are referenced via the git submodule (`zhuye-agent/`) and upgraded with `git submodule update --remote zhuye-agent` (full procedure in [SUBMODULE.md](../../SUBMODULE.md) and [../development/submodule-sync.en.md](../development/submodule-sync.en.md)).

### Plugin SSOT & multi-release isolation

- **Decoupled plugin catalog & independent distribution (`ZhuYe-Plugins`)**: standalone official plugins live in and release from [ZhuYe-Plugins](https://github.com/Asketisch/ZhuYe-Plugins); at runtime `desktop-host` (`zhuye_desktop_host::services::plugins::{upstream_catalog, release_catalog, release_checksums}`) fetches `plugins-index.json` from the `catalog` Release (verified via `SHA256SUMS.txt` and cached under `$ZHUYE_HOME/cache/plugin-catalog/plugins-index.json`, filtering `hosts` containing `"desktop"` with curated offline fallback), and downloads per-plugin `release_tag` assets verified against `SHA256SUMS.txt` / `<asset>.sha256` (fail-closed if missing). Optionally, `plugins/builtin-plugins.toml` + `scripts/fetch-builtin-plugins.sh` download declared plugins at build time into desktop installers, and `builtin_seed` performs idempotent first-launch seeding without overwriting user upgrades, disables, or uninstalls.
- **Unified main release packaging**: only main desktop releases (`.github/workflows/release.yml` on `v*` tags) set `make_latest: 'true'`, compiling the real `--features cef-osr` Sidecar (`zhuye-browser-host`) and trimmed CEF 158 runtime directly into all 6 desktop installer targets (macOS arm64/x86_64, Linux x86_64/arm64, Windows x64/arm64 — `.dmg` / `.deb` / `.AppImage` / `-setup.exe` / `.msi`), while publishing optional downloadable `remote-connect` archives (`zhuye-remote-host-v<semver>-<target>.{tar.gz,zip}` for on-demand SSH & Tailscale installation via `gh-proxy.com`), and generating structured download matrices (documenting built-in CEF OSR), `latest.json`, and `SHA256SUMS.txt` via `scripts/gen-desktop-release-notes.py` and `scripts/gen-latest-json.sh` (failing closed on missing artifacts).

## 4. State flow

```text
┌─────────────────── Pure-Rust GPUI (crates/gpui)────────────────────────┐
│ ui/harness/HarnessAppShell (TitleBar / ActivityBar / Sidebar / Main /  │
│   BottomDock / Inspector / CommandPalette / SettingsView / StatusBar)  │
│   ↑ cx.observe(&agent_store) / cx.notify()                              │
│   │                                                                    │
│ stores/agent/agent_store.rs (AgentStore) — single source of foreground truth │
│   ├─ reducer.rs (exhaustively matches all 76 EventMsg variants)        │
│   ├─ session/background_sessions.rs / replay/mod.rs / pending_gates.rs             │
│   └─ receives 8ms/120Hz batched delivery and 0ms passthrough signals   │
└─────────────────────────┬──────────────────────────▲───────────────────┘
                          │ Tokio spawn + Arc        │ GpuiPlatformSink
                          ▼                          │
┌─────────────────── Pure-Rust host (crates/desktop-host)────────────────┐
│ services/* (36 domain modules) + state::MinimalAgent                   │
│   ├─ mpsc Sender<Submission> + broadcast Receiver<Event> fan-out       │
│   ├─ shell_sessions / hook_store / memory_store / workspace            │
│   └─ browser_backend / lsp_runtime / mcp / remote / quota / sandbox    │
│                                                                        │
│     ↔ zhuye_core::AgentThread + BuiltinTools + ModelRegistry +         │
│       ConfigWatcher + zhuye_rollout::JsonlRolloutWriter                │
│     (session assembly via zhuye-session SSOT at state/construct/session_deps.rs) │
└────────────────────────────────────────────────────────────────────────┘
```

## 5. Core submodule

`zhuye-agent/` is a **read-only** git submodule mirror of the upstream ZhuYe agent engine crates (upstream package directories omit the `zhuye-` prefix while preserving `zhuye_*` `[lib].name` and `zhuye-*` Cargo aliases). The workspace root `Cargo.toml` mirrors all upstream crate keys so `workspace = true` inheritance resolves cleanly without nested Cargo workspaces.

Upgrading:

```bash
git submodule update --remote zhuye-agent
git diff --submodule zhuye-agent   # review
git add zhuye-agent
git commit -m "chore: bump zhuye-agent submodule"
```

Full upgrade checklist: [SUBMODULE.md](../../SUBMODULE.md) and [../development/submodule-sync.en.md](../development/submodule-sync.en.md).

## 6. Runtime & session invariants

**Protocol invariants**:

- `Event` / `Submission` protocol invariants are jointly locked by `zhuye-protocol` and `tests/contracts/{events,ops}.json` (39 `Op` variants, 76 `EventMsg` variants).
- `crates/gpui/src/stores/reducer.rs` forbids a `_ =>` wildcard swallowing unknown events; all 76 `EventMsg` variants are matched explicitly.
- `Submission.id` ↔ `Event.id` pairing drives stream correlation; `EVENT_ID_NONE = ""` marks lifecycle events.

**AgentThread host-state invariants**:

- `MinimalAgent` is constructed in two stages: `new_empty()` is created synchronously early in app startup, and `install_agent_thread()` installs the `AgentThread` inside the async context of `HostRuntime::boot`.
- When a slow subscriber hits `RecvError::Lagged(n)`, a `HostEventGap` (`ForegroundSignal::LagGap` / `BackgroundSignal::LagGap` in GPUI) triggers incremental convergence via `replay_session`, while background tasks keep running.
- On macOS the close button hides the window to the tray (close-to-tray) via `configure_main_window_lifecycle`; clicking the Dock icon brings the main window back via `install_reopen_handler`.

**Session hierarchy invariants**:

- `zhuye_desktop_host::services::sessions::list_sessions` and `replay_session_records` are the single source of truth for session indexing and full-tree JSONL replay.
- **Switching away must degrade, switching back must restore**: when leaving a session that has in-flight turns or pending interaction gates, it is degraded and saved into `BackgroundSessions`, and merged back on return, so half-rendered stream text, run state and approval dialogs are never lost.

## 7. Scenario commands (uncommon; the root AGENTS.md keeps only daily commands)

```bash
# Release build and install
bash scripts/build.sh                  # Per-OS default native bundles (app,dmg / deb / setup)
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
bash scripts/gc.sh                     # Smart hot-cache gc: per-target Keep-Latest dedupe + external .rcgu.o + capped incremental
bash scripts/gc.sh --dry-run           # Preview reclaimable disk space without deleting anything
bash scripts/gc.sh gc-release-build    # Also clear release/release-fast intermediate build/ (keeps bundles)
bash scripts/gc.sh gc-deep             # Clear all target/*/build and incremental/ (rehydrates via sccache)
```

Icon / gc / version-sync contracts live in [scripts/AGENTS.md](../../scripts/AGENTS.md).
