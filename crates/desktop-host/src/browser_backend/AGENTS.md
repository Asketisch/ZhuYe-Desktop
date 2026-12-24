# crates/desktop-host/src/browser_backend/ —— 浏览器后端

> **何时读我**：修改内置浏览器后端（Actuator / CDP / 引擎 / 原生 Agent 工具 / 输入）前读我；细则按子目录下钻。

## 子目录路由

| 子目录 | 职责 | 读哪篇 |
|---|---|---|
| `actuator/` | 浏览器 Actuator 与事件 | [actuator/AGENTS.md](actuator/AGENTS.md) |
| `agent_tools/` | 原生 Agent 浏览器工具集 | [agent_tools/AGENTS.md](agent_tools/AGENTS.md) |
| `cdp/` | CDP 通道与诊断 | [cdp/AGENTS.md](cdp/AGENTS.md) |
| `driver/` | Tab 驱动层 | [driver/AGENTS.md](driver/AGENTS.md) |
| `cef/` | CEF OSR 引擎与 IPC | [cef/AGENTS.md](cef/AGENTS.md) |
| `input/` | 输入事件与键码 | [input/AGENTS.md](input/AGENTS.md) |

## 根层文件

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `chrome.rs` | 本机 Chrome / Edge / Chromium CDP 探测与隔离启动（`build_launch_args` 注入 `--noerrdialogs`、`--disable-notifications` 及 macOS `--use-mock-keychain`）。 |
| `engine.rs` | 浏览器底层执行引擎抽象（统一 CEF Sidecar 与外部本机 Chrome CDP 降级后端）。 |
| `external_engine.rs` | 外部本机 Chrome / Edge / Chromium 降级执行引擎（实现 [`BrowserEngine`]）。 |
| `nav.rs` | 面板地址输入规范化纯函数（从原短连接模块收敛，导航逻辑已移至 [`super::driver`]）。 |
| `page.rs` | 单标签页持久 CDP WebSocket 会话循环（多路复用：帧流 + 原生输入 + 任意 CDP 命令 + 事件上报）。 |
| `page_events.rs` | 单标签页持久 CDP WebSocket 会话的命令调度、响应分发与事件处理。 |
| `playwright_cli_installer.rs` | Playwright CLI（`@playwright/cli`）隔离安装器、官方技能同步与多内核按需管理器。 |

- 父模块文件 `browser_backend.rs`：受控浏览器后端中枢：多标签页 `BrowserActuator`、CEF Sidecar + 外部 Chromium CDP 双引擎与原生 Agent 工具。

## 本层契约

- 全部 `.rs` 文件 ≤ 500 行、注释一律中文；子目录内模块经父模块 `use <子目录>::…` 再导出垫片保持旧路径，调用方迁完后移除垫片。

## 深入阅读

- [../../AGENTS.md](../../AGENTS.md) — 上级篇（`crates/desktop-host` 层契约）
