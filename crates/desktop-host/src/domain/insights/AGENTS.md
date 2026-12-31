# crates/desktop-host/src/domain/insights/ —— 只读查询与榜单领域计算

> **何时读我**：修改 LLM 调用记录 / 会话统计查询或模型榜单领域计算前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `leaderboards.rs` | LLM 模型榜单纯领域模型与成本-能力计算内核（与 `ZhuYe-Pages` / `LLMLeaderboards` 口径 1:1 对齐）。 |
| `leaderboards_tests.rs` | 模型榜单领域算法与截断逻辑单元测试。 |
| `mod.rs` | insights 子域。 |
| `stats.rs` | 会话统计只读查询 —— GUI 对应 CLI `zhuye session stats` 与模型级用量。 |
| `traces.rs` | LLM 调用记录(traces)只读查询（复用 `read_session_model_io` 聚合轮转分片） —— GUI 对应 CLI `zhuye traces ls / show`。 |
| `traces_tests.rs` | [`traces`] 模块单元测试。 |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 800 行、注释一律中文。
- 父模块 `mod.rs` 保留 `use insights::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::insights::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
