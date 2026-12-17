# crates/desktop-host/src/state/construct/ —— 线程构造与装配

> **何时读我**：修改 `install_agent_thread` / `construct_thread`、会话依赖装配、exec 专属工具或 model spec 解析前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `exec_tools.rs` | exec 专属工具的桌面注册 —— `memory` / `preference` / `cron` / `queue` / `goal`。 |
| `hosted.rs` | `construct_hosted_thread` —— 为 Tailscale P2P `ws_session` 构造完全隔离宿主托管 `AgentThread`。 |
| `install.rs` | `install_agent_thread` —— 二段构造的第二阶段。 |
| `memory_consolidation.rs` | 后台记忆整理 —— 定期把 MEMORY.md 的同名条目合并、剔除空条目。 |
| `mod.rs` | construct 子域。 |
| `model_spec.rs` | model spec 解析专题（自 `agent.rs` 拆出，文件预算棘轮）： |
| `session_deps.rs` | 会话级依赖装配 —— 上游 `zhuye-session` 装配单源的桌面落点。 |
| `thread_factory.rs` | `construct_thread` —— 把 install 与 rebind 共享的 AgentThread 构造路径 |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 父模块 `state.rs` 保留 `use construct::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::construct::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
