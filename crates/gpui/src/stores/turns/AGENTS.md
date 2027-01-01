# crates/gpui/src/stores/turns/ —— Turn 聚合与问答摘要

> **何时读我**：修改 Turn 聚合、问答与摘要派生前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `mod.rs` | Turn 与 TurnItem 纯变换辅助函数；`ask_user` 且 `secret=true` 时工具输出在界面侧记为 `[REDACTED]`，不回显明文。 |
| `turns_question.rs` | 问题选项卡（`ask_user_question`）在实时流与历史 Rollout 重放间的统一状态解析与合并。 |
| `turns_summary.rs` | Turn 工具参数摘要与工具输出/Diff 解析纯函数。 |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 800 行、注释一律中文。
- 父模块 `mod.rs` 保留 `use turns::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::turns::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
