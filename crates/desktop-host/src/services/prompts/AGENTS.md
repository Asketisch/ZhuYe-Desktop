# crates/desktop-host/src/services/prompts/ —— 提示词服务

> **何时读我**：修改提示词预设 / 选择服务及未建绑占位线程上的提示词控制前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `mod.rs` | 会话提示词选择、重扫与正文预览服务。 |
| `prompts_tests.rs` | `services::prompts` 目录查询、预览与未绑定会话提示词指令测试。 |
| `prompts_unbound.rs` | 未绑定真实会话（首页占位线程 `sid = None`）时的 `smart-prompt` 控制指令宿主兜底实现。 |

## 本层契约

- 沿用上级篇契约（见 [../../../AGENTS.md](../../../AGENTS.md)）；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 父模块 `mod.rs` 保留 `use prompts::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::prompts::<模块>` 后逐项移除垫片。

## 深入阅读

- [../../../AGENTS.md](../../../AGENTS.md) — 上级篇
