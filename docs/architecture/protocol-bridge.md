# 协议桥（宿主机 ↔ ZhuYe 核心协议）

<p align="center">
  <b>中文</b> · <a href="protocol-bridge.en.md">English</a>
</p>

> **核心线格式 = `zhuye_protocol::Event` / `Submission`（与 CLI / 无头桥接器 `desktop_ipc_bridge` 共享）。**
> 纯 Rust GPUI 原生前端（`crates/gpui`）通过 `HostRuntime` 在进程内直接传递强类型 `Op` / `Event` 与调用 `zhuye_desktop_host::services::*`（零 JSON-IPC 编解码开销）；测试专用的无头桥接器 `crates/desktop-host/examples/desktop_ipc_bridge/` 则以 JSONL 信封暴露同一套服务面供 `tests/e2e_gateway/` 与 `tests/live/` 消费。
>
> 阅读顺序：§1 信封与传输通道 → §2 提交与 `Op`（46 变体） → §3 事件与 `EventMsg`（76 变体） → §4 ID 配对 → §5 兼容性 → §6 宿主调用面与 Reducer 模式 → §7 故障排查。

---

## 1. 信封与传输通道

```rust
// zhuye-agent/crates/protocol/protocol/src/event.rs
pub struct Event {
    pub id: String,     // 配对 Submission.id；生命周期事件为 EVENT_ID_NONE = ""
    pub msg: EventMsg,  // serde 内部标签枚举 (tag = "type", snake_case)
    pub seq: u64,       // 会话扇出单调序号（每会话从 1 起；0 = per-turn 专属流不参与缺口判定）
}
```

### 缺口检测与通道分发

- **序号缺口检测**：`crates/gpui/src/stores/event_gap.rs::SessionSeqTracker` 在 `seq > 0` 且检测到 `seq > last + 1` 时判定广播慢订阅发生丢包，触发当前会话的 `replay_session` 增量收敛（`#[serde(default)]` 下无 `seq` 字段解析为 `0`，不误判）。
- **双通道路径**：
  - **生产路径（GPUI 进程内直连）**：
    - **UI → 宿主机**：`crates/gpui` 经 `HostRuntime` 在独立多线程 Tokio 运行时中直接调用 `zhuye_desktop_host::services::*` 或经 `services::agent` 提交 `Submission { id, op }`。
    - **宿主机 → UI（前台）**：`MinimalAgent` 向 `HostPlatformSink`（`GpuiPlatformSink`）广播 `Event`；`HostRuntime` 对流式文本/思考增量采用 8ms（120Hz）窗口合批交付 `AgentStore::ingest_foreground_batch`，对控制流与交互门（审批 / 提问 / 计划）0ms 直通。
    - **宿主机 → UI（后台会话）**：非前台绑定线程的事件附带 `session_id` 推入 `BackgroundSignal::Event` → `AgentStore::ingest_background_event` 写入 `BackgroundSessions`（更新侧栏呼吸灯与待确认投影，主 reducer 不处理）；切换回该会话（`bind` → `promote`）后回到前台流。
    - **宿主机 → UI（广播缺口通知）**：`RecvError::Lagged(n)` 时向前端发送 `ForegroundSignal::LagGap(n)` / `BackgroundSignal::LagGap(n)`（应用级信号，非 `EventMsg` 变体），触发重放收敛。
    - **宿主机 → UI（零 Base64 受控浏览器帧）**：`GpuiPlatformSink::prefers_binary_browser_frames() == true`，通过 `BrowserSignal::{Frame, State}` 直接传递 `BrowserFramePayload`（macOS `IOSurface` / 共享内存 `RawBgra` / 二进制 JPEG）与 `BrowserWorkbenchSnapshot` 至 `BrowserStoreHandle`。
  - **测试路径（无头桥接器 `examples/desktop_ipc_bridge/`）**：
    - **stdin 请求**：`{"id": "...", "cmd": "zhuye_*", "args": {...}}`。
    - **stdout 消息**：`BridgeMessage::Ready` / `Response` / `Event { channel, payload }`，事件通道包含 `zhuye_event`（前台 `Event`）、`zhuye_session_event`（`{ session_id, event }`）、`zhuye_event_gap`（`{ dropped, scope }`）与 `zhuye_browser_frame`（`{ data }`）。该桥接器仅作测试用 example，不编入生产二进制 `zhuye-desktop`。

---

## 2. 提交与 `Op`（UI → 宿主机）

`Op` 全集（共 **46** 个变体）定义于 `zhuye-agent/crates/protocol/protocol/src/op.rs` 并由 `tests/contracts/ops.json` 锁定（`op-parity.mjs` 校验一致）。除 `UserInput` 由 `services::agent::submit` / `submit_json`（无头桥接名 `zhuye_submit`）接收完整 `Submission` 外，其余 `Op` 在各自宿主机服务内部构造并经 `MinimalAgent::submit_op` 投递，返回 `submission.id`。

### 2.1 协议 `Op` 对照表（46 变体）

| `Op` 变体（snake_case） | 宿主机服务接口 | 无头桥接命令（仅测试） | 说明 |
|---|---|---|---|
| `user_input` | `services::agent::{submit, submit_json, prepare_and_submit_turn}` | `zhuye_submit` | 提交用户图文/文件/技能/问答输入与每回合覆写 |
| `interrupt` | `services::agent::interrupt` | `zhuye_interrupt` | 取消当前回合或指定子代理（可选 `child_id`） |
| `compact` | `services::agent::compact` | `zhuye_compact` | 手动触发上下文压缩（可选 `instructions`） |
| `rewind` | `services::agent::rewind` | `zhuye_rewind` | 会话与快照回退至指定回合（`to_turn_id`） |
| `shutdown` | `services::agent::shutdown` | `zhuye_shutdown` | 关闭当前 `AgentThread` |
| `tool_approval` | `services::agent::tool_approval` | `zhuye_tool_approval` | 工具审批回执（含 `ApproveEdited` 参数修订） |
| `hook_approval` | `services::agent::hook_approval` | `zhuye_hook_approval` | Hook 审批回执 |
| `enter_plan_mode` | `services::agent::enter_plan_mode` | `zhuye_enter_plan_mode` | 进入 Plan 只读规划模式 |
| `exit_plan_mode` | `services::agent::exit_plan_mode` | `zhuye_exit_plan_mode` | 请求退出 Plan 模式并进入计划审阅 |
| `plan_approval` | `services::agent::plan_approval` | `zhuye_plan_approval` | 计划进入/执行选择（`PlanApprovalChoice`） |
| `set_effort` | `services::effort::set_effort` | `zhuye_set_effort` | 切换会话级推理强度（`low`/`medium`/`high`/`xhigh`/`max`/`ultra`） |
| `ask_user_question_response` | `services::agent::ask_user_question_response` | `zhuye_ask_user_question_response` | 结构化多题问答回执 |
| `ask_user_input_response` | `services::agent::ask_user_input_response` | `zhuye_ask_user_input_response` | 自由文本 / 密钥掩码追问回执 |
| `mcp_elicitation_response` | `services::agent::mcp_elicitation_response` | `zhuye_mcp_elicitation_response` | MCP server 人机交互回执（`accept`/`decline`/`cancel`） |
| `set_permission_mode` | `services::agent::set_permission_mode` | `zhuye_set_permission_mode` | 切换会话权限模式 |
| `cycle_permission_mode` | `services::agent::cycle_permission_mode` | `zhuye_cycle_permission_mode` | 循环切换权限模式 |
| `enter_goal_mode` | `services::agent::enter_goal_mode` | `zhuye_enter_goal_mode` | 进入目标自驱模式（`goal` / `verify_command` / `token_budget`） |
| `exit_goal_mode` | `services::agent::exit_goal_mode` | `zhuye_exit_goal_mode` | 退出目标模式 |
| `prompt_command` | `services::prompts::prompt_command` | `zhuye_prompt_command` | 查询、重扫、切换提示词方案或保存共享默认 |
| `rescan_extensions` | `services::skills::rescan_extensions` | `zhuye_rescan_extensions` | 运行时重扫 skills/commands 目录 |
| `query_guard_stats` | `services::skills::query_guard_stats` | `zhuye_query_guard_stats` | 查询提示注入守卫拦截统计快照 |
| `steer` | `services::agent::steer` | `zhuye_steer` | 回合中途转向插话（引擎于 `pre_loop` 收割，不单独发事件） |
| `query_subagents` | `services::agent::query_subagents` | `zhuye_query_subagents` | 查询当前子代理状态快照 |
| `start_side_channel` | `services::connect::misc::start_side_channel` | `zhuye_start_side_channel` | 启动独立并发侧通道（不写主历史） |
| `cancel_side_channel` | `services::connect::misc::cancel_side_channel` | `zhuye_cancel_side_channel` | 取消指定侧通道 |
| `query_side_channels` | `services::connect::misc::list_side_channels` | `zhuye_list_side_channels` | 查询进程级侧通道快照 |
| `kill_background_task` | `services::agent::kill_background_task` | `zhuye_kill_background_task` | 终止运行中的后台命令任务 |
| `query_plugins` | `services::plugins::query_plugins` | —（经 `plugin_capabilities_snapshot`） | 查询当前生效插件与 `PluginProfile` 快照 |
| `register_tools` | ⛔ **有意不接** | — | SDK / `zhuye serve` 远程工具注册协议专用 |
| `tool_execution_response` | ⛔ **有意不接** | — | SDK / `zhuye serve` 远程工具回执专用 |
| `rename_session` / `query_pending_interactions` / `fork_at_turn` / `unregister_tools` / `tool_execution_output_delta` / `register_hooks` / `unregister_hooks` / `hook_invocation_response` / `custom` | 🟡 上游扩展控制面（含 `Op::RenameSession` / `ForkAtTurn` / 远程 Hook & 定制面） | — | `tests/contracts/ops.json` 全量契约覆盖 |

| `set_plugin_enabled` / `update_plugin_config` / `reload_plugins` / `register_prompt_section` / `unregister_prompt_section` / `register_commands` / `unregister_commands` | `services::plugins::control_plane::*` | —（直连 `PluginRuntime` 与实例级 `inline_commands`） | `v0.1.29` serve-local 控制面：核心 `submission_loop` 忽略此 7 项 Op，桌面端直接作用于 `PluginRuntime` 并推送 `EventMsg::PluginState`；`tests/contracts/ops.json` 全量覆盖 |

> 注：以上 28 项桌面直连 + 2 项远程工具专用 + 9 项扩展控制面 + 7 项插件控制面直连 = `Op` 全部 46 变体。

### 2.2 `Submission` 与 `UserInputItem`

```rust
// zhuye-agent/crates/protocol/protocol/src/submission.rs
pub struct Submission {
    pub id: String,
    pub op: Op,
    pub client_user_message_id: Option<String>,
    pub trace: Option<TraceContext>,
    pub workspace: Option<String>,      // 会话归属；首条 UserInput 写入 SessionMeta.workspace（无工作区时传 Some("")）
    pub source_command: Option<String>, // 插件 slash 命令展开来源，由宿主机 submit 边界写入
}
```

`UserInputItem`（`zhuye-agent/crates/protocol/protocol/src/item.rs`）支持 6 种载荷：`Text`、`Image { data: Vec<u8>, mime_type }`、`LocalImage { path }`、`Skill { name, args }`、`QuestionAnswer { request_id, answers }`、`File { path, range }`（`@` 文件引用）。GPUI 输入框粘贴/拖拽图片（含 TIFF/BMP/ICO/PNM/SVG 自动转码 PNG）或通过 `zhuye_ingest_upload` / `os::dialogs` 选取文件后直接组装强类型 `UserInputItem`；无头桥接器 `zhuye_submit` 边界兼容将 `type: "image"` 的 data-URL / base64 字符串解码为字节数组再交由 serde 反序列化。

### 2.3 `ThreadSettingsOverrides` 宿主机覆盖策略

`Op::UserInput.thread_settings` 中的关键安全与会话策略由宿主机 `crates/desktop-host/src/state/submit.rs` 与引擎 `turn_runner.rs` 协同把关：

- `sandbox_policy`：由宿主机按当前配置（`[sandbox].os_level` + 环境变量）统一盖章，防止客户端绕过沙箱基线。
- `approval_policy` 与 `[sandbox].protect_git`：宿主机固定每会话 `ApprovalPolicy`（`Prompt` / `AutoApprove` / `FullAccess`），仅当 `protect_git = false` 或「`protect_git = None` 且 `FullAccess`」时放开工作区 `.git` 写入，其余系统保护目录、`UntrustedGate` 与 `PlanModePlugin` 白名单限制依然生效。

---

## 3. 事件与 `EventMsg`（宿主机 → UI）

`EventMsg` 全部 **76** 个变体定义于 `zhuye-agent/crates/protocol/protocol/src/event_msg/mod.rs`，并与 `tests/contracts/events.json` 及 `crates/gpui/src/stores/reducer.rs` 保持三方穷尽奇偶。

### 3.1 Lifecycle（7）

| 变体 | 触发方 | GPUI 归约行为 |
|---|---|---|
| `session_configured` | 线程首轮激活 | 初始化会话 ID 与模型配置镜像 |
| `turn_started` | `Op::UserInput` 受理 | 标记运行态、创建回合项 |
| `turn_complete` | 回合自然结束 | 结算运行态、驱动队列排空、校验 `goal_snapshot` |
| `turn_aborted` | `Op::Interrupt` / 错误终止 | 标记 `TurnRunStatus::Aborted` 并清理未决交互 |
| `turn_rewound` | `Op::Rewind` 成功 | 按目标回合截断本地消息列表并重绘 |
| `submission_closed` | SDK / serve 提交通道排空 | 记录 `submission_closed` 信号（桌面内嵌线程一般不发，保穷尽） |
| `shutdown_complete` | `Op::Shutdown` 或后台驱逐 | 收起呼吸灯并标记线程关闭完成 |

### 3.2 LLM output（6）

| 变体 | 主要字段 | GPUI 消费与渲染 |
|---|---|---|
| `agent_message` | `text` | 完整助手正文消息气泡 |
| `agent_message_delta` | `delta` | 120Hz 合批追加流式 Markdown 增量 |
| `agent_message_reset` | `reason?` | 流恢复或重写时清空当前半成品助手流式块 |
| `thinking_delta` | `delta`, `kind?: "raw" \| "summary"` | 可折叠推理块，徽章区分原始思维链与推理摘要 |
| `token_count` | `input_tokens`, `output_tokens`, `cached_tokens`, `cache_write_tokens`, `total_tokens`, `cost_usd?`, `provider?`, `credential_label?`, `model?`, `turn_total?` | 仅累加 `turn_total == false` 的逐次请求快照更新模型级统计与用量仪表，避免与回合汇总重复计算 |
| `context_composition` | `categories: [{ id, tokens }]` | 六类上下文构成（`system_prompt` / `memory` / `skills` / `tool_schemas` / `mcp_tools` / `messages`），驱动检查器 3D 硅晶沙盘与 400 格华夫矩阵 |

### 3.3 Tools（5）

| 变体 | 字段 | GPUI 消费与渲染 |
|---|---|---|
| `tool_call_begin` | `ToolCallBeginEvent` | 在活动步骤分组中插入运行态工具行 |
| `tool_call_args_delta` | `ToolCallArgsDeltaEvent` | 按 `call_id` 累积参数片段，生成期展示预览 |
| `tool_call_end` | `ToolCallEndEvent` | 更新工具终态、可选 `tool_name`、结构化 `error.type` 分类与 diff 记录；`TodoWrite` 同步更新 `metadata.todos` |
| `tool_call_output_delta` | `ToolCallOutputDeltaEvent` | 增量输出累积（完整结果以 `tool_call_end` 为准） |
| `tool_execution_request` | `ToolExecutionRequestEvent` | serve 远程工具执行请求；桌面本地线程不注册远程工具，reducer 显式 no-op |

### 3.4 Approvals / AskUser（5）

| 变体 | GPUI 交互界面 | 配对 `Op` |
|---|---|---|
| `approval_request` | `TakeoversView` 审批卡（支持子代理来源徽章与工具 JSON 参数内联编辑 `ApproveEdited`） | `tool_approval` / `hook_approval` / `plan_approval` |
| `ask_user_question` | `takeover/takeover_question.rs` 多题问答选项卡，并将历史问答作为 `QuestionCard` 持久化回放 | `ask_user_question_response` |
| `ask_user_input` | 自由文本追问卡（`secret` 模式掩码输入） | `ask_user_input_response` |
| `permission_bubble` | 非阻塞轻提示 | — |
| `interaction_resolved` | 按 `request_id` 无条件清理本地四类挂起审批/提问状态，防止超时或取消后残留幽灵弹窗 | — |

### 3.5 Compaction / Errors（3）

| 变体 | GPUI 消费与渲染 |
|---|---|
| `context_compacted` | 记录压缩次数、前后 token 与节省明细，触发检查器压缩统计刷新 |
| `error` | 渲染错误消息项（若为额度耗尽错误码/特征，联动自动切组兜底检查） |
| `stream_error` | 渲染瞬时重试提示 |

### 3.6 Config / Routing / Collab（5）

| 变体 | GPUI 消费与渲染 |
|---|---|
| `config_reloaded` | 弹出「配置已重载」提示并触发设置/模型状态重刷 |
| `routing` | 消费 `switched` / `failed_over` / `cooldown_started` / `cooldown_cleared` / `spec_fallback` / `group_drained`，更新状态栏指示并在需要时持久化迁移 `[active].group` |
| `collab_started` | 写入协作讨论启动态（Automation / 讨论视图消费） |
| `collab_message` | 追加协作讨论实时轮次消息 |
| `collab_finished` | 记录讨论终态（含 `failed` / `cancelled`） |

### 3.7 MCP（4）

| 变体 | GPUI 消费与渲染 |
|---|---|
| `mcp_server_started` | 更新运行时 MCP server 状态列表 |
| `mcp_server_failed` | 弹出错误提示并记录失败原因 |
| `mcp_tool_invoked` | 记录 MCP 工具调用来源（`mcp:<server>`） |
| `mcp_elicitation` | 由 `ui/conversation/takeover/takeover_elicitation.rs` 按服务端 schema 逐字段渲染表单（文本/掩码/数值/布尔/单多选枚举）或 URL 引导链接，提交 `{字段名: 值}`；未应答由宿主机 300s TTL 自动按 `cancel` 兜底 |

### 3.8 LSP（2）

| 变体 | GPUI 消费与渲染 |
|---|---|
| `lsp_server_started` | 更新运行时 LSP server 状态 |
| `lsp_server_failed` | 记录失败状态并提示 |

### 3.9 Plan / Permissions（7）

| 变体 | GPUI 消费与渲染 |
|---|---|
| `plan_request` | `ComposerView` 计划审批横条（进入 / 暂不进入），已处于 Plan 模式时忽略重复弹窗 |
| `plan_ready` | 审批横条（同意执行 / 逐项确认 / 查看计划）+ 自动浮出右侧 `PlanDockView` 渲染完整 Markdown 方案 |
| `plan_approved` | 更新 Plan 状态徽章与清理挂起计划 |
| `plan_rejected` | 退出或保留修改提示 |
| `plan_draft_updated` | 更新草稿正文快照 |
| `plan_step` | 按 `index` 就地更新或追加计划执行步骤清单（`plan_ready` 时重置） |
| `permission_mode_changed` | 同步前台会话权限模式徽章 |

### 3.10 Subagents / Execution / Budget（4）

| 变体 | GPUI 消费与渲染 |
|---|---|
| `subagent_progress` | 归入父活动步骤并更新工作区胶囊子代理滚动动态 |
| `subagent_status` | 更新胶囊与底栏「子代理」运行计数与状态快照 |
| `tool_execution_uncertain` | 恢复会话后提示未结清工具执行结果待核实 |
| `task_budget_snapshot` | 记录任务树预算快照（不计入普通对话 token 累计） |

### 3.11 Prompts / Extensions / Guard（4）

| 变体 | GPUI 消费与渲染 |
|---|---|
| `prompt_list` | 写入 `AgentState` 供 `PromptPicker` 两级菜单（工具 → 模型变体）与设置页提示词预览消费 |
| `prompt_switched` | 更新激活层并弹出唯一事实源提示 |
| `extensions_rescanned` | 更新技能重扫通知 |
| `guard_stats` | 写入进程级提示注入守卫统计（Permissions / 安全审计卡片展示） |

### 3.12 Plugins / Quota / Deliverables（5）

| 变体 | GPUI 消费与渲染 |
|---|---|
| `plugin_loaded` | 记录已挂载插件快照，并在 Marketplace 页展示 |
| `plugins_configured` | 会话握手期广播 `PluginProfile`（`standard`/`pure`）与启用/禁用能力，写入 `AgentState::plugin_capabilities` |
| `plugin_state` | 响应 `Op::QueryPlugins`，同构刷新 `AgentState::plugin_capabilities` |
| `quota_exhausted` | 记录配额耗尽提示并触发跨模型组自动切换策略检查 |
| `workspace_changes` | 由 `TurnChangesCard` 展示回合工作区变更汇总与 `presented` 核心交付物徽章 |

### 3.13 Side-channel（3）

| 变体 | GPUI 消费与渲染 |
|---|---|
| `side_channel_started` | 标记 `side_channel_changed` 信号刷新 `SideChannelPanelView` |
| `side_channel_finished` | 由 `state/orchestration/side_channel_forwarder.rs` 补发终态并驱动面板刷新 |
| `side_channel_status` | 写入最近一次侧通道快照 |

### 3.14 Cache warming / Stream recovery（5）

| 变体 | GPUI 消费与渲染 |
|---|---|
| `cache_warming` | 记录提示词缓存保温状态（`scheduled` / `executed` / `skipped` / `cancelled`） |
| `stream_recovery_started` | 弹出「流式输出中断，正在自动恢复」提示 |
| `stream_recovery_anchor_selected` | 诊断事件（保穷尽，显式记录状态） |
| `stream_recovery_tail_discarded` | 诊断事件（保穷尽，对应丢弃尾部已写入 rollout `StreamRecoveryDiscarded`） |
| `stream_recovery_retry_started` | 诊断事件（保穷尽，后续增量属于安全锚点重试轮） |

### 3.15 Background task watch（1）

| 变体 | GPUI 消费与渲染 |
|---|---|
| `background_task_updated` | `reducer/background.rs` 更新 `AgentState::background_tasks`；底栏 `BackgroundStrip` 与侧栏呼吸灯实时反映运行/终止状态，空闲自动唤醒创建 `bg-wake-*` 回合 |

### 3.16 Hooks / Steer / Fork & Custom extensions（10）

| 变体 | GPUI 消费与渲染 |
|---|---|
| `hook_started` / `hook_finished` / `hook_invocation_request` | Hook 生命周期通知与远程钩子请求（显式匹配保穷尽） |
| `steer_queued` / `steer_drained` | 转向队列入队/边界排空通知（显式匹配保穷尽） |
| `session_title_updated` / `pending_interactions` / `session_forked` | 会话标题更新、挂起交互快照与分叉回执（显式匹配保穷尽） |
| `tool_execution_cancel` | 按 `call_id` 收敛运行中远端/挂起工具状态为 `Error` |
| `custom` | 开放定制扩展事件（显式匹配保穷尽） |

> 变体总计：`7 + 6 + 5 + 5 + 3 + 5 + 4 + 2 + 7 + 4 + 4 + 5 + 3 + 5 + 1 + 10 = 76`。

---

## 4. ID 配对规则

| 事件 | 触发 `Op` | ID 配对方式 | 说明 |
|---|---|---|---|
| `approval_request`（工具/钩子/计划） | `tool_approval` / `hook_approval` / `plan_approval` | `id = request_id` | 提交时按原始 `request_id` 路由到父子共享的 `ApprovalContext` |
| `ask_user_question` | `ask_user_question_response` | `id = request_id` | 多题答案按 `{ selected, custom? }` 组装 |
| `ask_user_input` | `ask_user_input_response` | `id = request_id` | 自由文本 / 密钥输入 |
| `mcp_elicitation` | `mcp_elicitation_response` | `id = request_id` | `action` 为 `accept` / `decline` / `cancel`，form 载荷为 `{字段名: 值}`；超时 300s 兜底 |
| `plan_request` / `plan_ready` | `plan_approval` | `id = plan_id` | 受理即写入 `resolved_plan_gates` 防止 `bind` 快照复活已答弹窗 |
| `plugin_state` | `query_plugins` | `id = submission.id` | 同步刷新插件能力预设摘要 |
| `*_delta` / `turn_complete` | `user_input` 等 | `id = submission.id` | 将流式输出关联到对应提交回合；`EVENT_ID_NONE` 为生命周期事件 |

---

## 5. 版本兼容性

- **只增不改（Protocol v0）**：新增 `Op` / `EventMsg` 变体为非破坏性演进，既有变体不改名、不删字段。
- **序列化规范**：`snake_case` 标签 + 可选字段 `#[serde(default)]` 确保与历史 rollout JSONL 及远端 `zhuye serve` 兼容。
- **编译器强制奇偶**：`crates/gpui/src/stores/reducer.rs` 直接依赖 `zhuye_protocol::EventMsg` 并禁用 `_ =>` 通配，上游增删变体时编译阶段与 `tests/static/{event,op}-parity.mjs` 即时报错拦截。

---

## 6. 宿主机调用面与 Reducer 模式

### 6.1 宿主机服务（36 域，GPUI 生产调用面）

所有 UI 无关桌面逻辑封装在 `crates/desktop-host/src/services/`（共 36 个公开模块），GPUI 视图与控制器通过 `HostRuntime` 在异步上下文直接调用强类型 Rust 函数，不经任何命令名字符串或 JSON 序列化桥：

- **Agent 与会话**：`agent`（含 `turn_prep`、`kill_background_task`、`set_approval_policy`）、`sessions`（索引、O(1) 标题扫描、fork、归档、导出、外部会话导入、`bind_session_with_records`）、`workspaces`、`export`、`preference`、`memory`、`notes`；
- **模型、配置与授权**：`config`、`models`（18 组品牌家族、OAuth/特殊端点探测、路由/熔断管理、models.dev 能力表）、`auth`（浏览器 PKCE / Device Flow）、`effort`、`prompts`、`permissions`、`runtime_status`；
- **插件与扩展生态**：`plugins`（24 项内置目录、SSOT Release 下载、`LFM2.5-350M-GGUF` 端侧模型、插件安装启用状态探测、`/btw` & `Arena`、`spill-locator`）、`desktop_plugins`、`skills`、`skills_accel`、`mcp`、`mcp_oauth`、`lsp`、`download`；
- **工作区、连接与观测**：`files`、`search`（BM25）、`git`、`shell`、`pty`、`browser`、`preview`、`orchestration`、`connect`（`remote` / `sandbox` / `misc`）、`telemetry`、`leaderboards`、`maintenance`、`health`。

### 6.2 无头桥接器（`crates/desktop-host/examples/desktop_ipc_bridge/`，仅测试）

为在不拉起桌面窗口的环境下验证完整 `services` + `AgentThread` + HTTP/SSE 链路，`desktop_ipc_bridge` 将宿主机核心与业务服务封装为 stdio JSONL 命令（`core.rs` / `work.rs` / `ops.rs` / `ops_remote.rs` / `ops_workflows.rs` / `ext.rs`），供 `tests/e2e_gateway/` 与 `tests/live/` 驱动。

### 6.3 GPUI Reducer 模式

1. `crates/gpui/src/stores/reducer.rs::reduce_event` 穷举匹配全部 76 个 `EventMsg` 变体，只产出纯状态更新与 `ReduceEffects` 副作用描述。
2. `AgentStore::ingest_foreground_batch` 消化批交付事件并按 `ReduceEffects` 触发队列排空、自动压缩检查、跨组故障转移或重放收敛；`AgentStore::ingest_background_event` 更新非前台运行态投影。
3. 新增事件变体需三方同步：`crates/gpui/src/stores/reducer.rs` + `crates/gpui/src/stores/contract_tests.rs` + `tests/contracts/events.json`。

---

## 7. 故障排查

| 症状 | 原因 | 排查与处理 |
|---|---|---|
| 升级 submodule 后编译报错 | `EventMsg` 新增变体缺处理分支 | 在 `crates/gpui/src/stores/reducer.rs` 补全分支，并同步 `tests/contracts/events.json` |
| `tests/static/run.sh` 奇偶失败 | `ops.json` / `events.json` 与 `zhuye-protocol` 不同步 | 对比 `zhuye-agent/crates/protocol/protocol/src/{op.rs,event_msg/mod.rs}` 更新契约样本 |
| 切回会话后半截流或弹窗丢失 | 后台通道未投影或 `bind_session` 未水合 `pending_gates` | 检查 `stores/session/background_sessions.rs` 与 `services/sessions/bind.rs` |
| 慢订阅后事件缺行 | broadcast `RecvError::Lagged(n)` 发生丢包 | 检查 `HostRuntime` `LagGap` 信号与 `SessionSeqTracker::observe` 重放收敛链路 |
| 模型/工具提交后静默失败 | 配置解析失败或降级原因未清除 | 读取 `MinimalAgent::degraded_reason()` 与 `crates/desktop-host/src/state/` 的 `tracing` 日志 |

---

## 8. 参考

- 上游协议真相源：`zhuye-agent/crates/protocol/protocol/src/{event.rs,event_msg/mod.rs,op.rs,item.rs,submission.rs}`
- 宿主机服务层：`crates/desktop-host/src/services/`（36 域模块）与 `crates/desktop-host/src/domain/`
- 嵌入式浏览器与远程扩展协议与 Sidecar：`crates/browser-ipc/`、`crates/browser-host/`、`crates/remote-ipc/`、`crates/remote-host/`、`crates/desktop-host/src/remote_ext/`
- 无头桥接器（仅测试）：`crates/desktop-host/examples/desktop_ipc_bridge/`
- GPUI 事件归约与运行时：`crates/gpui/src/stores/reducer.rs`、`crates/gpui/src/app/runtime.rs`
- 契约样本与奇偶脚本：`tests/contracts/{events,ops,payloads,roundtrips}.json`、`tests/static/{event,op}-parity.mjs`
