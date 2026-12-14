# crates/desktop-host/src/browser_backend/agent_tools/ —— 原生 Agent 浏览器工具集

> **何时读我**：修改进程内原生 `browser_*` Agent 工具前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `agent_tools_capture.rs` | 桌面进程内原生 Agent 浏览器工具：截图/整页长图/PDF 导出（`browser_screenshot`）与隔离世界/子帧 JS 求值（`browser_eval`）。 |
| `agent_tools_debug.rs` | 开发与调试级原生浏览器工具：`browser_console`、`browser_network`、`browser_wait`、`browser_emulate`。 |
| `agent_tools_interact.rs` | 桌面进程内原生 Agent 浏览器工具集（交互、高阶网页操控、整页截图/PDF 与跨域子帧求值）。 |
| `agent_tools_playwright.rs` | 第 13 个原生浏览器工具 `browser_playwright`：宿主机直控驱动 `@playwright/cli`。 |
| `agent_tools_state.rs` | 全能网页状态与网络拦截工具：`browser_storage`（Cookie/Storage/InitScript）与 `browser_route`（Mock API/改 Header/屏蔽请求）。 |
| `agent_tools_tests.rs` | Phase 2B 原生浏览器工具（12 个工具、OOPIF 子帧透传、Fetch 拦截、Parked 自动唤醒与安全校验）单测。 |
| `mod.rs` | 桌面进程内原生 Agent 浏览器工具集（对标 `browser_viewer` Actuator + CDP 直控）。 |
| `output.rs` | 原生浏览器工具的统一文本输出构造（成功 / 失败两态 `ToolOutput`）。 |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 父模块 `browser_backend.rs` 保留 `use agent_tools::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::agent_tools::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
