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
| `failover.rs` | 跨模型组 Failover 决策器（自 `policy.rs` 拆出）：按 `tried[].outcome` 把失败三分判决 —— 硬耗尽（`quota_exhausted` / `auth` / 复用 `zhuye_llm::classify_exhaustion` 的 4xx 与 `INVALID_REQUEST` 计费文案）立即切组并记忆 1 小时；上游不可用（`provider_5xx` / `network` / `MAX_ATTEMPTS` / `RETRY_BUDGET_EXHAUSTED` / `NETWORK_ERROR` / `provider error: 5xx`）切组并记忆 10 分钟；临时冷却（`rate_limited` / `overloaded`，记忆 3 分钟）与请求级 / `GOAL_*` 失败不切组；`(0 tried)` 只复用未过期旧判决且不刷新时间戳；`GroupDrained` 优先采信真实活跃冷却原因（`MinimalAgent::group_cooldown_reasons`），`SpecFallback` 尊重瞬态记忆，切组候选跳过记忆期内的失效组。 |
| `failover_tests.rs` | `PlanFailoverController` 单元测试（`#[path]` 挂载）：事故复现（429 冷却 → `(0 tried)` 不切组）、`(0 tried)` 不续期、Transient 不覆盖 Hard、`GroupDrained` 真实冷却原因与 `SpecFallback` 瞬态拦截、5xx 含计费词按 Outage、`INVALID_REQUEST` 负向词与 `GOAL_VERIFY_FAILED` 排除、未设 `[active].group` 不切回自身。 |
| `mod.rs` | 纯 Rust GPUI 前端核心状态机与偏好管理模块集合。 |
| `notify.rs` | Agent 通知门控、消息截断与 Dock 徽标联动。 |
| `pending_gates.rs` | 引擎挂起交互快照到合成协议事件的转换。 |
| `plugin_ui/` | 桌面端 WASM 插件前端状态单源（贡献索引、SDUI 视图缓存、上游 8 类 `PluginUiHints` 插槽聚合、状态栏芯片、角标、权限弹窗队列与 DevTools 日志）。 |
| `policy.rs` | 策略控制器合集：图片来源标注、逐会话权限/提示词偏好与自动压缩（跨模型组 Failover 决策器见 `failover.rs`）。 |
| `preferences.rs` | 桌面 GPUI 前端偏好与布局状态的原子 JSON 持久化（`~/.zhuye/gpui-prefs.json`）。 |
| `preferences_tests.rs` | `PreferencesStore` 单元测试：原子落盘、首页临时草稿隔离、旧版 Dock 迁移与下载加速偏好持久化。 |
| `queue.rs` | 会话隔离发送队列与派生态选择器。 |
| `reducer.rs` | 协议事件全覆盖状态归约器（穷举匹配 `zhuye_protocol::EventMsg` 全部 76 个变体）。 |
| `shell_ui.rs` | Harness 桌面壳层 UI 状态管理。 |
| `state_accessors.rs` | `AgentState` 只读访问器、轻量渲染投影与测试夹具注入接口。 |
| `types.rs` | 纯 Rust 前端状态机核心领域类型。 |


## 本层契约

- 全部 `.rs` 文件 ≤ 500 行、注释一律中文；生产主路径消费 `AgentStore::ingest_scoped_batch`（基于 `WindowSessionBinding` 严格按当前打开窗口绑定会话隔离前/后台事件），旧路径 `ingest_foreground_batch` 仅供直喂合成事件的单测复用；子目录内模块经父模块 `use <子目录>::…` 再导出垫片保持旧路径，调用方迁完后移除垫片。
- 自动 Failover（`failover.rs`，偏好 `auto_failover`）只凭模型组级证据持久化切换 `[active].group`：`ALL_CREDENTIALS_EXHAUSTED` 必须带 `details.tried[].outcome` 才构成判决，临时冷却（`rate_limited` / `overloaded`）一律不切组 —— 单凭据组一次 429 即触发上游 60s 冷却，切走会把用户从可用提供商挪到未经验证的组；切组目标按配置顺序取第一个带凭据且不在失效记忆期内的组。

## 深入阅读

- [../../AGENTS.md](../../AGENTS.md) — 上级篇（`crates/gpui` 层契约）
