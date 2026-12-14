# crates/desktop-host/src/state/orchestration/ —— 任务生命周期转发与编排胶水

> **何时读我**：修改 Autopilot / 讨论 / 子代理 / 任务钩子 / 侧通道 / 活动终态补发的宿主侧接线前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `activity.rs` | Activity logger 订阅 task。 |
| `autopilot.rs` | 桌面端 Autopilot 装配层。 |
| `discussion.rs` | 讨论运行态状态。 |
| `mod.rs` | orchestration 子域。 |
| `side_channel_forwarder.rs` | Side-channel 终态事件补发 —— registry 广播 → 协议 `zhuye_event` 通道。 |
| `subagents.rs` | 子代理 + 任务 + 笔记工具的注册 —— 让桌面端 agent **真正能用**这些能力。 |
| `task_hooks.rs` | 将共享 TaskManager 的生命周期事件转发到当前线程的 HookEngine。 |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 父模块 `state.rs` 保留 `use orchestration::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::orchestration::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
