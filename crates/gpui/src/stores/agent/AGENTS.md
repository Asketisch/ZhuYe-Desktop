# crates/gpui/src/stores/agent/ —— AgentStore 与会话副作用

> **何时读我**：修改 `AgentStore` 的动作 / 读取 / 副作用实现或会话级副作用前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `agent_effects.rs` | `AgentStore` 副作用调度与通知/重同步辅助实现（含统一排空入口 `try_drain_queued_message`、Failover 结果派发入口与 `quota_exhausted` 消费；保持主 store 文件 ≤ 500 行）。 |
| `agent_failover.rs` | `AgentStore` 跨模型组 Failover 副作用：按引擎路由信号 / 额度耗尽事件 / 错误判决三类证据评估切组、持久化 `[active].group` 并处理「已落盘但重载失败」的落盘结果。 |
| `agent_ingest.rs` | 窗口-会话严格绑定（`WindowSessionBinding`）、`clear_to_home_with_workspace` 与 `ingest_scoped_batch` 单一作用域事件分流（`sync_goal_snapshot_for_window` 先于 `dispatch_effects` 执行并对同批 `GOAL_*` 异常屏蔽排空）。 |
| `agent_store.rs` | GPUI 前台核心 Agent 状态实体（整合后台切换、水合绑定含 `remote_host` / `history_truncated` / `recoverable_goal` 同步、等待期自动入队、自动压缩与 Failover）。 |
| `agent_store_actions.rs` | `AgentStore` 对外语义写操作收口（含 `complete_goal_exit`、`clear_recoverable_goal_and_drain`、`continue_mounted_goal` 及 `steer_now_from_queue` 非运行态直发）。 |
| `agent_store_ops.rs` | AgentStore 的交互回执响应、转向提交、未绑定远端工作区延迟 SSH 建连晋升 `promote_pending_remote_session` 与新会话偏好固定委托。 |
| `agent_store_reads.rs` | `AgentStore` 只读投影与查询接口（含 `remote_host_by_session` 远程主机映射；与写变更/异步副作用隔离）。 |
| `mod.rs` | agent 子域。 |
| `session_effects.rs` | 会话策略读取快照与跨 Store/宿主机副作用统一调度器（含 `apply_effort_selection`、`pin_created_session_defaults` 与 `sync_bound_session_policies`）。 |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 父模块 `mod.rs` 保留 `use agent::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::agent::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
