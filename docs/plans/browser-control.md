# 规划：内置浏览器控制（Actuator 共控 + CEF Sidecar / 持久 CDP 双引擎）

<p align="center">
  <b>中文</b> · <a href="browser-control.en.md">English</a>
</p>

> **状态**：v2 全三阶段已在纯 Rust 宿主机与 GPUI 原生前端落地：**进程内同源共控**——Agent 原生工具 `browser_*`（`ToolRegistry::register_runtime_tool`）与桌面 GPUI `BrowserCanvasView` / Chat & Agents 实时预览卡共用同一套 `BrowserActuator` 与 `BrowserViewerTabDriver`，优先通过独立进程 Sidecar（`browser-host` / 二进制 `zhuye-browser-host`）走 CEF OSR 零拷贝渲染（macOS `IOSurface -> CVPixelBuffer -> gpui_kit::surface` / 跨平台 SHM三缓冲 BGRA8），无 CEF 运行时自动回退持久复用的 `ExternalCdpEngine`（本机 Chromium）。
> **目标**：交互顺滑接近原生内嵌浏览器；Agent 与人类操作始终作用于同一会话/同一页面（支持 `USER_TAKEOVER` / `USER_STOP`、多标签页 `Parked` 保活与高危操作审批）。
> **关联**：[../architecture/capabilities.md](../architecture/capabilities.md)（受控浏览器 F39 与闭合台账）；协议与共享内存 crate `crates/browser-ipc/` 与 Sidecar crate `crates/browser-host/`。

## 1. 双引擎架构与零拷贝帧流

```
Agent (`browser_*` tools) / UI (`BrowserPanelView` · `BrowserLivePreviewCard`)
        │
        ▼
BrowserActuator (`crates/desktop-host/src/browser_backend/actuator/mod.rs`)
   ├── 标签页状态与停泊（Active / Parked / Closed）
   ├── Session Lease / `USER_TAKEOVER` / `USER_STOP`（`CancellationToken` 即时中止）
   ├── 安全策略（URL scheme/SSRF 拦截 · 敏感站点 Parked Op 人工确认 · 受控下载/上传）
   └── BrowserEngine 抽象（运行时自动择优）
         ├── 首选：`CefSidecarEngine` ──(TCP JSON IPC + IOSurface Mach Port / SHM 三缓冲 BGRA8)──► `zhuye-browser-host`
         └── 回退：`ExternalCdpEngine` ──(本机 Chrome + 每标签持久复用 CDP WS)──► 隔离 profile Chromium
```

- **事件驱动零轮询**：`HostPlatformSink::prefers_binary_browser_frames() -> true` 直推 `BrowserFramePayload` 与 `BrowserWorkbenchSnapshot` 到 `crates/gpui/src/stores/browser_store.rs`（`BrowserStoreHandle`），彻底消除 8ms 定时器空转与 JPEG Base64 冗余编解码。
- **macOS 零拷贝**：`crates/gpui/src/widgets/browser/surface_mac.rs` 通过 `IOSurfaceRef::lookup_from_mach_port` -> `CVPixelBufferCreateWithIOSurface` 直接交 `gpui_kit::surface` Metal 合成。

## 2. 进程内原生 Agent 工具面与 `USER_TAKEOVER`

`crates/desktop-host/src/browser_backend/`（`agent_tools` / `agent_tools_interact` / `agent_tools_capture` / `agent_tools_debug` / `agent_tools_state` / `agent_tools_playwright`）在宿主安装期自动注册 **13 项原生工具**（可用 `ZHUYE_DISABLE_NATIVE_BROWSER=1` 禁用）：

- **页面浏览与交互**：`browser_tabs`（`list` / `open` / `switch` / `park` / `close`）、`browser_navigate`（`goto` / `back` / `forward` / `reload` / `stop`）、`browser_snapshot`（含跨域 OOPIF 子帧索引与诊断摘要）、`browser_interact`（基于 `ref`/`selector`/`frame_id` 的 `click`/`double_click`/`right_click`/`fill`/`type`/`press`/`scroll`/`hover`/`drag`/`select_option`/`upload_file`，穿透 Shadow DOM）、`browser_screenshot`（常规/整页截图与 `export_pdf`）、`browser_eval`（`Page.createIsolatedWorld` 隔离世界 + `frame_id` 子帧透传，`PermissionMode::Prompt` + `RiskLevel::High`）。
- **Playwright 对等调试与状态操控**：`browser_console`（结构化控制台日志/未捕获异常堆栈）、`browser_network`（请求状态筛选 + `Network.getResponseBody`）、`browser_wait`（`selector`/`text`/`url_contains`/`network_idle`/`js` Auto-Wait）、`browser_emulate`（响应式视口预设、`prefers-color-scheme` 暗亮主题、网络离线仿真）、`browser_storage`（Cookie、`localStorage`、`Page.addScriptToEvaluateOnNewDocument`）、`browser_route`（`Fetch.requestPaused` URL 规则 Mock 与阻断）、以及 **`browser_playwright`**（宿主机直控 `@playwright/cli`，覆盖 `tracing-start/stop`、`video-start/stop`、`recording-start/stop`、`run-code`、`Firefox/WebKit` 与 `attach_current_browser` 一键 `--cdp` 附着）。

所有动作受 `BrowserActuator::run_agent_op` 租约与取消保护（若目标页处于 `Parked` 停泊态则操作期间自动短暂唤醒合成器并在结束后恢复）；用户在 Canvas 浮条、工具栏、Agents 标签或 Chat 活动预览卡点击 **接管（Take Over）** 或 **停止（Stop）** 时，立刻取消 `CancellationToken` 并返回结构化 `USER_TAKEOVER` / `USER_STOP`。

macOS 安装包采用 ULMO 压缩并保留完整 CEF 语言资源。Linux 和 Windows 分别使用更高压缩等级，发布构建比较同一输入的基线体积。离线构建要求本地具有匹配版本和架构的 CEF Minimal SDK。

## 3. 原生前端交互与内置 CEF 打包分发

- **CJK 输入法与快捷键**：`BrowserCanvasView` 实现 `gpui_kit::EntityInputHandler`（Preedit `ImeSetComposition` / 上屏 `InsertText` / 候选框锚点）及 `Cmd/Ctrl+R`、`Cmd+[` / `]`、`Cmd+T`。
- **同源实时预览卡**：`crates/gpui/src/widgets/browser/live_preview.rs` 在 Chat 运行中 `browser_*` 活动组与右侧 Dock `Agents` 标签共享同一 GPU 帧显示与接管操作。
- **开箱内置 CEF OSR（全平台打包 + 开发态自动回退）**：`scripts/build.sh` 与 `scripts/stage-cef-bundle.sh` 在 macOS / Linux / Windows 全部安装包中直接编译 `--features cef-osr` Sidecar（`zhuye-browser-host`）并内置裁剪后 CEF 158 运行时（macOS 为签名封印完备的 `ZhuyeBrowserHost.app` + 5 个 `Helper*.app` + `Chromium Embedded Framework.framework` + `Contents/Resources/runtime-meta.json`；Linux/Windows 为平铺 Sidecar + `cef/` 与 WiX `CefComponents`），发布即就绪无需额外联网下载；仅在未打包 `cargo run` 开发构型且未提供 `ZHUYE_CEF_DIR` / `target/*/build/cef-dll-sys-*/out` 时自动回退本机 Chrome CDP。
- **面板与扩展中心入口**：扩展中心插件页提供 `crates/gpui/src/ui/knowledge/extensions/browser_runtime_card.rs`（只读内置 CEF OSR 就绪状态与架构说明）与紧邻的 `crates/gpui/src/ui/knowledge/extensions/playwright_cli_card.rs`（`@playwright/cli` + 官方 `SKILL.md` 一键同步、Chromium/Firefox/WebKit 按需安装及 `--cdp` 附着态显示）；浏览器面板工具栏提供引擎切换（CEF OSR ↔ Chrome CDP）与 `DevTools` 一键调试启动。

## 4. 旁路兼容

按引擎隔离 Profile 目录，避免并发或多版本切换时出现文件锁与 Keychain 冲突：本机 Chrome CDP 沿用 `$ZHUYE_HOME/browser-profile`（`DevToolsActivePort`），内嵌 CEF OSR 使用 `$ZHUYE_HOME/cef-profile`（`DevToolsActivePort`）。`devtools_inspect_url` 与 `browser_playwright`（`attach_current_browser: true`）按当前运行引擎路由端口，CLI 侧独立浏览器 shim（`Asketisch/ZhuYe-Plugins` 的仅 CLI `browser` 插件 / `agent-browser`）与 `chrome-devtools-mcp` 可继续作为只读/DevTools 旁路互操作。
