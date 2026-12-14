# crates/desktop-host/src/browser_backend/cef/ —— CEF OSR 引擎与 IPC

> **何时读我**：修改内置 CEF OSR 引擎、与 Sidecar 的 IPC 或 macOS IOSurface 帧桥前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `cef_engine.rs` | `CefSidecarEngine` —— 独立 `zhuye-browser-host` 子进程客户端（实现 [`BrowserEngine`]）。 |
| `cef_ipc.rs` | `CefSidecarEngine` IPC 异步读帧与消息分发辅助模块（由 `cef_engine.rs` 拆出，守 500 行预算）。 |
| `mach_surface.rs` | macOS 零拷贝 `IOSurface` 宿主接收线程：直收 CEF Sidecar 经 Mach IPC 传来的帧句柄并零拷贝投递至 GPUI。 |
| `mod.rs` | cef 子域。 |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 父模块 `browser_backend.rs` 保留 `use cef::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::cef::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
