# crates/gpui/src/ui/conversation/chat/ —— 主聊容器与首页

> **何时读我**：修改聊天主视图、顶栏、远程状态、首页 Hero 或聊天交互回归测试前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `background_strip_tests.rs` | 后台进程状态条与侧栏活跃标记在 GPUI 渲染层中的行为测试。 |
| `chat_goal.rs` | `ChatView` 与工作区胶囊 / Goals 页签共享的 Goal 断点恢复、继续与放弃组件及动作，并承载 Failover 顶部提示横幅。 |
| `chat_header.rs` | 主聊天区域顶部标题栏、子代理只读查看横幅与右侧 Diff 分屏面板子视图。 |
| `chat_ops.rs` | `ChatView` 会话绑定、重放加载、Fork/Rewind/Edit/Regenerate/Continue 动作与轨迹视图渲染。 |
| `chat_remote.rs` | `ChatView` SSH 与 Tailscale 同账号 P2P 远程会话状态徽章、断线保持横幅、`--resume` 重连、`known_hosts` 弹窗集成与重绘指纹计算。 |
| `chat_send_tests.rs` | 工作区新建会话、首条消息自动建绑、安装期等待、失败显式报错与消息流/输入框布局回归测试。 |
| `chat_ux_tests.rs` | 消息流智能吸底滚动、多题问答向导（单选跳转/上下题/提交门控）与计划状态胶囊回归测试。 |
| `chat_view.rs` | 主聊天区域控制器与视图（WorkHead、ViewRing、ContextBanner、Failover 横幅、Hero <-> Chat 过渡及分屏 Diff）。 |
| `home.rs` | 对话英雄态主页视图（烛夜动态徽记 + 问候语 + 当前工作区指示）。 |
| `mod.rs` | chat 子域。 |
| `scroll_and_goal_tests.rs` | 长会话滚轮/滚动条置顶、旧版截断说明横幅，以及 Chat/胶囊/Goals 页 Goal 断点恢复端到端测试。 |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 父模块 `mod.rs` 保留 `use chat::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::chat::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
