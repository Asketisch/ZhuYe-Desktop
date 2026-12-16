# crates/gpui/src/stores/session/ —— 会话状态与后台会话

> **何时读我**：修改单会话状态、后台会话表或会话切换行为前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `background_sessions.rs` | 后台运行会话缓存与切换投影（直接托管有界 `SessionState`，消除字段镜像漂移与内存无界增长）。 |
| `mod.rs` | session 子域。 |
| `session_state.rs` | 会话级前端状态切片（与进程级全局镜像隔离，含 `history_truncated` 与 `recoverable_goal`，作为切换重置与后台托管的单一事实源）。 |
| `session_switch_tests.rs` | 会话切换、单一重置事实源、跨会话队列隔离与后台运行态校准测试。 |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 父模块 `mod.rs` 保留 `use session::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::session::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
