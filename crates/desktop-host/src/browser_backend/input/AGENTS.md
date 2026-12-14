# crates/desktop-host/src/browser_backend/input/ —— 输入事件与键码

> **何时读我**：修改浏览器输入事件映射与键码表前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `input_tests.rs` | 浏览器输入事件单元测试。 |
| `keycodes.rs` | 受控浏览器键盘虚拟键码与标准 DOM `KeyboardEvent.code` 映射。 |
| `mod.rs` | 面板输入注入：把桌面面板的鼠标 / 滚轮 / 键盘事件转成 CDP Input 域命令。 |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 父模块 `browser_backend.rs` 保留 `use input::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::input::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
