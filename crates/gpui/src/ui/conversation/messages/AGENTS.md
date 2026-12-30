# crates/gpui/src/ui/conversation/messages/ —— 消息流与回合卡片

> **何时读我**：修改消息列表、消息行、滚动跟随、队列条、改动摘要或问答选项卡前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `message_items.rs` | 聊天消息流单条非实体子组件（子代理提示 / 系统注释 / 错误卡 / 压缩统计 / 计划草稿；`CachedTurnData` 与指纹同步包含 `complete_status`）。 |
| `message_list.rs` | 可滚动消息流容器（顶部截断提示 / 用户气泡 / Assistant Markdown 缓存 / Turn 操作簇 / 排队队列条目）。 |
| `message_notices.rs` | 消息流顶部历史提示条组件（渲染旧版 3 分片上限导致早期记录被轮转清除的诚实说明横幅 `render_truncated_history_notice`）。 |
| `message_rows.rs` | 单轮消息渲染块（用户附件缩略图 / Thinking 折叠 / 工具活动分组 / 运行中尾部 `render_turn_in_progress_row` / 未完成终态告警 `render_incomplete_turn_notice` 与 `turn-continue`，并重导出本轮改动卡）。 |
| `mod.rs` | messages 子域。 |
| `question_card.rs` | 会话消息流内的只读历史问题选项卡组件（支持多题页签切换、选项高亮、自定义回答展示与块分派 `render_history_question_card_for_block`）。 |
| `question_card_tests.rs` | 问题选项卡（`ask_user_question`）在消息流中实时展示、页签切换、跳过/超时与历史回放渲染测试。 |
| `queue_strip.rs` | 排队跟进消息条组件（队列查看、Goal/后台命令/续跑等待与未完成留存原因提示、立即注入 steer、移出队列）。 |
| `scroll_follow.rs` | 对话消息流智能吸底状态机（默认跟随新消息到底部；用户主动上滑让位，滑回底部或切会话/发新消息时恢复）。 |
| `turn_changes.rs` | 对话单轮末尾「本轮改动」文件列表与就地 Diff 展开卡。 |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 800 行、注释一律中文。
- 父模块 `mod.rs` 保留 `use messages::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::messages::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
