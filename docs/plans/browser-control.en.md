# Plan: Built-in Browser Control (submodule plugin + desktop panel)

<p align="center">
  <a href="browser-control.md">中文</a> · <b>English</b>
</p>

> **Status**: v2 shipped across `zhuye-desktop-host` and `zhuye-gpui`: **in-process co-control** — 13 native `browser_*` tools (`BrowserActuator` + `BrowserViewerTabDriver` + `browser_playwright`) share the same session/page with `BrowserCanvasView` and Chat/Agents live previews, backed by `CefSidecarEngine` (`zhuye-browser-host` `--features cef-osr`, zero-copy `IOSurface` / SHM triple-buffered BGRA8) with automatic fallback to `ExternalCdpEngine`, synced `v*` GitHub Releases packaging (plus rolling `browser-runtime-latest` alias and `browser-runtime-v*` hotfix fallback, China mirror proxy failover + Range resume + SHA-256 + offline `.tar.xz` import), `@playwright/cli` + official `SKILL.md` one-click sync (`npmmirror` failover + `--cdp` attach), and a `DevTools` launch button.
> **Goal**: native-smooth browsing where agent and human operate the exact same page (`USER_TAKEOVER` / `USER_STOP`, `Parked` auto-wake, Playwright-parity debugging tools, and isolated profile/upload policy).
> **Related**: [../capabilities.md](../capabilities.md) browser-control (F39) row, `crates/zhuye-browser-ipc/`, and `crates/zhuye-browser-host/`.

## 1. Form factor (shipped)

**Controlled target = the local Chrome / Edge / Chromium; agent control and desktop display are two independent connections to the same browser instance.** Both share one discovery contract across repos: the `DevToolsActivePort` file under the isolated profile directory `$ZHUYE_HOME/browser-profile` (falls back to relative `.zhuye/browser-profile`, implemented in upstream `zhuye-browser::chrome::profile_dir`) — **whoever launches the browser first owns it, and the latecomer attaches to the same instance**; with no instance, the plugin shim launches a headless one (isolated profile). No browser is ever downloaded (upstream only errors on CDP connect failure, no fallback launch/download).

## 2. Display / interaction channel (desktop panel)

Implementation chain (desktop host + GPUI):

- **Backend**: `crates/zhuye-desktop-host/src/browser_backend.rs` — page-level CDP connection + `Page.startScreencast` (JPEG, per-frame ack); submodules `input` (event→CDC translation pure functions) / `nav` (navigation commands each open a short-lived connection, never contending with the screencast connection) / `page` (frame-stream + input + viewport session loop); the screencast loop tracks `Page.frameNavigated` as a fallback record of the latest URL.
- **Frame stream**: frames are pushed through a single latest-slot overwrite (`HostRuntime::latest_browser_jpeg`); the GPUI side `crates/zhuye-gpui/src/widgets/browser/` (`BrowserCanvasView`) polls the `browser_frame_seq` atomic counter at 8ms and decodes the latest frame on a background thread pool (JPEG → BGRA `RenderImage`), automatically dropping stale backlog frames — no Base64 hop.
- **Input**: the same page-level connection doubles as the input channel — panel mouse (down/move/up/wheel) and keyboard events are normalized to `[0,1]` coordinates, translated to CDP commands by `crates/zhuye-gpui/src/widgets/browser/input.rs`, and injected via `zhuye_desktop_host::services::browser::dispatch_input` (`Input.dispatchMouseEvent` / `Input.dispatchKeyEvent`); the backend scales coordinates to the page CSS viewport. The panel is therefore a **truly interactive** browser.
- **Navigation & device emulation**: the address bar / back / forward / reload go through short-connection commands (`services::browser::{navigate,back,forward,reload}`); device-size presets (desktop 1280×800 / tablet 768×1024 / phone 390×844) must use the persistent page session (the override is lost when a temporary session disconnects; `services::browser::set_device`).
- **UI mounting**: `crates/zhuye-gpui/src/ui/workbench/browser_panel.rs` (`BrowserPanelView`: URL bar + navigation buttons + device presets + local dev port scan via `services::preview::PortProbe`) wraps `BrowserCanvasView` and is mounted as a **bottom-dock tab** (`crates/zhuye-gpui/src/ui/harness/dock.rs` `DockTabKind::Browser`, with a dock quick button and a command-palette entry). It is not in the `NavRoute` table.
- **Diagnostics**: `zhuye_desktop_host::services::browser::browser_env` exposes the `ZHUYE_BROWSER_EXECUTABLE` override state and the profile directory.

## 3. In-process Agent Tools & Standalone Extension Distribution

- **13 native `browser_*` tools** (`crates/zhuye-desktop-host/src/browser_backend/agent_tools*.rs`): `browser_tabs`, `browser_navigate`, `browser_snapshot` (with OOPIF subframes), `browser_interact` (`click`, `double_click`, `right_click`, `fill`, `type`, `press`, `scroll`, `hover`, `drag`, `select_option`, `upload_file` with Shadow DOM pierce & `frame_id`), `browser_screenshot` (`full_page`, `export_pdf`), `browser_eval`, `browser_console`, `browser_network` (`Network.getResponseBody`), `browser_wait`, `browser_emulate`, `browser_storage`, `browser_route` (`Fetch.requestPaused`), and **`browser_playwright`** (in-process `@playwright/cli` bridge with URL policy/approval checks & automatic `--cdp` attach via `DevToolsActivePort` for `.trace` viewer recordings, 60fps video, test codegen, `run-code`, and Firefox/WebKit).
- **Synced CEF OSR & Playwright CLI management**: CEF builds alongside each main `v*` release via `.github/workflows/release.yml` calling `.github/workflows/browser-runtime.yml` (`workflow_call`) and attaches directly to the `v*` Release while updating `browser-runtime-latest` (`make_latest: 'false'`; `browser-runtime-v*` & `workflow_dispatch` remain available for CEF-only hotfixes), using `scripts/package-browser-runtime.sh` and `scripts/gen-browser-runtime-manifest.sh`. Extension Center (`browser_runtime_card.rs` & `playwright_cli_card.rs`) manages both CEF runtime (mirror failover + offline `.tar.xz`) and `@playwright/cli` (+ `$ZHUYE_HOME/skills/playwright-cli` & optional Chromium/Firefox/WebKit engines via `npmmirror`).

## 4. Security boundary

- CDP is loopback-only (the DevToolsActivePort endpoint is a local loopback address); isolated profile, the user's main profile is never touched.
- The plugin shim is attach-only: no browser downloads, CDP connect failures only error; the agent-browser session is fresh every launch, guaranteeing consistency with the browser instance it just brought up.
- When the panel and the plugin coexist they share the same instance (first launcher holds); both operating the same page simultaneously can interfere with each other — known behavior.
- All agent-side tools pass the MCP permission floor (Prompt approval), never silently allowed.

## 5. Configuration & environment variables

| Variable | Purpose |
|---|---|
| `ZHUYE_BROWSER_EXECUTABLE` | Overrides browser executable discovery (shared `chrome.rs` discovery logic for both the desktop panel and the plugin shim) |
| `ZHUYE_AGENT_BROWSER` | Points at the agent-browser executable (default: bundled bin → PATH) |
| `$ZHUYE_HOME/browser-profile` | Isolated Chrome CDP profile and its `DevToolsActivePort` discovery file |
| `$ZHUYE_HOME/cef-profile` | Isolated embedded CEF OSR profile and its `DevToolsActivePort` discovery file (avoids Chromium DB/Keychain locks against Chrome) |

## 6. Follow-ups

- On-device acceptance: confirm "panel picture smoothness + panel input coexisting with agent operations" against a real local browser (the no-browser degradation paths are implemented on both layers: tool layer `Unavailable` + panel empty-state guidance).
- Optional later: focus arbitration between panel and agent operations (avoid mutual interference); multi-target support (currently single-instance, single-page semantics).
