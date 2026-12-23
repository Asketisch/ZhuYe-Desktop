# crates/gpui/src/stores/ —— GPUI 状态层

> **何时读我**：修改 `AgentStore` / 会话状态 / Turn / 回放 / 偏好 / 外壳 UI 状态前读我；细则按子目录下钻。

## 子目录路由

| 子目录 | 职责 | 读哪篇 |
|---|---|---|
| `agent/` | AgentStore 与会话副作用 | [agent/AGENTS.md](agent/AGENTS.md) |
| `replay/` | 会话回放与对账 | [replay/AGENTS.md](replay/AGENTS.md) |
| `turns/` | Turn 聚合与问答摘要 | [turns/AGENTS.md](turns/AGENTS.md) |
| `session/` | 会话状态与后台会话 | [session/AGENTS.md](session/AGENTS.md) |

## 根层文件

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `aux_types.rs` | 会话附属镜像结构体与消息队列/Toast 类型（自 `types.rs` 拆出守 ≤500 行预算）。 |
| `browser_store.rs` | 受控浏览器前端状态 Store：零轮询事件推送帧缓冲、多标签页状态与 CEF 安装状态。 |
| `contract_tests.rs` | 协议契约全覆盖回放测试与状态机关键不变量验证。 |
| `diff_hunks.rs` | Unified diff hunk 解析与基于内容唯一锚定的逆向还原。 |
| `dock_types.rs` | 右侧 Dock 页签与检查器子标签描述符定义。 |
| `editor_store.rs` | 编辑器草稿与 Agent 代码修改逐块 Review 存储。 |
| `event_gap.rs` | 会话扇出序号跟踪与缺口重放防抖。 |
| `mod.rs` | 纯 Rust GPUI 前端核心状态机与偏好管理模块集合。 |
| `notify.rs` | Agent 通知门控、消息截断与 Dock 徽标联动。 |
| `pending_gates.rs` | 引擎挂起交互快照到合成协议事件的转换。 |
| `plugin_ui/` | 桌面端 WASM 插件前端状态单源（贡献索引、SDUI 视图缓存、上游 8 类 `PluginUiHints` 插槽聚合、状态栏芯片、角标、权限弹窗队列与 DevTools 日志）。 |
| `policy.rs` | 策略控制器合集：图片来源标注、逐会话权限/提示词/思考强度偏好与 `last_*` 继承、自动压缩。 |
| `policy_failover.rs` | 严格版跨模型组 Failover 决策器（仅遵循 `routing.main.fallbacks` 顺序，禁止盲选与 `SpecFallback` 持久化）。 |
| `preferences.rs` | 桌面 GPUI 前端偏好与布局状态的原子 JSON 持久化（`~/.zhuye/gpui-prefs.json`，含 `efforts` 与 `last_*` 继承槽）。 |
| `preferences_tests.rs` | `PreferencesStore` 单元测试：原子落盘、首页临时草稿隔离、旧版 Dock 迁移与下载加速偏好持久化。 |
| `queue.rs` | 会话隔离发送队列与派生态选择器。 |
| `reducer.rs` | 协议事件全覆盖状态归约器（穷举匹配 `zhuye_protocol::EventMsg` 全部 76 个变体）。 |
| `shell_ui.rs` | Harness 桌面壳层 UI 状态管理。 |
| `state_accessors.rs` | `AgentState` 只读访问器、轻量渲染投影与测试夹具注入接口。 |
| `types.rs` | 纯 Rust 前端状态机核心领域类型。 |


## 本层契约

- 全部 `.rs` 文件 ≤ 500 行、注释一律中文；生产主路径消费 `AgentStore::ingest_scoped_batch`（基于 `WindowSessionBinding` 严格按当前打开窗口绑定会话隔离前/后台事件），旧路径 `ingest_foreground_batch` 仅供直喂合成事件的单测复用；子目录内模块经父模块 `use <子目录>::…` 再导出垫片保持旧路径，调用方迁完后移除垫片。

## 深入阅读

- [../../AGENTS.md](../../AGENTS.md) — 上级篇（`crates/gpui` 层契约）
