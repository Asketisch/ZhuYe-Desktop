# ZhuYe (烛夜)

<p align="center">“折烛夜一花，倾与二君子尝。”<br><sub>——《纂异记·嵩岳嫁女》</sub></p>

<p align="center">
  <a href="README.md">中文</a> · <b>English</b>
</p>

<p align="center">
  <a href="https://github.com/Asketisch/ZhuYe-Desktop/actions/workflows/ci.yml"><img src="https://github.com/Asketisch/ZhuYe-Desktop/actions/workflows/ci.yml/badge.svg" alt="CI status"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue?style=flat-square" alt="License: Apache-2.0"></a>
  <a href="https://github.com/Asketisch/ZhuYe-Desktop/releases/latest"><img src="https://img.shields.io/github/v/release/Asketisch/ZhuYe-Desktop?style=flat-square" alt="Latest release"></a>
  <a href="#quick-start"><img src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-2ea44f?style=flat-square" alt="Supported platforms"></a>
  <a href="#quick-start"><img src="https://img.shields.io/badge/arch-x86_64%20%7C%20arm64-2ea44f?style=flat-square" alt="Supported architectures"></a>
  <img src="https://img.shields.io/badge/MSRV-1.85%2B-orange?style=flat-square" alt="MSRV 1.85+">
  <img src="https://img.shields.io/badge/Python-%E2%89%A5%203.10-blue?style=flat-square" alt="Python ≥ 3.10">
  <img src="https://img.shields.io/badge/GPUI-gpui--fast-orange?style=flat-square" alt="gpui-fast native GPU rendering">
  <img src="https://img.shields.io/badge/Rust-100%25-dea584?style=flat-square" alt="100% Rust">
  <a href="https://github.com/Asketisch/ZhuYe-Desktop/releases/latest"><img src="https://img.shields.io/github/downloads/Asketisch/ZhuYe-Desktop/total?style=flat-square&label=release%20downloads" alt="Release total downloads"></a>
  <a href="https://github.com/Asketisch/ZhuYe-Desktop/stargazers"><img src="https://img.shields.io/github/stars/Asketisch/ZhuYe-Desktop?style=flat-square&label=stars" alt="GitHub Stars"></a>
</p>

> ZhuYe is a standalone desktop app for the ZhuYe agent: a **pure Rust + GPUI native UI** (`longbridge/gpui-kit` + `gpui-fast`) that talks to the ZhuYe agent core through a pure-Rust host (`zhuye-desktop-host`) — no WebView, no JS runtime overhead.

---

<p align="center"><img src="res/main.jpg" alt="烛夜官方 logo" width="1024"></p>

## Overview

ZhuYe's headless mode (`zhuye exec "..."`) and the SDKs share the same `zhuye_core::AgentThread`. The desktop GUI drives that very thread inside a native window at a 120 Hz frame rate, connecting in-process through the pure-Rust host (`crates/zhuye-desktop-host/`) and the native interface (`crates/zhuye-gpui/`), and consumes the agent core solely through the `zhuye-agent/` git submodule.

---

## Family Projects

| Project | Description | Repository |
|---|---|---|
| ZhuYe | AI agent runtime framework | https://github.com/Asketisch/ZhuYe |
| ZhuYe-CLI | The ZhuYe Harness that runs in your terminal | https://github.com/Asketisch/ZhuYe-CLI |

## Features

### Sessions & workspaces

- Sidebar with pinning, archiving, workspace-collapsed groups and time-bucketed lists
- Resume, full-tree JSONL replay (`services::sessions::replay_session_records`), rename, fork, archive, delete
- Per-thread persisted editor drafts

### Editor & agent controls

- Native GPUI multi-line input with full CJK IME support, plus inline and floating editing
- `/` slash commands, `@` file references, `!` command palette, and drag-and-drop / pasted image attachments
- Send: `Enter` · newline: `Shift+Enter`
- Interrupt: `Esc` / interrupt button (raises `Op::Interrupt`)
- Model-group picker, reasoning-effort switch, permission-mode switch and the rule allowlist

### Chat & workbench rendering

- In-house streaming chunked Markdown + Mermaid / LaTeX SVG rasterization + code highlighting + image lightbox
- 120 Hz batched delivery via `GpuiPlatformSink`, with 0 ms passthrough for control-flow events
- Native GPU-rasterized terminal (VTE + `portable-pty`, CJK wide chars and SGR mouse), single-slot CDP browser canvas, virtualized Unified/Split code-diff review, grouped cards for consecutive tool calls, and settled-turn deliverable summaries (`WorkspaceChanges` / `presented` badges)
- Side-channel, read-only `/btw` aside Q&A, and blind multi-model comparison (`Arena`) three-tab workbench

### Approvals & user questions

- **Approval dialog / inline bar**: tools / hooks / plans — allow once / always allow / inline JSON argument editing with re-authorization (`ApproveEdited`) / deny
- **Question panel**: multiple questions, multiple choice, free-text answers
- **Plan review & execution**: expand the review, submit changes, switch the proposal

### Native OS integration

- Frameless / transparent merged title bar with macOS traffic-light avoidance
- Dock badge (`NSDockTile`) and Reopen-to-restore of the main window
- Close to system tray (colored badge) and global hotkeys

### Host & configuration

- **In-process** pure-Rust host `crates/zhuye-desktop-host/` (no daemon, zero JSON-IPC serialization cost), sharing the same `zhuye_core::AgentThread` and `zhuye_protocol` model as the headless side
- UI-agnostic host services split into 33 domain modules (`crates/zhuye-desktop-host/src/services/`), integrating 20 default/gated bundled plugins, quarantined candidate-skill review (`Marketplace`), HTTP MCP OAuth 2.1 + PKCE login, and outbound domain allowlist / `strict_network` sandbox controls
- `ZhuyeTheme`-based warm-graphite dark / light themes with a one-click Monochrome mode, plus 90 namespaces and 3,125 embedded bilingual i18n strings
- Model groups (the single access layer: `[[model_group]]`, each group able to hold multiple credentials) and persisted settings forms

### Model groups & automatic quota failover

- A model group is the only unit of access: each group can hold multiple `[[<group id>.credentials]]` entries (label / api_key / base_url / model / quota window declaration), managed in Settings → Model Groups or the Models page
- One-click default group switch (`[active].group`): saving hot-rebuilds the credential pool and force-rebinds the current session — context preserved, no restart
- Within a group pool, 401 / 429 / 5xx / network errors rotate credentials automatically alongside `CircuitBreaker` adaptive circuit breaking and one-click reset; supports `Sticky` / `Rotate` / `Usage` / `ExpiryFirst` routing strategies and `intent_routing`, with `routing` events surfaced in the status bar
- Cross-group failover on quota exhaustion: `quota_exhausted` and exhaustion-shaped errors trigger an automatic switch to the next group with an available credential, with a toast notification (toggleable in Settings, 60 s debounce)
- Free-tier compliance filtering via `tos_avoid` / `tos_sensitive`; quota checks via official usage APIs: zhipu / kimi / minimax / zenmux; other endpoints fall back to local token accounting

---

## Requirements

- Rust toolchain (stable, see `rust-toolchain.toml`)
- Python 3.10+ (runs the headless gateway and some release checks)
- macOS: Xcode command-line tools
- Linux: X11 / Wayland / Vulkan / EGL / xkbcommon / fontconfig / PipeWire / ALSA / OpenSSL development libraries
- Windows: MSVC build tools (native DirectX support on Windows 10+)

---

## Quick Start

### Install a prebuilt build (macOS `arm64 (aarch64)` / Intel, Linux, Windows `x64 / arm64`)

```bash
bash scripts/install.sh
# Installs:
#   /usr/local/bin/zhuye-desktop           (binary)
#   ~/Applications/ZhuYe.app                 (launchable bundle)
```

> **DMG reports "damaged" on open?** Release builds are ad-hoc signed (no Apple
> developer certificate, no notarization). macOS quarantines every downloaded
> app, and Gatekeeper reports "damaged, can't open" for any package with no
> developer identity — that's system policy, not a broken package. Run:
>
> ```bash
> xattr -cr /Applications/ZhuYe.app   # or your actual install path
> ```
>
> It then opens normally. In-app features are unaffected.

### Build from source

```bash
git clone --recursive https://github.com/Asketisch/ZhuYe-Desktop.git
cd ZhuYe-Desktop
git submodule update --init --recursive
bash scripts/build.sh        # Detects the OS and produces native bundles
bash scripts/install.sh      # macOS: installs .app + binary
```

`scripts/build.sh` detects the current OS and emits the right bundle type:

| OS       | Default bundles | Output path                             |
|----------|-----------------|-----------------------------------------|
| macOS    | `app,dmg`       | `target/release/bundle/{macos,dmg}/` (`arm64 (aarch64)` emits `_arm64.dmg`) |
| Linux    | `deb`           | `target/release/bundle/deb/`             |
| Windows  | `setup`         | `target/release/bundle/setup/`           |

Linux can additionally emit `appimage` (needs `appimagetool`), and Windows defaults to `setup` (Inno Setup 6 graphical wizard, optional `--bundles=setup,msi,exe` for WiX `.msi` or portable `.exe`) — pass them via `--bundles`.

Common flags:

```bash
bash scripts/build.sh --fast          # release-fast profile (no LTO, ~2x faster)
bash scripts/build.sh --universal     # macOS universal arm64+x86_64 binary
bash scripts/build.sh --bundles=app   # override bundle list
bash scripts/build.sh --dry-run       # print commands without executing
bash scripts/build.sh --help
```

### Development mode & verification suite

```bash
cargo run -p zhuye-gpui --bin zhuye-desktop            # Launch the pure-Rust GPUI desktop app
cargo check --workspace --all-targets                   # Whole-workspace type and borrow checks
cargo test -p zhuye-desktop-host                         # Domain layer + host tests
cargo test -p zhuye-gpui --features test-support        # Headless GPUI frontend behaviour + frame-budget tests
bash tests/run_all.sh static frontend backend           # Release gates (L1–L3)
bash tests/e2e_gateway/run.sh                           # Headless 36-scenario offline end-to-end gate
```

---

## Repository Layout

```
ZhuYe-Desktop/
├── zhuye-agent/              # git submodule of the ZhuYe repo (zhuye-* core crates, read-only mirror)
├── crates/
│   ├── zhuye-desktop-host/   # Pure-Rust desktop host & domain layer (MinimalAgent + domain/ + 33 domain services + examples/desktop_ipc_bridge)
│   └── zhuye-gpui/           # Pure-Rust GPUI native frontend (theme / i18n / stores / widgets / ui / os)
├── assets/                   # App icons, macOS Entitlements.plist and Windows manifests
├── archive/tauri/            # Archived pre-refactor Tauri 2 + React 19 source (read-only)
├── Cargo.toml                # Workspace root (zhuye-desktop-host + zhuye-gpui)
├── docs/                     # Architecture · protocol bridge · codebase map · capability matrix · changelog
└── scripts/                  # build.sh · install.sh · gen-icons.sh · gen-latest-json.sh · gen-update-keys.sh · create_tag.sh · gc.sh
```

---

## In-Process Host ↔ GPUI Architecture

The pure-Rust frontend `crates/zhuye-gpui` reaches `crates/zhuye-desktop-host/src/services/` (33 domain modules) and `MinimalAgent` directly from `HostRuntime` on its own Tokio runtime:

- Control and submission actions: strongly-typed async functions in `zhuye_desktop_host::services::*` plus `Op` passed straight to `AgentThread`.
- Event fan-out: `HostPlatformSink` → `GpuiPlatformSink` (120 Hz batched delivery, 0 ms passthrough for control flow) → `AgentStore::ingest_foreground_batch` (exhaustively covering all 64 `EventMsg` variants).

Protocol envelope and headless channel spec: [`docs/protocol-bridge.en.md`](docs/protocol-bridge.en.md).

---

## Roadmap

| Phase  | Feature slice                                                                                                                                 | Status |
|--------|-----------------------------------------------------------------------------------------------------------------------------------------------|--------|
| **M1.x** | Skeleton + protocol bridge + three-pane layout + editor + modals + status bar                                                                | ✅ Done (commits `2c73335` … `76d7717`) |
| **M2.x** | Real AgentThread backend + 4 product integrations (tray/menu/shortcut/Dock) + macOS close-to-tray                                            | ✅ Done (commit `65bff4b`) |
| **M3.x** | 22 built-in tools + Streamdown + context ring + multi-session LRU + recipes + scheduled tasks + deep links                                   | 🔧 In progress |
| **C1..C4** | Tray polish, global hotkeys, Dock + badge, dual-binary install                                                                              | ✅ Partially done |
| **D1..D3** | Remote daemon + iOS app + IM bridge + workflow canvas                                                                                       | 📅 Planned |

Full history: [`docs/changelog.md`](docs/changelog.md).

---

## Upgrading the Agent Core (submodule)

When the upstream ZhuYe repository (submodule `zhuye-agent`, GitHub: Asketisch/ZhuYe) publishes a new version:

```bash
git submodule update --remote zhuye-agent
git diff --submodule zhuye-agent
git add zhuye-agent && git commit -m "chore: bump zhuye-agent submodule"
```

`zhuye-agent/` is a read-only mirror — never edit it in place; submit changes to the upstream ZhuYe repo first, then bump the submodule (full flow in [`SUBMODULE.md`](SUBMODULE.md)).

Complete runbook: [`docs/multi-agent-sync-runbook.md`](docs/multi-agent-sync-runbook.md).

---

## Documentation Map

| Document | Purpose |
|---|---|
| [`docs/codebase-map.md`](docs/codebase-map.md) | Task-oriented "to change X, edit Y" map |
| [`docs/protocol-bridge.en.md`](docs/protocol-bridge.en.md) | Host ↔ zhuye-protocol envelope spec |
| [`docs/architecture.en.md`](docs/architecture.en.md) | Top-level layout + state flow |
| [`docs/user-guide.md`](docs/user-guide.md) | End-user manual |
| [`docs/changelog.md`](docs/changelog.md) | Version changelog |
| [`docs/gui/`](docs/gui/) | Historical design docs (M1 snapshot) |
| [`docs/multi-agent-sync-runbook.md`](docs/multi-agent-sync-runbook.md) | Core submodule upgrade checklist |
| [`docs/mobile-ios-tailscale-blueprint.md`](docs/mobile-ios-tailscale-blueprint.md) | iOS + Tailscale setup (planned) |
| [`docs/headless-daemon.md`](docs/headless-daemon.md) | Daemon lifecycle CLI (planned) |
| [`AGENTS.md`](AGENTS.md) | Repo agent contract |
| [`docs/index.html`](docs/index.html) | Rendered docs site (open in a browser) |

---

## License

[Apache-2.0](LICENSE) — please do not report security vulnerabilities through public channels; see [`SECURITY.md`](SECURITY.md).
