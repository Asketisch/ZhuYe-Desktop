# Plan: Built-in Browser Control (submodule plugin + desktop panel)

<p align="center">
  <a href="browser-control.md">中文</a> · <b>English</b>
</p>

> **Status**: v1 shipped in the pure-Rust GPUI form: **two channels, one browser instance** — the agent control channel runs through the upstream `plugins/browser` plugin (v0.2 shim + agent-browser backend, 30+ MCP tools); the desktop display/interaction channel runs through the host `browser_backend` (CDP screencast frame stream + panel input injection), surfaced as a bottom-dock "Browser" tab.
> **TODO**: on-device acceptance of the live picture and the agent-control interplay (the panel picture is an on-device acceptance item).
> **Goal**: the agent can control a local browser (navigate / click / type / screenshot / read page structure), the desktop shows the controlled page live, and the user can operate the same page directly from the panel.
> **Related**: [../capabilities.md](../capabilities.md) browser-control (F39) row; upstream `zhuye-agent/crates/integrations/zhuye-browser/` and `zhuye-agent/plugins/browser/`.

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

## 3. Control channel (agent-side plugin)

Upstream `zhuye-agent/plugins/browser/` (v0.2, agent-browser backend):

- The MCP stdio server `bin/zhuye-browser-server` is a **shim**: ① ensure a local browser instance per the `DevToolsActivePort` contract (attach a running instance or launch a headless one); ② locate agent-browser (`ZHUYE_AGENT_BROWSER` → bundled bin → PATH fallback); ③ spawn `agent-browser mcp` with `AGENT_BROWSER_CDP=<ws endpoint>` plus a fresh isolated session (`zhuye-p<pid>-t<secs>` prefix, never touching user-owned sessions) and proxy the upstream tool surface over stdio line-by-line.
- The tool surface is defined upstream with 30+ tools; common ones: `agent_browser_open` / `agent_browser_snapshot` (accessibility snapshot with `[ref=eN]` element refs) / `agent_browser_click` / `agent_browser_fill` / `agent_browser_press` / `agent_browser_scroll` / `agent_browser_screenshot` / `agent_browser_close`. Host-side tool names are `mcp__plugin:browser:*` and naturally fall under the MCP permission floor and approval surface.
- The source is pinned via the `third_party/agent-browser` submodule (Apache-2.0).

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
| `$ZHUYE_HOME/browser-profile` | Isolated browser profile and the `DevToolsActivePort` discovery file |

## 6. Follow-ups

- On-device acceptance: confirm "panel picture smoothness + panel input coexisting with agent operations" against a real local browser (the no-browser degradation paths are implemented on both layers: tool layer `Unavailable` + panel empty-state guidance).
- Optional later: focus arbitration between panel and agent operations (avoid mutual interference); multi-target support (currently single-instance, single-page semantics).
