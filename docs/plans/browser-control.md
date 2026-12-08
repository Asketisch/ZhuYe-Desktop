# 规划：内置浏览器控制（submodule 插件 + 桌面面板）

<p align="center">
  <b>中文</b> · <a href="browser-control.en.md">English</a>
</p>

> **状态**：v1 已落地（纯 Rust GPUI 形态）：**双通道一实例**——agent 控制通道走上游 `plugins/browser` 插件（v0.2 shim + agent-browser 后端，30+ MCP 工具）；桌面显示/交互通道走宿主 `browser_backend`（CDP screencast 帧流 + 面板输入注入），UI 为底部停靠「浏览器」页签。
> **待办**：真机画面与 agent 控制联动的实机验收（面板画面为实机验收项）。
> **目标**：agent 能控制一个本机浏览器（导航/点击/输入/截屏/读页面结构），桌面端同时实时展示被控页面，且用户可在面板中直接操作同一页面。
> **关联**：[../capabilities.md](../capabilities.md) 浏览器控制（F39）行；上游 `zhuye-agent/crates/integrations/zhuye-browser/` 与 `zhuye-agent/plugins/browser/`。

## 1. 形态（已落地）

**被控端 = 本机 Chrome / Edge / Chromium；agent 控制与桌面显示是两条独立连接、同一浏览器实例。** 跨仓共享同一发现契约：隔离 profile 目录 `$ZHUYE_HOME/browser-profile`（回落相对 `.zhuye/browser-profile`，实现在上游 `zhuye-browser::chrome::profile_dir`）下的 `DevToolsActivePort` 文件——**谁先启动浏览器谁持有，后到方 attach 同一实例**；无实例时由插件 shim 启动 headless 新实例（隔离 profile）。不下载浏览器（上游对 CDP 连接失败只报错、不回退自启/下载）。

## 2. 显示 / 交互通道（桌面面板）

实现链路（桌面宿主 + GPUI）：

- **后端**：`crates/zhuye-desktop-host/src/browser_backend.rs`——Page 级 CDP 连接 + `Page.startScreencast`（JPEG，逐帧确认）；子模块 `input`（事件→CDP 换算纯函数）/ `nav`（导航命令各开短连接，不与 screencast 抢连接）/ `page`（帧流 + 输入 + 视口量测会话循环）；screencast 循环跟踪 `Page.frameNavigated` 兜底记录最新 URL。
- **帧流**：帧经单槽最新覆盖推送（`HostRuntime::latest_browser_jpeg`），GPUI 侧 `crates/zhuye-gpui/src/widgets/browser/`（`BrowserCanvasView`）按 `browser_frame_seq` 序列号以 8ms 轮询原子计数器，后台线程池解码最新帧（JPEG → BGRA `RenderImage`），积压旧帧自动丢弃——无 Base64 中转。
- **输入**：同一条 page 级连接兼作输入通道——面板鼠标（按下/移动/抬起/滚轮）与键盘事件归一化到 `[0,1]` 坐标，经 `crates/zhuye-gpui/src/widgets/browser/input.rs` 换算 CDP 命令，由 `zhuye_desktop_host::services::browser::dispatch_input` 注入（`Input.dispatchMouseEvent` / `Input.dispatchKeyEvent`）；后端按页面 CSS 视口换算实际坐标。面板因此是**真可交互**的浏览器。
- **导航与设备模拟**：地址栏导航 / 后退 / 前进 / 刷新走短连接命令（`services::browser::{navigate,back,forward,reload}`）；设备尺寸预设（桌面 1280×800 / 平板 768×1024 / 手机 390×844）必须走持续 page 会话（临时会话断开时覆盖失效，`services::browser::set_device`）。
- **UI 挂载**：`crates/zhuye-gpui/src/ui/workbench/browser_panel.rs`（`BrowserPanelView`：地址栏 + 导航按钮 + 设备预设 + 本地开发端口扫描 `services::preview::PortProbe`）包装 `BrowserCanvasView`，作为**底部停靠（BottomDock）页签**挂载（`crates/zhuye-gpui/src/ui/harness/dock.rs` `DockTabKind::Browser`，含 dock 快捷按钮与命令面板入口）。不在 `NavRoute` 路由表中。
- **诊断**：`zhuye_desktop_host::services::browser::browser_env` 暴露 `ZHUYE_BROWSER_EXECUTABLE` 覆盖状态与 profile 目录。

## 3. 控制通道（agent 侧插件）

上游 `zhuye-agent/plugins/browser/`（v0.2，agent-browser 后端）：

- MCP stdio server `bin/zhuye-browser-server` 为**shim**：① 按 `DevToolsActivePort` 契约确保本机浏览器实例（attach 已运行实例或启动 headless 新实例）；② 定位 agent-browser（`ZHUYE_AGENT_BROWSER` → 随包捆绑 bin → PATH 兜底）；③ 以 `AGENT_BROWSER_CDP=<ws 端点>` + 全新独立 session（`zhuye-p<pid>-t<secs>` 前缀，不碰用户自用会话）spawn `agent-browser mcp`，stdio 行代理透传上游工具面。
- 工具面由 agent-browser 定义，共 30+：常用 `agent_browser_open` / `agent_browser_snapshot`（可及性快照，元素带 `[ref=eN]` 引用）/ `agent_browser_click` / `agent_browser_fill` / `agent_browser_press` / `agent_browser_scroll` / `agent_browser_screenshot` / `agent_browser_close`。宿主侧工具名为 `mcp__plugin:browser:*`，天然落 MCP 权限 floor 与审批面。
- 源码以 `third_party/agent-browser` submodule 钉住（Apache-2.0）。

## 4. 安全边界

- CDP 仅回环（DevToolsActivePort 端点为本机回环地址）；隔离 profile，用户主 profile 永不触碰。
- 插件 shim attach-only：不下载浏览器、CDP 连接失败只报错；agent-browser session 每次全新，保证与本次拉起的浏览器一致。
- 面板与插件并存时共享同一实例（先启动者持有）；双方同时操作同一页面可能互相干扰，属已知行为。
- agent 侧所有工具经 MCP 权限 floor（Prompt 审批），不静默放行。

## 5. 配置与环境变量

| 变量 | 作用 |
|---|---|
| `ZHUYE_BROWSER_EXECUTABLE` | 覆盖浏览器可执行文件发现（桌面面板与插件 shim 共用 `chrome.rs` 发现逻辑） |
| `ZHUYE_AGENT_BROWSER` | 指定 agent-browser 可执行文件（缺省捆绑 bin → PATH） |
| `$ZHUYE_HOME/browser-profile` | 隔离浏览器 profile 与 `DevToolsActivePort` 发现文件所在 |

## 6. 待办

- 实机验收：真机浏览器下「面板画面流畅度 + 面板输入与 agent 操作并存」的联调确认（本仓无浏览器环境时双层降级路径已实现：工具层 Unavailable + 面板空态引导）。
- 后续可选：面板与 agent 操作的焦点仲裁（避免双方同时操作互相干扰）；多 target 支持（当前单实例单页面语义）。
