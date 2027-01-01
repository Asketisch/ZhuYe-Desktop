# crates/gpui/src/ui/conversation/ —— 对话主视图与消息流

> **何时读我**：修改首页 Hero、消息列表、活动聚合、审批 / 问答 / Elicitation 卡片、滚动跟随或会话头部前读我。

## 核心文件导航

- 简洁 `HomeHeroView`（仅徽记・问候・工作区或无工作区提示，开屏主页不展示最近历史会话）
- `MessageListView` + `message_rows` + `message_items`（拆分被动状态项渲染与图片灯箱瓦片并保持各文件 ≤ 400 行，`ThinkingDeltaKind::{Summary, Raw}` 徽章区分推理摘要与原始思维链，运行中回合在工具完成尚未收到回复时通过 `turn_streaming` / `render_turn_in_progress_row` 持续显示「正在进行中」呼吸灯，`is_incomplete_turn` / `render_incomplete_turn_notice` 对中止、`MaxIterations`、`TokenBudgetExceeded`、`Stopped` 在主视图与只读/子代理视图统一显示告警横幅并在末轮提供「继续执行」按钮） + `scroll_follow`（无死区上滑与滚动条上拖即时让位、内容增高保活、排除 `goal-cont-*`/`bg-wake-*` 等内部回合抢底，并在离开底部后于输入框上方提供「回到底部」`chat-scroll-to-bottom` 一键置底浮钮）
- `activity`・`activity_summary`・`activity_rows` 混合活动聚合（仅聚合主 Agent 相邻/交替命令与思考并跳过历史残留 `SubagentTool`/`SubagentMessage`，主 Agent 委派工具携带 `child_id` 时提供跳转子代理专属视图入口；运行态外层使用 `ui/motion` 8 射线旋转指示器、3×3 像素对角闪烁徽记与呼吸阶段标签、停歇时汇总命令/思考总数，展开后子命令与思考仍默认各自折叠） + 强调型 `TurnChangesCard` 本轮改动摘要卡（消费 `WorkspaceChangesEvent`，头部含红绿增删比例条并标注 `presented` 核心交付物徽章） + 就地 Diff（`new_expanded_inline` 单文件点击直展）
- `QuestionCard`（消息流只读持久化问答选项卡与历史回放）
- `QueueStrip`
- `TakeoverCard`（`approval_chrome.rs` 统一提供风险等级色标胶囊、30px 图标磁贴、快捷键提示徽章与 `respond_approval`；审批卡按需渲染子代理来源徽章并新增工具 JSON 参数内联编辑与 `ReviewDecision::ApproveEdited` 审批提交，`takeover_question` 单选选中自动跳下题、上下题按钮与未全选隐藏提交；密钥提问输入框带 `ask-user-masked` 选择器；`takeover_elicitation` 按 MCP 服务端 schema 逐字段渲染 Elicitation 面板并回 `{字段名: 值}` —— 文本 / 掩码 / 数值 / 布尔 / 单选与多选枚举，必填缺失与数值非法分型提示且不放行，URL 引导模式提供打开链接 / 完成 / 拒绝；输入框实体只在构造与状态库回调里按需创建）
- `ChatView` + `chat_header` + `chat_goal` + `chat_remote`（独立顶栏/子代理查看、`SSH · host · cwd` 远程状态徽章、断线保持与阻塞回落 `--resume` 一键重连横幅/模态确认、因报错或重启中断的未完成 Goal 输入框上方恢复引导横幅、底栏「子代理 (N)」按钮联动工作区胶囊「子代理」分节与分屏 Diff 子视图）在导航监听而非渲染期通过 `AgentStore` 切换/绑定会话并按需仅在轨迹或展开胶囊时克隆 `turns`・会话标题前运行态呼吸灯 + 右上角 Todo 与计划状态胶囊 + 分支・回退・重放・轨迹切换
- `chat_send_tests`・`chat_ux_tests`・`scroll_and_goal_tests`・`dock_ux_tests` 回归

## 本层契约

- 颜色 / 圆角 / 字号 / 间距一律消费 `theme::tokens::ZhuyeTheme` 与 `ui/primitives` 原语，禁止硬编码 `rgb(...)` / `rgba(...)`；全部 `.rs` 文件 ≤ 800 行、注释一律中文（根契约见 [../../../../../AGENTS.md](../../../../../AGENTS.md)）。

## 子目录路由

| 子目录 | 职责 | 读哪篇 |
|---|---|---|
| `activity/` | 混合活动聚合 | [activity/AGENTS.md](activity/AGENTS.md) |
| `takeover/` | 交互接管卡片 | [takeover/AGENTS.md](takeover/AGENTS.md) |
| `messages/` | 消息流与回合卡片 | [messages/AGENTS.md](messages/AGENTS.md) |
| `chat/` | 主聊容器与首页 | [chat/AGENTS.md](chat/AGENTS.md) |

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — `ui/` 路由篇与跨域契约
- [../../../AGENTS.md](../../../AGENTS.md) — `crates/gpui` 层定位、`stores` / `theme` / `i18n` 契约
