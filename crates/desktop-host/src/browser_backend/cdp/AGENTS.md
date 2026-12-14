# crates/desktop-host/src/browser_backend/cdp/ —— CDP 通道与诊断

> **何时读我**：修改 CDP 直连、事件诊断解析或路由前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `cdp_diagnostics.rs` | 统一 CDP 诊断事件解析、Console/Network 环形缓冲模型、OOPIF 子帧索引与 Fetch 拦截路由引擎。 |
| `cdp_diagnostics_tests.rs` | CDP 诊断事件解析单元测试。 |
| `cdp_route.rs` | CDP Fetch 请求拦截与 Mock 路由规则引擎（等价 Playwright `page.route`）。 |
| `mod.rs` | 极简 CDP(Chrome DevTools Protocol)客户端:WebSocket + JSON-RPC 2.0, |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 父模块 `browser_backend.rs` 保留 `use cdp::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::cdp::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
