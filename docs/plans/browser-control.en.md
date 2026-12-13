# Plan: Built-in Browser Control (Actuator Co-Control + CEF Sidecar / Persistent CDP)

<p align="center">
  <a href="browser-control.md">中文</a> · <b>English</b>
</p>

> **Status**: v2 shipped across pure Rust `desktop-host` and native `gpui`: **in-process co-control** — native `browser_*` tools (`ToolRegistry::register_runtime_tool`) share the same `BrowserActuator` and `BrowserViewerTabDriver` with GPUI `BrowserPanelView` and Chat / Agents live preview cards, backed preferentially by the `browser-host` Sidecar binary (`zhuye-browser-host`) with CEF OSR zero-copy rendering (macOS `IOSurface -> CVPixelBuffer -> gpui_kit::surface`, cross-platform SHM triple-buffered BGRA8) and automatic fallback to persistent reused `ExternalCdpEngine` (local Chromium).
> **Goal**: near-native smooth interaction where agent and human always operate on the exact same session and page (supporting `USER_TAKEOVER` / `USER_STOP`, multi-tab `Parked` liveness, and high-risk action approval).
> **Related**: [../architecture/capabilities.en.md](../architecture/capabilities.en.md) (Controlled Browser F39 & ledger), protocol/SHM crate `crates/browser-ipc/`, and Sidecar crate `crates/browser-host/`.

## 1. Dual-Engine Architecture & Zero-Copy Frame Stream

```
Agent (`browser_*` tools) / UI (`BrowserPanelView` · `BrowserLivePreviewCard`)
        │
        ▼
BrowserActuator (`crates/desktop-host/src/browser_backend/actuator.rs`)
   ├── Tab lifecycle & parking (`Active` / `Parked` / `Closed`)
   ├── Session lease / `USER_TAKEOVER` / `USER_STOP` (`CancellationToken` immediate abort)
   ├── Security policy (URL scheme / SSRF block · human confirmation on Parked sensitive sites · controlled download/upload)
   └── `BrowserEngine` abstraction (runtime auto-selection)
         ├── Primary: `CefSidecarEngine` ──(TCP JSON IPC + IOSurface Mach Port / SHM triple-buffer BGRA8)──► `zhuye-browser-host`
         └── Fallback: `ExternalCdpEngine` ──(local Chrome + per-tab persistent reused CDP WS)──► isolated Chromium profile
```

- **Event-driven, zero polling**: `HostPlatformSink::prefers_binary_browser_frames() -> true` pushes `BrowserFramePayload` and `BrowserWorkbenchSnapshot` directly into `crates/gpui/src/stores/browser_store.rs` (`BrowserStoreHandle`), eliminating fixed polling timers and redundant JPEG Base64 round-trips.
- **macOS zero-copy**: `crates/gpui/src/widgets/browser/surface_mac.rs` composes frames into Metal directly via `IOSurfaceRef::lookup_from_mach_port` -> `CVPixelBufferCreateWithIOSurface` -> `gpui_kit::surface`.

## 2. In-Process Native Agent Tools & `USER_TAKEOVER`

`crates/desktop-host/src/browser_backend/` (`agent_tools` / `agent_tools_interact` / `agent_tools_capture` / `agent_tools_debug` / `agent_tools_state` / `agent_tools_playwright`) registers **13 native tools** during host setup (disable via `ZHUYE_DISABLE_NATIVE_BROWSER=1`):

- **Navigation & interaction**: `browser_tabs` (`list` / `open` / `switch` / `park` / `close`), `browser_navigate` (`goto` / `back` / `forward` / `reload` / `stop`), `browser_snapshot` (including cross-origin OOPIF subframe indices and diagnostic summary), `browser_interact` (`ref`/`selector`/`frame_id`-based `click`/`double_click`/`right_click`/`fill`/`type`/`press`/`scroll`/`hover`/`drag`/`select_option`/`upload_file`, piercing Shadow DOM), `browser_screenshot` (viewport / full-page capture and `export_pdf`), `browser_eval` (`Page.createIsolatedWorld` isolated world + `frame_id` subframe forwarding, `PermissionMode::Prompt` + `RiskLevel::High`).
- **Playwright-parity debugging & state**: `browser_console` (structured console logs / uncaught exception stacks), `browser_network` (status filtering + `Network.getResponseBody`), `browser_wait` (`selector`/`text`/`url_contains`/`network_idle`/`js` auto-wait), `browser_emulate` (responsive viewport presets, `prefers-color-scheme` dark/light emulation, offline network throttling), `browser_storage` (cookies, `localStorage`, `Page.addScriptToEvaluateOnNewDocument`), `browser_route` (`Fetch.requestPaused` URL mock/block rules), and **`browser_playwright`** (host-driven `@playwright/cli` covering `tracing-start/stop`, `video-start/stop`, `recording-start/stop`, `run-code`, `Firefox/WebKit`, and one-click `attach_current_browser` `--cdp` attachment).

All operations are guarded by `BrowserActuator::run_agent_op` leases and cancellation (if a target tab is `Parked`, the compositor wakes briefly for the op and returns to `Parked` afterward). When the user clicks **Take Over** or **Stop** on the Canvas floating bar, toolbar, Agents tab, or Chat live-preview card, the active `CancellationToken` cancels immediately and returns structured `USER_TAKEOVER` / `USER_STOP`.

## 3. Native Frontend Interaction & Independent Extension Distribution

- **CJK IME & shortcuts**: `BrowserCanvasView` implements `gpui_kit::EntityInputHandler` (preedit `ImeSetComposition` / commit `InsertText` / candidate anchor) alongside `Cmd/Ctrl+R`, `Cmd+[` / `]`, and `Cmd+T`.
- **Co-sourced live preview card**: `crates/gpui/src/widgets/browser/live_preview.rs` renders the shared GPU frame stream and takeover controls in both active Chat `browser_*` activity groups and the right-dock `Agents` tab.
- **Synchronized release packaging, global/CN mirror failover & offline import**: `.github/workflows/release.yml` triggers `.github/workflows/browser-runtime.yml` via `workflow_call` on main `v*` tags (with `browser-runtime-v*` and `workflow_dispatch` retained for out-of-band hotfixes), building the CEF runtime and real `--features cef-osr` Sidecar across 5 architectures via `scripts/package-browser-runtime.sh` and `scripts/gen-browser-runtime-manifest.sh`, uploading `.tar.xz` archives + `browser-runtime-manifest.json` onto the matching `v*` Release (and updating the rolling `browser-runtime-latest` alias). Host downloaders (`cef_download.rs` + `cef_installer.rs` + `cef_archive.rs`) cascade through `browser-runtime-latest` -> matching `v*` -> Atom/API/HTML discovery (Atom & REST API route via `gh-proxy.com` with direct GitHub failover, honoring persisted global `DownloadAccelerationOptions` mode) layered over `custom prefix` -> `gh-proxy.com` -> `ghfast.top` -> direct GitHub, HTTP `Range` 206 resume, mandatory SHA-256 verification, zip-slip / symlink-escape guards, and local `.tar.xz` offline import.
- **Panel & Extension Center entry points**: Extension Center plugin pages expose `crates/gpui/src/ui/knowledge/browser_runtime_card.rs` (CEF OSR custom mirror prefix, one-click install, offline `.tar.xz` import, and uninstall) alongside `crates/gpui/src/ui/knowledge/playwright_cli_card.rs` (`@playwright/cli` + official `SKILL.md` sync, on-demand Chromium/Firefox/WebKit install, and `--cdp` attach status); the Browser panel toolbar provides live engine switching (CEF OSR <-> Chrome CDP) and one-click `DevTools` launch.

## 4. Profile Isolation & Side-by-Side Compatibility

Per-engine profile directories prevent concurrent DB / Keychain lock conflicts: local Chrome CDP continues using `$ZHUYE_HOME/browser-profile` (`DevToolsActivePort`), while embedded CEF OSR uses `$ZHUYE_HOME/cef-profile` (`DevToolsActivePort`), and `ZHUYE_BROWSER_EXECUTABLE` can override Chrome binary discovery. `devtools_inspect_url` and `browser_playwright` (`attach_current_browser: true`) route ports according to the active engine, keeping `zhuye-agent/plugins/browser` (`agent-browser`) and `chrome-devtools-mcp` interoperable as read-only / DevTools bypass paths.
