# crates/gpui/src/ui/conversation/takeover/ —— 交互接管卡片

> **何时读我**：修改审批 / 问答 / MCP Elicitation 接管卡片前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `mod.rs` | takeover 子域。 |
| `takeover_elicitation.rs` | MCP Elicitation 接管面板：按服务端 schema 收集表单，或引导 URL 授权。 |
| `takeover_elicitation_tests.rs` | MCP Elicitation 表单回执组装（单测）与接管面板的无头渲染 / 交互测试。 |
| `takeover_question.rs` | Composer 接管交互区的多轮问答向导逻辑与卡片渲染。 |
| `takeovers.rs` | Composer 接管交互区（工具/Hook 审批 + AskUser 输入；问答向导拆至 `takeover_question`， |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 父模块 `mod.rs` 保留 `use takeover::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::takeover::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
