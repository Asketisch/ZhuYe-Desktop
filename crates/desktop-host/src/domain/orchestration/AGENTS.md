# crates/desktop-host/src/domain/orchestration/ —— 多 Agent 编排领域

> **何时读我**：修改讨论 / DAG 流水线领域逻辑前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `discussion.rs` | 多 agent 讨论 —— GUI 对应 CLI `zhuye discussion run / ls`。 |
| `discussion_events.rs` | Event and history helpers for the desktop discussion adapter. |
| `mod.rs` | orchestration 子域。 |
| `pipeline.rs` | DAG 流水线 —— GUI 对应 CLI `zhuye pipeline run / team`。 |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 父模块 `mod.rs` 保留 `use orchestration::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::orchestration::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
