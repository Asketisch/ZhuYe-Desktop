# crates/gpui/src/ui/conversation/activity/ —— 混合活动聚合

> **何时读我**：修改回合内命令 / 子代理 / 思考的混合活动聚合与摘要前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `activity_rows.rs` | 二级默认折叠的活动聚合容器（混合工具执行 + 推理思考）： |
| `activity_summary.rs` | 活动聚合区顶部摘要格式化：运行态优先展示当前正在执行的工作，完成态汇总命令与思考次数。 |
| `activity_tests.rs` | 混合活动聚合折叠（多命令执行 + 推理思考二级默认折叠）无头 GPUI 集成测试。 |
| `mod.rs` | 回合消息分组归并与单轮文件改动提取（隔离并跳过历史残留 `SubagentTool`/`SubagentMessage`，仅在 `ActivityStep.child_id` 透传父级委派工具跳转目标）。 |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 800 行、注释一律中文。
- 父模块 `mod.rs` 保留 `use activity::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::activity::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
