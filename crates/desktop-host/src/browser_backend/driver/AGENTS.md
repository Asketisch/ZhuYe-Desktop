# crates/desktop-host/src/browser_backend/driver/ —— Tab 驱动层

> **何时读我**：修改浏览器标签驱动、调试与设备仿真前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `driver_debug.rs` | 面向开发调试与高阶网页操控的驱动扩展原语（OOPIF 子帧透传、Shadow DOM、拖拽、文件注入、Auto-Wait、仿真与 PDF）。 |
| `driver_emulation.rs` | 浏览器截屏/PDF 导出、Auto-Wait 等待条件与设备/媒体/离线仿真原语。 |
| `mod.rs` | `BrowserViewerTabDriver` —— 对标嵌入式浏览器的页面级 CDP 统一驱动器。 |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 父模块 `browser_backend.rs` 保留 `use driver::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::driver::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
