# ZhuYe Desktop — User Guide

<p align="center">
  <a href="user-guide.md">中文</a> · <b>English</b>
</p>

> **What this covers**: installing, launching, locating data directories, navigating features, checking for updates, and troubleshooting ZhuYe Desktop.
> **Audience**: end users; developer architecture and contracts live in [AGENTS.md](../../AGENTS.md), [architecture.en.md](../architecture/architecture.en.md), and [README.en.md](../../README.en.md).

ZhuYe Desktop is a **pure-Rust + GPUI native desktop application** (`gpui-kit` / `gpui-fast` GPU rendering, zero WebView, zero JS runtime) built for macOS, Linux, and Windows.

## 1. Requirements

- Rust toolchain (stable per [`rust-toolchain.toml`](../../rust-toolchain.toml); both root workspace and `zhuye-agent` submodule declare MSRV 1.89)
- Python 3.10+ (required only for headless gateway suites, icon generation, and certain release checks)
- macOS: Xcode Command Line Tools
- Linux: X11 / Wayland / Vulkan / EGL / xkbcommon / fontconfig / PipeWire / ALSA / OpenSSL development libraries
- Windows: MSVC build tools (Windows 10+ with native DirectX support)

## 2. Installation

### Prebuilt installers

Download the installer for your platform from [GitHub Releases](https://github.com/Asketisch/ZhuYe-Desktop/releases) (macOS `arm64 (aarch64)` `_arm64.dmg` or Intel `_x86_64.dmg` / Linux `x86_64` & `arm64 (aarch64)` `.deb`, `.AppImage` / Windows `x64` & `arm64` `-setup.exe` wizard and `.msi`).

### Build and install from source

```bash
git clone --recursive https://github.com/Asketisch/ZhuYe-Desktop.git
cd ZhuYe-Desktop
git submodule update --init --recursive
bash scripts/build.sh        # Detects the OS and builds native bundles
bash scripts/install.sh      # macOS: installs binary + ZhuYe.app
```

Default install locations for `scripts/install.sh`:

- `/usr/local/bin/zhuye-desktop` (CLI binary, override with `--prefix=`)
- `~/Applications/ZhuYe.app` (macOS app bundle, override with `--app-dir=`)

See [README.en.md](../../README.en.md) and [scripts/AGENTS.md](../../scripts/AGENTS.md) for flags (`--fast`, `--universal`, `--bundles=`, `--sync-app`) and bundle output paths.

### Development run

```bash
cargo run -p gpui --bin zhuye-desktop
```

## 3. Startup & OS Integration

- Launch `ZhuYe.app`, or run `zhuye-desktop` from a terminal when installed on `PATH`.
- Closing the main window on macOS hides it to the system tray (close-to-tray with a colored tray emblem); clicking the Dock icon restores the window.
- Native menus, tray menu, global hotkeys, Dock badge (unread / running status), native file pickers, and OS notifications are built in.
- Quit cleanly from the app menu or tray menu; force-killing the process may leave unfinalized turn tails (session recovery reconciles via `InputDisposition` and warns when tool execution is uncertain).

## 4. Data Directories

| Scope | Path | Contents |
|---|---|---|
| User-level | `$ZHUYE_HOME` (contains `config.toml` directly when set), otherwise `~/.zhuye` | Config, session rollouts, memory, permissions, skills, encrypted OAuth secrets, isolated browser profiles (`cef-profile` / `browser-profile`) |
| Workspace-level | `<workspace>/.zhuye/` | Project memory, skills, candidate skills staging, plan drafts |
| Shared skill dirs | `~/.agents/skills`, `<workspace>/.agents/skills` | Cross-tool skill convention (workspace overrides user; `.zhuye` overrides `.agents`) |

The canonical path resolver lives in `zhuye_config::paths` (with archive roots derived from `zhuye_rollout::path::default_base()`). [ZhuYe-CLI](https://github.com/Asketisch/ZhuYe-CLI) and ZhuYe Desktop share the exact same data directories and model registry.

## 5. Feature Overview

| Area | Capabilities |
|---|---|
| Sessions | Pinned / archived / workspace-collapsed sidebar + time-bucketed history; resume, chronological JSONL replay, rename, fork, external session import, delete; per-thread persisted drafts; background keep-alive when switching away and seamless restore on return |
| Input | Native multi-line composer (full CJK IME support), `/` slash commands (merged built-in / plugin / user commands), `@` file mentions, `!` local command runner, clipboard screenshot paste (auto-transcoding TIFF/BMP/ICO/PNM/SVG to PNG), cascading two-level prompt picker (tool → model variant), model group / effort / permission switchers |
| Chat rendering | Streaming Markdown + Mermaid / LaTeX SVG rasterization + syntax highlighting + image lightbox; grouped activity steps for tool calls & thinking, turn deliverable summaries with `presented` badges (`WorkspaceChanges`), 120 Hz coalesced streaming, and quick scroll-to-bottom |
| Approvals & inputs | Tool / hook / plan approvals (allow once / always allow / inline JSON edit `ApproveEdited` / deny); multi-question tabs & persisted `QuestionCard`; schema-driven MCP Elicitation form/URL UI; plan review & execution dock |
| Terminal | Native `alacritty_terminal` + `portable-pty` GPU-rasterized terminal tabs (CJK wide chars, SGR mouse) |
| Browser | Bottom-dock multi-tab browser panel & Chat/Agents live preview sharing one instance: **built-in CEF OSR Sidecar** included out of the box in desktop installers (zero-copy smooth rendering), with automatic fallback to local Chrome / Edge / Chromium **CDP** in unpackaged dev builds, plus 13 native `browser_*` tools and `@playwright/cli` integration (see [../plans/browser-control.en.md](../plans/browser-control.en.md)) |
| Orchestration & extensions | Subagents (async suspend/resume & source badges), Tasks/Teams/Squad, Goal mode, Schedules, Pipelines; side-channel + `/btw` aside Q&A + blind multi-model `Arena`; 24 bundled plugins (`Standard` / `Pure` profile switching), mirror-accelerated official plugin downloads & local GGUF model binding, `code-search`, candidate skill review queue, HTTP MCP OAuth 2.1 + PKCE |
| Security & sandbox | Three-layer permission rules, 16-event Hooks, OS sandbox (Seatbelt / Landlock + seccomp) with `network_allowlist` & `strict_network`, 3-state `.git` write protection, `zhuye-audit` trails, `PromptGuard`, and reversible `privacy-masking` |
| Observability | Inspector (3D Silicon Die context visualizer + 400-cell waffle matrix, spill-locator artifacts, Todo, credential pools), model Leaderboards Pareto chart, Traces (`model-io`, Span tree, `Plugins` hints), Usage (KPIs, trends, donut, heatmap, rate cards), and memory provenance stats |
| Model groups & failover | `[[model_group]]` as the unified access unit, 18 brand preset families (no preset default models; the API format list is filtered to each platform's real protocols and syncs the official Base URL; switching region keeps the active protocol) with browser OAuth / Device Flow, multi-credential rotation & `CircuitBreaker` reset, `Sticky`/`Rotate`/`Usage`/`ExpiryFirst` routing, `intent_routing`, `tos_avoid` compliance filter, automatic cross-group quota failover, and 13 official usage/wallet quota providers |

See [../architecture/capabilities.en.md](../architecture/capabilities.en.md) for the full capability coverage matrix and [../architecture/protocol-bridge.en.md](../architecture/protocol-bridge.en.md) for host service & protocol details.

## 6. In-App Update Check

- Both the native menu item and Settings → Check Updates probe GitHub Releases for newer versions (accelerating via `gh-proxy.com` first for global and mainland China users with automatic failover to direct GitHub and rate-limit-free `latest.json`; switchable between Auto Failover and Direct First in Settings → Updates or Extension Center) and display current version, latest release, or probe error.
- Updates are **check-only** in the current release; downloads are published on [GitHub Releases](https://github.com/Asketisch/ZhuYe-Desktop/releases) with `latest.json` and `SHA256SUMS.txt`.
- Override the check endpoint via `ZHUYE_UPDATE_URL` or the proxy prefix via `ZHUYE_GITHUB_PROXY`; see [../plans/hot-update.en.md](../plans/hot-update.en.md) for the planned OTA loop.

## 7. Platform Status

| Platform | Status |
|---|---|
| macOS `arm64 (aarch64)` / `x86_64` | ✅ Build + L4/L5 release gates |
| Linux `x86_64` / `arm64 (aarch64)` | ✅ Build + L4/L5 (`xvfb-run`) release gates (`arm64` built & L4-audited on `ubuntu-24.04-arm` in release workflow) |
| Windows `x64` / `arm64` | ✅ Build + L4/L5 native window (incl. `windows-11-arm`) release gates |

Gate layers are detailed in [../../tests/AGENTS.md](../../tests/AGENTS.md).

## 8. Troubleshooting

- **macOS says the app is "damaged and can't be opened"** — Release builds use ad-hoc signing without Apple notarization, so macOS Gatekeeper quarantines downloaded bundles. Clear the quarantine attribute:

  ```bash
  xattr -cr /Applications/ZhuYe.app   # or your install path
  ```

- **`binary not found: .../target/release/zhuye-desktop`** when running `install.sh` — build first via `bash scripts/build.sh --bundles=app` (or default OS targets).
- **Build fails with missing `zhuye-*` crates** — initialize the submodule: `git submodule update --init --recursive`.
- **Update check fails in offline/intranet environments** — by default checks accelerate via `gh-proxy.com` before failing over to direct `api.github.com` and `latest.json`; switch to Direct First in Settings, set `ZHUYE_GITHUB_PROXY`, or point `ZHUYE_UPDATE_URL` to a local mirror endpoint.
- **Browser panel missing runtime or fails to launch** — Release installers bundle the CEF OSR runtime directly with zero extra download needed; in unpackaged dev builds, run `scripts/build.sh`, set `ZHUYE_CEF_DIR`, or verify local Chrome / Edge / Chromium is installed (optionally set `ZHUYE_BROWSER_EXECUTABLE`).

Release history lives in [../development/changelog.md](../development/changelog.md).
