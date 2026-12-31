# crates/gpui/src/stores/replay/ —— 会话回放与对账

> **何时读我**：修改会话 JSONL 回放与对账逻辑前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `mod.rs` | Rollout JSONL 记录流重放重构器（含宿主运行态保留 `turns_from_rollout_with_live`）。 |
| `replay_reconcile.rs` | Rollout JSONL 重放时的工具状态、回合终止处置对账（含 `finalize_replayed_turns`、缺失终态 `InputDisposition` 的截断回合收敛为 `Aborted`、`promoted` 终态 `max_iterations` / `token_budget_exceeded` 恢复）与旧版截断检测（`detect_truncated_history`）辅助函数。 |
| `replay_tokens.rs` | Rollout JSONL 累计 Token 用量与缓存状态重构器（`tokens_from_rollout`）。 |
| `replay_tests.rs` | Rollout 重放（消息/附件/Todo/Token 用量与缓存快照重构）单元测试。 |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 800 行、注释一律中文。
- 父模块 `mod.rs` 保留 `use replay::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::replay::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
