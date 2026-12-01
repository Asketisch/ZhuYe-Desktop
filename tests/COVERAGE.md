# 能力 → 套件映射（发布审查口径）

> 本文档是烛夜（ZhuYe）**发布阶段**的功能审查口径：每个能力域由哪一层
> 验、验的是**真后端**还是**模拟后端**、哪些能力**显式排除**以及为什么。
>
> 与 submodule 的 `zhuye-agent/tests/COVERAGE.md` 同构 —— 覆盖不是
> 「跑过多少测试」，而是「**哪些能力没被验到，���什么**」。

---

## 1. 分层模型

| 层 | 套件 | 测什么 | 后端真伪 | 退出码 |
|---|---|---|---|---|
| L1 | `tests/static/` | 源码与仓库状态：命令面**四方**一致（后端实现 ↔ `lib.rs` 注册表 ↔ 前端包装 ↔ 测试替身 `fakeBackend`）、路由↔视图、版本四处一致、CHANGELOG / 能力矩阵新鲜度、仓库卫生、调试残留、生产文件大小预算棘轮、真后端命令覆盖棘轮 | 静态分析 | 0 = 通过 |
| L2 | `tests/frontend/` | 真实前端的行为：`tsc --noEmit` + vitest 全量；具体规模以运行报告为准 | **模拟**（`fakeBackend`） | 0 = 通过 |
| L3 | `tests/backend/` | **真后端**：`cargo fmt` / `clippy` / doc-test（`///` 示例绊网，`--all-targets` 不含 doctest）/ `cargo test --workspace --all-targets`（含能力覆盖层 `src-tauri/tests/ipc_*.rs`）/ llvm-cov 行覆盖报告（装了才跑，可通过 `BACKEND_COVERAGE=0` 关闭；报告型无门槛） | **真** | 0 = 通过 |
| L4 | `tests/artifact/` | 发布产物：`.app` 结构 / Info.plist 键与版本 / 前端资源已嵌入 / 无开发残留 / **签名封印 + 授权已嵌入**（`codesign_entitlements_ok`，自测 `codesign-entitlements.test.sh` 同步编排）/ DMG 内封印 | 真产物 | 0 = 通过 |
| L5 | `tests/e2e/` | 视觉回归（全路由 + 交互面(弹窗)× dark/light 截图产出，**像素判定当前关闭**，真实前端 + fakeBackend 浏览器态构建）+ 真窗口冒烟（Linux/Windows WebDriver；macOS 系统窗口与辅助功能）；`E2E_REQUIRED=1` 强制 | 模拟（视觉）/ 真（窗口） | 0 = 通过（skip 不算失败） |
| `e2e-gateway` | `tests/e2e_gateway/` | **无头全链路离线门禁**（显式子命令，不进默认 6 层）：`desktop_ipc_bridge`（生产唯一 `configure()`）+ 上游 `ScriptedGateway`（OpenAI / Anthropic / Google / Responses SSE），逐场景独立子进程跑完 12 组 36 场景（含桌面独有调度 / Autopilot / 后台并发会话 / Task·Team·Squad / MCP·LSP·WASM / SSH 远端 / 状态服务器），零 token、零 GUI 依赖 | **真**（网关假，HTTP/SSE 真） | 0 = 通过 |
| L6 | `tests/live/` | **实模型演练**：`run.sh` 走免费模型池（`ipc_live_free_model.rs` / `ipc_live_capabilities.rs`）；`desktop_e2e.sh` 在 `ZHUYE_LIVE=1` 下复用同一批 36 场景驱动真模型（`desktop_e2e.toml` / `cli_e2e.toml`；真机窗口测试仍在 `tests/e2e/` 与 `window_e2e.sh`，不纳入本套件） | **真**（模型也是真的） | 0 = 通过（skip 不算失败） |

**为什么 L2、L3 与 L6 都要有**：L2 验前端行为与线格式（后端是模拟的），
L3 验真后端命令体的行为（但模型是假的）。模拟后端的 bug 会把真后端的 bug
遮住 —— 与 submodule「能力覆盖层不经过任何 SDK」的道理同源。L6 再补一格：
真命令体 + **真模型** + 真网络（真实 SSE 帧、真实思考过程、真实 429、真实
截断续作）。L5 再验证真窗口中的输入和事件回显；各层仍有本节所列的排除项。

L6 与 submodule 的 `zhuye-agent/tests/live/` 同口径：默认 SKIP（不进 CI
门禁）、断言只到**协议形状**（不断言回答文本）、上游限流/地区门判为**跳过**
而不是失败。

**L3 能力覆盖层怎么做到「真」**：`src-tauri/tests/common/mod.rs` 用
`tauri::test::mock_builder()` 建 app，再挂上**生产同一份**命令注册表
（`zhuye_desktop_lib::configure` —— 与 `run()` 共用同一个
`generate_handler!`），然后以 `InvokeRequest` 注入 JSON 负载驱动**真实
命令体**。没有前端 `invoke` 包装，没有 `fakeBackend`，没有 SDK 中间层。

---

## 2. 能力域 → 覆盖层

| 能力域 | 命令 | 真后端覆盖（层 / 文件） | 前端覆盖 |
|---|---|---|---|
| Agent 生命周期 | `submit` `interrupt` `compact` `rewind` `shutdown` | L3 `ipc_agent_ops.rs` + `ipc_shutdown.rs`（shutdown 独立进程验证，避免污染共享 app） | `chat.full-flow` |
| 审批 | `tool_approval` `hook_approval` `plan_approval` | L3 `ipc_agent_ops.rs` | `modals.approvals-questions` |
| Plan / Goal 模式 | `enter/exit_plan_mode` `enter/exit_goal_mode` | L3 `ipc_agent_ops.rs`、`ipc_plan_runtime.rs`、`ipc_goal_runtime.rs` | `flows.chat-plan-goal-edit`、`modals.approvals-questions`、`PlanView.test.tsx` |
| 压缩 / 回退 | `compact` `rewind` | L3 `ipc_agent_ops.rs`（命令面）、`ipc_rewind_runtime.rs`（两轮后真实截断目标轮及后续；32 轮后手动压缩并验证下一条模型请求的上下文收缩） | 前端事件投影 |
| Goal 状态快照 | `goal_snapshot` | L3 `ipc_goal.rs`（挂载 / 覆盖 / 退出）+ `ipc_goal_runtime.rs`（Unix 下真实回合、模型校验和验证命令） | store `syncGoalSnapshot` + Composer goal 徽标 tooltip |
| 权限 / 强度 / steer | `set/cycle_permission_mode` `set/get_effort` `steer` | L3 `ipc_agent_ops.rs` | `composer.slash-history-attachments` |
| 追问 | `ask_user_question_response` `ask_user_input_response` | L3 `ipc_agent_ops.rs` + `ipc_question_runtime.rs`（结构化问答）+ `ipc_input_runtime.rs`（自由文本、敏感标志、持久化请求外部回执）+ `ipc_human_restart.rs`（跨进程保留请求并重试消费答案） | `modals.approvals-questions` |
| 会话生命周期 | `create` `bind` `list` `rename` `fork` `delete` `archive` `unarchive` `list_archived` `replay` `export` `search_sessions` | L3 `ipc_core.rs`、`ipc_session_lifecycle_restart.rs`（跨进程重启） | `sessions.lifecycle` |
| 挂起交互查询面(v1.12) | `bind` 返回 `{permission_mode, pending_gates}`(引擎 gate 注册表快照) | L3 `ipc_pending_gates.rs`;上游 zhuye-tools/zhuye-core 覆盖注册表/落盘/广播 | 审批弹窗 reload 重水合(`hydratePendingGates`) |
| 事件可靠性(v1.12) | `Event.seq` 缺口检测 + `zhuye_event_gap` 合成通知 | 上游 seq 单调契约(session_events)+ 桌面转发器 Lagged 分支 | store 重放收敛 / backgroundSessions 重灌 |
| 上下文构成(v1.12) | `context_composition` 六类分解 | 上游 model_call 计量(指纹去重) | 会话区胶囊容量卡构成条(`SessionCapsule`) |
| 会话统计 | `session_stats` `all_model_usage` `model_rate_cards` | L3 `ipc_core.rs`；上游 zhuye-protocol `cache_hit_rate` 钳制 + zhuye-rollout 旧口径修复单测 | `usage`；L2 `logic/usage/cacheHitRate.test.ts`（命中率钳制）+ `stores/agentStore.test.ts`（回合累计事件不双计、`tokens.turn` 按回合归零） |
| 配置 | `get_config` `save_config` `config_info` `set_model` `get_user_instructions` `save_user_instructions`（用户级自定义指令读写，设置页「个性化」） | L3 `ipc_core.rs` + `ipc_model_discovery.rs`（本地模拟清单失败及相同配置重试）+ `ipc_settings_restart.rs`（跨进程保存的预算约束新 Agent 回合）+ `ipc_settings_concurrency.rs`（并发模型切换不丢写） | `settings.config` |
| 运行时状态 | `agent_status` `credential_pool_status` `recovery_state` `memory_sections` `sandbox_status` | L3 `ipc_core.rs` / `ipc_workspace.rs` | `StatusBar` / `AppShell` |
| 工具 / 技能 / hooks | `list_tools` `list_skills` `rescan_extensions` `list_hooks` `toggle_hook` `list_hook_events` `install_skill` | L3 `ipc_core.rs`、`ipc_hooks.rs`；`ipc_extensions.rs` 验证绑定会话后新增、删除技能的重扫及事件配对；`ipc_skill_runtime.rs` 验证模型加载技能正文；`ipc_v11_features.rs` 验证 `install_skill` repo 形态校验先于网络（成功路径走 GitHub 网络，按 §3 网络类口径豁免；L2 `SkillsView.test` 断言安装成功后自动重扫） | — |
| 记忆 | `list/add/remove_memory` | L3 `ipc_core.rs` | `MemoryView` |
| 会话笔记 | `list_session_notes` `list_note_sessions` | L3 `ipc_core.rs` | `MemoryView` |
| 权限规则 / 白名单 | `list/add_permission_rule` `load/save/check_allowlist` | L3 `ipc_core.rs` + `ipc_permission_errors.rs`（权限文件损坏时报告错误）+ `ipc_permission_concurrency.rs`（并发追加不报错、store 保持可解析）+ `ipc_permission_read_only.rs`（Unix 只读文件报权限错误）；`state/permissions.rs` 单测验证用户目录不可用 | `PermissionRulesSection` |
| 活动日志 | `list/search/clear_activity` `activity_count` | L3 `ipc_core.rs`；`ipc_telemetry_runtime.rs`（真实回合生成记录）；`ipc_activity_disabled.rs`（关闭审计） | — |
| Agent 定义 | `list/get/save/delete_agent_def` `parse_agent_md` `get/set_active_agent` | L3 `ipc_core.rs` + `ipc_agent_preferences.rs`（损坏与其他偏好保留） | `AgentsView` |
| Autopilot | `get/update_autopilot_config` `autopilot_history` | L3 `ipc_core.rs`、`ipc_autopilot_errors.rs`、`ipc_autopilot_runtime.rs`（到期、禁用、重绑定、模型失败与中断）、`ipc_autopilot_agent.rs`（指定 agent 与交错执行）、`ipc_autopilot_restart.rs`（跨桌面进程接管及异常退出恢复）、`ipc_autopilot_limit.rs`、`ipc_autopilot_budget.rs`、`ipc_autopilot_startup_budget.rs`（上限及预算运行态） | AutopilotView |
| Traces / Span | `list_traces` `get_trace` `list_span_logs` `read_span_log` | L3 `ipc_core.rs`；`ipc_telemetry_runtime.rs`（真实模型 trace 与 span） | `TracesView` |
| 工作区 | `list/set/current_workspace` `set/current_workspace_dirs` | L3 `ipc_workspace.rs` + `ipc_workspace_history.rs`（损坏历史保留与报错）+ `ipc_v11_features.rs`（多目录：主/附加校验、去重、回读、清空）；附加目录 → `sandbox_writable` 并入语义由 `state/thread_factory.rs` 单测（保序/去重）；L2 `WorkspacesView.test`（增/删目录输入流、空态、后端拒绝） | `useCurrentWorkspace` / `WorkspacesView.test.tsx`（读取错误） |
| 文件 | `list_dir` `read_file` `write_file` `search_files` | L3 `ipc_workspace.rs` | `FilesView` / `FileTree` |
| Git | `git_status` `git_diff` `git_log` `git_stage` `git_unstage` `git_commit` | L3 `ipc_workspace.rs`（临时仓库内、差异内容、撤销暂存及空提交错误） | `GitView` / `DiffViewer` |
| 终端 | `run_shell`（含 v1.11 `sshHost` 远端分支）`kill_shell` `list_shell_sessions` `pty_start` `pty_write` `pty_resize` `pty_close`（交互终端真 PTY；shell 选择 macOS/Linux=$SHELL、Windows=pwsh/powershell，见 `commands/pty.rs`） | L3 `ipc_workspace.rs`、`ipc_shell_runtime.rs`（会话隔离、生命周期回收与终止副作用）；SSH 参数拼装（`BatchMode` / `ConnectTimeout` / host trim / 命令单参数）由 `commands/shell.rs` 单测覆盖，前缀剥离与会话 `ssh:<host>` 标注由 L2 `useTerminalController.test` 覆盖 | `TerminalView` |
| 媒体 | `list_media` `media_capabilities` `image_process` | L3 `ipc_workspace.rs`（真实 PNG/JPEG、base64、资产及处理产物随文件变更） | `MediaView` |
| 受控浏览器 | `browser_start` `browser_stop` `browser_status` `browser_env` `browser_navigate` `browser_back` `browser_forward` `browser_reload` `browser_set_device` `browser_input` | L3 `ipc_browser.rs`（无实例状态、start 结构化错误且不拉真浏览器、stop 幂等、env profile 路径、导航与设备尺寸命令无实例时结构化失败、`browser_input` 鼠标/键盘两条路径无实例时结构化失败）；Rust 单测 `browser_backend/input.rs`（输入字段反序列化、坐标映射与键鼠转换）及 `browser_backend/page.rs`（帧确认、启动错误）；手动运行的隔离 Chrome 测试覆盖真实帧流、导航、设备尺寸与鼠标键盘输入 | `BrowserView`（替身:空态/帧事件/启停/重新挂载）+ `BrowserDock`（替身:URL 导航/历史/设备档/帧事件/重新挂载；真实窗口画面仍需实机验）+ `logic/browser/browserInput.test.ts`（归一化坐标/可打印文本/双击序号/修饰键合成） |
| SSH 远程开发 | `remote_hosts` `remote_host_save/remove` `remote_test` `remote_bootstrap` `remote_connect` `remote_bind` `remote_disconnect` `remote_sessions` | L3 `ipc_remote.rs`（stub-ssh 按远端命令分支:注册表持久化往返、握手 sid 提取、前台插槽与 isForeground、bind 未知 sid 拒绝、坏握手/未知 host 结构化错误、断开清理、bootstrap 安装自验输出;argv 登录 shell 形态与 bootstrap 脚本内容单测钉死） | `RemoteView`（替身:SSH 卡片主机列表/连接表单/一键安装+自动重测/断开;真机连接实机验） |
| 任务 | `list/create/get/update/claim/stop/release/delete_task` `get_task_output` | L3 `ipc_domains.rs` | `TasksBoardView` |
| 团队 | `list/upsert/get/delete_team` | L3 `ipc_domains.rs` | `TeamEditor` |
| Squad | `list/create/get/delete_squad` `delegate_next` `assign_squad_task` | L3 `ipc_domains.rs` | `SquadView` |
| 定时任务 | `list/add/update/remove_schedule` `get_schedule_status` | L3 `ipc_domains.rs` + `ipc_schedule_runtime.rs`（真实 driver、会话重绑定、启用/禁用及本地模型回合）+ `ipc_restart.rs`（跨进程恢复） | `ScheduleView` |
| 插件 | `list_plugins` `list_marketplaces` `toggle_plugin` `list_plugin_commands` `browse_marketplace` `install_from_marketplace` | L3 `ipc_domains.rs` + `ipc_v11_features.rs`（未注册市场 fail-fast ×2、非法市场名、本地 directory 市场成功路径：浏览字段级 + 一键安装落盘记账与 cache 物化）；依赖 DFS 解析在 submodule `zhuye-plugin/src/dependency.rs` 单测（后序安装 / 环检测 / 跨市场）；L2 `PluginsPanel.test`（展开列插件含版本、一键安装转发、失败 inline 错误、缓存缺失错误） | `PluginsPanel` |
| 子代理 spec | `list/save/get/delete_subagent_spec` | L3 `ipc_domains.rs` | `CollaborationView` |
| MCP | `list_mcp_servers` `mcp_catalog` `upsert/delete_mcp_server` `list_mcp_resources` `list_mcp_prompts` | L3 `ipc_domains.rs` + `ipc_mcp_lifecycle.rs`（服务重配与生命周期）+ `ipc_mcp_agent.rs`（本地模型请求 → 审批 → MCP 子进程 → 工具结果返回模型）；`mcp.rs` 单测覆盖工具冲突和替换后的所有权清理 | `McpManager` |
| LSP | `lsp_status` `lsp_set_enabled` `lsp_warmup` `lsp_diagnostics` | L3 `ipc_domains.rs`、`ipc_lsp_runtime.rs`（预热、诊断、hover 与重启）、`ipc_lsp_agent.rs`（模型经审批调用）、`ipc_lsp_disconnect.rs`（断线和恢复）、`ipc_lsp_startup_cancel.rs`（握手期间关闭及并发启用） | `FilesView` / `CollaborationView` |
| 提示词层 | `get_effective_prompt` `prompt_command` | L3 `ipc_domains.rs` | `PromptLayersModal` + `PromptPicker`（空会话态两级菜单：工具 → 模型变体；`PromptPicker.test.tsx`）+ `promptSelection`（bind 会话级恢复） |
| KMS 知识库 | `kms_list/create/delete/save_page/get_page/list_pages/search` | L3 `ipc_domains.rs`（含独占创建）+ `ipc_kms_links.rs`（外部符号链接） | `KmsView` |
| Side-channel | `start/cancel/list/get_side_channel` + `side_channel_started/finished/status` 事件信封 | L3 `ipc_domains.rs`（终态补发）及 `ipc_mock_provider.rs`（本地模型返回摘要与运行中取消） | `SideChannelView`（含 finished 事件驱动 running → done 的即时终态渲染） |
| 讨论 / 流水线 | `list_discussions` `run_discussion` `cancel_discussions` `validate_pipeline` `list/save_pipeline_config` `run_pipeline` | L3 `ipc_domains.rs`、`ipc_discussion_runtime.rs`（本地模型、身份、实时事件与会话 transcript 持久化）、`ipc_discussion_cancel.rs`（运行中取消与 cancelled 终态）、`ipc_discussion_no_model.rs`、`ipc_discussion_history.rs`（筛选普通会话）、`ipc_discussion_live.rs`（运行中事件）、`ipc_discussion_failure.rs`（失败终态）、`ipc_pipeline_runtime.rs`（多节点与失败传播）、`ipc_pipeline_input_probe.rs`（自定义输入） | `CollaborationView` |
| 远程 / tailscale | `get/update_remote_config` `get_remote_status` `tailscale_status` `tailscale_daemon_command_preview` `tailscale_daemon_status` `status_server_start/state/stop` | L3 `ipc_domains.rs` + `ipc_v11_features.rs`（状态服务器 start→端口→state→stop 幂等；token 经 `update_remote_config` → start 的 IPC 组合路径含真 HTTP 401/401/200 三态）；HTTP 路由守卫与 token 语义另由 `status_server.rs` 单测覆盖（reqwest 真 HTTP） | `RemoteView` |
| 探针 | `ping` | L3 `ipc_core.rs` | `app.smoke` |
| **事件回传通路** | `zhuye_event` 通道(非命令):信封 `{ id, msg }`、`msg.type` 判别子、`EVENT_ID_NONE` 生命周期 id、Submission↔Event id 配对 | L3 `ipc_events.rs` | `agent.protocol-events` |
| **事件转发器韧性** | 转发器在 `RecvError::Lagged` 之后必须存活(慢订阅者不杀死转发器) | L3 `ipc_events.rs` | — |
| **线格式契约(参数形状)** | 全部 198 条命令的参数样本:fakeBackend 收得下；真后端对排除清单之外的样本验证反序列化 | L2 `ipc.payload-contract` + L3 `ipc_payload_contract.rs` + L1 `payload-sample-complete` | 同左(fakeBackend 侧) |
| **持久化往返契约(语义)** | 21 对「写 → 读」(allowlist / config / memory / schedule / mcp / 权限规则 / agent def / 活跃 agent / 子代理 / squad / team / pipeline / KMS / 任务 / 工作区 / autopilot / remote / 文件 / LSP) | L2 `ipc.roundtrip-contract` + L3 `ipc_roundtrip_contract.rs` 双端同表 | 同左(fakeBackend 侧) |
| **假模型全链路** | 有模型的完整一轮:submit → AgentThread → HTTP → SSE 解析 → 事件回传(文本流 / bash 工具 + 审批门 + tool_result 第二跳 / HTTP 500 / 流中 interrupt 及恢复);跨进程回放旧用户与助手消息后继续模型请求 | L3 `ipc_mock_provider.rs`、`ipc_chat_restart.rs`(wiremock 本地假网关,离线确定性) | `chat.full-flow`(ScriptedAgent 模拟层,与 L3 互补) |
| **并发不变量** | 并行只读 / submit 风暴 + 交错 interrupt / 并发配置写(文件始终合法 TOML、不死锁);两个模型切换并发执行后两个 provider 段均保留 | L3 `ipc_concurrency.rs`、`ipc_settings_concurrency.rs` | — |
| **重启恢复** | 进程退出后以同一 `~/.zhuye` 重启:配置 / 记忆 / 白名单 / agent 定义 / squad / 任务 / 定时任务 / 工作区读回；会话重命名、分叉、归档和删除状态跨进程保持 | L3 `ipc_restart.rs`、`ipc_session_lifecycle_restart.rs`(子进程两阶段) | `sessions.lifecycle`(切换水合,单进程内) |
| **数据目录统一** | 桌面与核心共享同一个 `.zhuye` 数据目录；就地追加（权限规则 / 项目记忆）读-改-写，保留文件已有内容 | L3 `ipc_namespace_compat.rs` | — |
| **i18n 渲染级** | 34 条路由 zh-CN 挂载:页面出现中文、无裸 i18n key | — | `views.route-matrix`(zh-CN 遍) |
| **可访问性(audit)** | 34 条路由 axe-core 审计:serious/critical 违规为零(jsdom 无布局,color-contrast 留给视觉层) | — | `a11y.route-matrix`(与路由矩阵共享同一份表) |
| **可访问性(键盘)** | 模态 Tab 焦点陷阱;Escape 线上回执(审批 deny / plan revise);堆叠模态仅栈顶响应 | — | `a11y.keyboard` |
| **性能预算** | reduceEvent 1 万 delta / 5k 会话分桶 / 2k 记录会话水合渲染 / 500 rollout 索引 / 5k 行回放(PERF_STRICT=1 收紧) | L3 `ipc_perf_budgets.rs` | `perf.budgets` |
| **配置向前兼容** | 旧版本/未知键配置在新进程启动:已知键生效、未知键不致命、agent 存活(fixtures: 最小/旧版/未知键/全量) | L3 `ipc_config_compat.rs`(每夹具独立子进程) | — |
| **宿主壳层(菜单)** | 自定义菜单 id ↔ 常量表 ↔ 事件分支对齐;每个发事件的 id 逐个驱动,恰好发出对应 `menu-*` 事件 | `menu.rs` 内嵌单测(mock runtime) | — |
| **视图渲染错误边界** | 视图 render 抛错 → 回退 + 壳层存活 / Retry 恢复 / 切路由复位(此前整树白屏) | — | `errors.boundary` |
| **产物深度(Linux/Windows)** | .deb 解包(usr/bin 可执行 + .desktop(Exec) + 图标 + control 版本) / .AppImage(AppRun + .desktop) / .msi 管理映像(exe + ProductVersion) / 启动冒烟(CI 门控) | L4 `artifact/run.sh` | — |
| **视觉回归** | 路由矩阵 + 交互面(设置弹窗)× dark/light 截图产出（像素比对**当前关闭**：`VISUAL_DIFF_DETECTION = false`，只出图不判定，截图落 `.test-results/visual-current/`）；比较器自测覆盖编码、尺寸和像素差异；真实浏览器断言侧栏菜单锚定、分组折叠、单击主题切换与系统主题变化；真实前端 + `fakeBackend` 浏览器态构建；构建入口必须引 `harness.css`（否则拍到无壳层样式的页面） | L5 `visual/visual.spec.ts` + `visual/png-compare.spec.ts` | — |
| **真窗口 E2E** | 各场景断言及逐平台验收见下方[桌面窗口场景矩阵](#桌面窗口场景矩阵)。 | L5 `e2e/` | — |
| **实模型全链路** | 有**真模型**的完整一轮:`zhuye_submit` → AgentThread → 真 provider(免费模型池)→ 真 SSE → `zhuye_event` 通道。断言:model spec 解析成真实 id(非占位串)、turn 有终态、usage 字段齐全、工具调用成对。**不断言回答文本** | L6 `ipc_live_free_model.rs`(默认 SKIP,`ZHUYE_LIVE=1` 开启) | — |
| **模型发现(清单实时拉取)** | `model = "free"` → 运行时查 provider 清单 → 按免费规则挑一个 → 写进运行时配置;失败**如实上报**(不回落占位串) | L6 `ipc_live_free_model.rs`(随实模型层跑) | — |
| **实模型能力域矩阵** | 15 个场景覆盖**其余依赖模型的命令面**:工具调用(bubble 自动批准)/ 工具审批(prompt→批准→真跑)/ 中断 / 压缩 / 回退 / plan 模式(plan_request→plan_ready→plan_approved)/ goal 模式 / 会话标题生成 / 任务工具 / 子代理 / 追问 / 讨论(llmBacked=true)/ 流水线 / 团队流水线。**模型不配合判跳过**(非失败) | L6 `ipc_live_capabilities.rs`(默认 SKIP) | — |
| **实模型与双轨无头全链路(桌面)** | **12 组 36 场景双轨套件**（`tests/live/desktop_e2e.sh` + `desktop_e2e_run.py` + `desktop_ipc_bridge`）：离线网关轨（`tests/e2e_gateway/run.sh` / `bash tests/run_all.sh e2e-gateway`）全绿覆盖 plan / 交互 / 后台多会话 / 压缩回退 / Goal / 工具与 Worktree / 子代理·侧通道·Task·Team·Squad·讨论流水线 / Cron·Autopilot / 热重载与容灾方言 / 沙箱权限·Hooks·脱敏 / Memory·Notes·KMS·Skills·WASM 插件·MCP·LSP / 可观测与 stub-ssh 远端；真模型轨（`ZHUYE_LIVE=1`）消费 `desktop_e2e.toml` 或 `cli_e2e.toml`；真机窗口交互仍属 `tests/e2e/` 与 `window_e2e.sh` | `tests/e2e_gateway/run.sh` + `live/desktop_e2e.sh`（网关轨确定全绿；真模型轨默认 SKIP） | — |

| **事件面线格式契约(全变体)** | 协议 `EventMsg` **全部 50 个变体**的最小合法样本(`tests/contracts/events.json`):真协议 serde 反序列化 + wire roundtrip + 未知 type/缺必填字段探测器 | L2 `ipc.event-contract` + L3 `ipc_event_contract.rs` + L1 `event-parity`(Rust enum ↔ TS 联合 ↔ 样本表三方奇偶) | 同左(fakeBackend 侧) |
| **协议回放与属性(前端 reducer 兼容哨兵)** | 核心仓 `events.json` **全部变体样本**逐一喂给 `reduceEvent` 不抛错;运行时未知变体返回空 patch 且不吞后续事件(Protocol v0 加变体承诺);fast-check 属性:流式等价(delta 分片 ≡ 整段 agent_message)+ 回放幂等(完整回合重放不重复) | `desktop.contract.replay`(`src/stores/agent/protocol-replay.test.ts`,PR/main 必跑) | `agentStore` reducer |
| **外部 Agent 会话导入**(v1.11 D9) | `zhuye_import_discover` / `zhuye_import_sessions`(两种外部 harness adapter)：未知 kind fail-fast、第二来源切换重发现;adapter 本体解析在 submodule `zhuye-import`(68 单测) | L3 `ipc_v11_features.rs` + L2 `ImportView.test`(kind 切换重发现、发现失败不炸、无来源禁用、dryRun/force 字段级转发、成功/失败行逐条渲染) | `ImportView` |
| **编辑历史消息**(v1.11 F7+D6) | `Op::Rewind` 截断 + composer 预填的组合语义:rewind 目标推算(真实实现 `editRewindTargetFor` 导出直测:index 0 含自身 / 其余前一轮 / 无用户文本不可编辑)、prefill 总线装回草稿 | L2 `ChatEditTurn.test`(真实实现) + `MessageList.test`(turn-edit 入口:可编辑轮才有、点击回传 id、streaming/纯助手轮无入口) | `ChatView` / `MessageList` |
| **HTML 产物预览**(v1.11 D1 轻) | workspace 内文件 srcDoc 静态预览:路径转发 `zhuye_read_file`、iframe sandbox 禁脚本、非 HTML 原文兜底、读失败警告徽标 | L2 `HtmlPreviewView.test` | `HtmlPreviewView` |
| **编辑器偏好:锁定发送**(v1.11 桌面#4) | 非命令面(localStorage `reflect.uiprefs.v1`):键位行为(hook 级)在 `useComposerInput.test`;键位提示随动 + 设置开关 + lock 徽标 + 持久化(默认开 / 回退 / 旧版无键容忍) | L2 `Composer.test` + `DisplaySection.behavior.test` + `uiPrefs.test` | `DisplaySection` |
| **提交操作契约** | Rust `Op` 的 26 个变体、两个 TS 联合和 `ops.json` 样本逐项一致；样本经真实协议 serde 往返，检查字段未被静默忽略，并探测未知变体和缺失必填字段 | L1 `op-parity`、L3 `ipc_op_contract.rs`（不代替运行态测试） | TypeScript 联合 |
| **子代理运行态** | 模型委派经审批运行真实子代理，检查结果回传、进度、终态查询与会话隔离；嵌套链路验证父→子→孙代理、两次结果回传和五次模型请求；定向中断后父回合继续 | L3 `ipc_subagent_runtime.rs`、`ipc_subagent_nested.rs`、`ipc_subagent_cancel.rs`（本地模型） | Inspector 运行态取消按钮 |
| **任务工具与会话笔记运行态** | 本地模型可见全部已注册任务工具，创建任务与笔记后由真实命令读回；模型驱动任务认领、读取、释放、停止和完成，以及团队创建删除，验证审批、状态和工具结果；拒绝空笔记，验证下一回合注入、会话隔离和跨进程恢复后的记忆注入 | L3 `ipc_task_note_runtime.rs`、`ipc_task_tools_runtime.rs`、`ipc_note_restart.rs`；L2 任务板按会话选列表及自动刷新 | 实际文件及模型请求；TaskList 模型明细回归显式忽略，见 `RUNTIME_COVERAGE.md`；任务板为前端替身 |
| **视图行为(九切片)** | home / models / skills / prompts / debug / dictation / about / apps / mobile 的交互与数据投影:会话导航、set_model/set_effort 线格式、`mcp__` 前缀分组、模板经 store.submit、ping 版本面;apps 已收口为 coming soon 占位(断言占位文案且无 connect/disconnect 按钮,mobile 同口径) | — | `views.untested-slices`(路由矩阵之外的交互增量) |
| **门禁自测(测试测试的脚本)** | `lib.sh` 原语；总入口的退出码、状态与用例计数一致性、部分运行、严格跳过；backend/e2e/live runner 的依赖、隔离、结果缺失和异常退出；LIVE_CASE 折叠 | L1 `static/*.test.sh` 自动发现 | — |
**口径**：198 条 `zhuye_*` 命令均有参数样本，真后端契约测试驱动其中
192 条检查参数反序列化；余下 6 条在 §3 说明排除理由。行为断言范围见上表，
不能把参数可反序列化等同于功能成功。静态棘轮统计测试源码里的命令名引用，
不证明对应测试已执行。

---

## 桌面窗口场景矩阵

Linux 与 Windows 共用 WebDriver 场景；macOS 使用 Swift 辅助功能驱动真实 WebView。Linux ARM64 列记录离线门禁结果。macOS 列记录分次调试与定向运行中实际观察到的结果，当前版本的 macOS、Windows 整轮真机验收均后置。

| 场景 | 验收断言 | Linux ARM64 | macOS 已有证据 | Windows |
|---|---|---|---|---|
| `chat` | 收到首段时窗口仍在生成，释放剩余 SSE 后显示完整回复并结束 | 通过 | 分次通过；提前释放末帧也已触发断言失败 | 待验 |
| `approval-allow` | 审批前无目标文件，批准后磁盘内容与模型收到的工具结果一致 | 通过 | 分次通过，已核对文件内容 | 待验 |
| `approval-deny` | 模型收到拒绝回执，工作区中没有目标文件 | 通过 | 分次通过，已核对文件不存在 | 待验 |
| `interrupt` | 请求到达模型后中断，后续输入得到新回复；旧回复不得完成 | 通过 | 已观察到中断与续作，当前版本的旧回复终态断言待验 | 待验 |
| `question` | 单选、多选和自定义答案经窗口提交，由模型替身检查结构化结果 | 通过 | 分次通过，已验证三类答案 | 待验 |
| `session-switch` | 两个会话 ID 不同，来回切换后消息与各自会话一致 | 通过 | 独立窗口运行通过 | 待验 |
| `switch-running` | 切回时仍能看到流式片段和停止按钮，随后完整结束 | 通过 | 定向运行通过 | 待验 |
| `switch-approval` | 切回后可操作待审批请求，批准后验证落盘 | 通过 | 定向运行通过，已核对文件内容 | 待验 |
| `terminal` | 窗口执行命令，显示真实 stdout 与退出码 | 通过 | 调试中补发定向回车后观察到 stdout 与退出码 0；整合后的自动回车待验 | 待验 |
| `file-edit` | 在编辑器修改工作区夹具，保存后读磁盘核对 | 通过 | 定向运行通过 | 待验 |
| `shortcuts` | webview 快捷键链路：⌘K/Ctrl+K 命令面板、⌘I dock 双向开合（校验 `.no-inspector` 与真实可见性）、⌘\` 终端——按 → 断言 → 复原（保持默认布局） | 待验 | 待验 | 待验 |
| `shortcuts-macos` | macOS AX 组合键注入：⌘I dock「关→开 / 开→关」（`.no-inspector` 同步 `visibility: hidden` + `aria-hidden` 收敛 AX 树）+ ⌘K 命令面板 + **⌘, 设置弹窗（原生菜单 accelerator → `menu-settings` 事件消费链，A1 修复后可断言）** + 复按可重复触发 + ⌘\` 终端面板；dock/终端开关状态持久化在 WebView localStorage（不随 `ZHUYE_HOME` 隔离），场景以 AXPress 按钮兜底恢复基态 | 待验 | **通过**（本机宿主，组合键注入 + 断言全链路；复原为尽力而为） | 待验 |

macOS 的缺依赖自测已验证默认跳过、严格门禁拒绝跳过和强制依赖模式报错。超时后的真机清理，以及当前代码一次完整执行全部离线场景的结果，随整轮验收核对。Windows 已接入严格门禁，尚无本次原生窗口执行报告。

指定模型的本地演练有独立报告。macOS 已用同一份显式模型配置分别完成 `live-chat` 和 `live-session`；Linux Docker 已在同一轮通过实模型聊天和双会话恢复。这些结果单独计数。旧 `window.smoke.test.ts` 中挂起的用例不计入本表。

## 3. 显式排除项（自动跑不了 / 不该自动跑）

**覆盖数字**：真后端参数契约覆盖 **192/198** 条命令。下面 6 条**有意排除**
—— 每条都写明原因。排除必须是**有理由
的**，不能是「没顾上」。v1.11 新增的 10 条命令（skill 安装 / 插件市场 ×2 /
多目录工作区 ×2 / 状态服务器 ×3 / 导入 ×2）全部有真实 IPC 测试引用，不在排除之列；
其中 `zhuye_install_skill` 的**成功路径**依赖 GitHub 网络，L3 只验错误路径（§3
网络类口径），成功链路由 L2 行为测试断言（安装后自动重扫）。

| 命令 | 排除原因 | 替代覆盖 |
|---|---|---|
| `zhuye_screenshot` | 截取**真实屏幕** —— 涉隐私 + 需录屏权限 | 无（人工验收） |
| `zhuye_computer_use` | 操作**真实鼠标键盘** —— 会抢用户输入 | 无（人工验收） |
| `zhuye_reveal_path` | 在系统文件管理器里**打开**目录 —— 会动用户桌面 | 无（人工验收） |
| `zhuye_tailscale_daemon_start` / `_stop` | 启停**真实系统守护进程** | `tailscale_daemon_command_preview` / `tailscale_daemon_status` 验命令拼装与状态面 |
| `zhuye_run_security_scan` | 内部跑 `cargo audit` —— 需网络 + 数十秒 | `audit.yml` 独立 workflow 覆盖 |

**「网络类只验错误路径」的含义**：`zhuye_check_update` /
`zhuye_download_install_update` / `zhuye_relaunch_app`（OTA 自更新，
tauri-plugin-updater 只在生产 runtime 注册；mock 下经应用句柄缺失路径验
结构化错误）/ `zhuye_gh_pr_list` / `zhuye_list_provider_models` /
`zhuye_test_provider_chat` / `zhuye_query_plan_quota` 依赖**外网或
OS 集成**。CI 无网时它们**必须**返回结构化错误，不能 panic、不能挂死 ——
能力覆盖层正是盯这一条：网络类只验错误路径的健壮性。

**编排的自动覆盖范围**：L3 用本地模型替身验证讨论中两个角色顺序与并发
发言的身份、记录与事件；用真实 shell 节点验证流水线产出及失败传播。
团队流水线已用本地模型验证 `plan → prd → exec → verify` 四节点真实执行。

> **L6 已覆盖编排命令**：`zhuye_run_pipeline` /
> `zhuye_run_discussion` / `zhuye_run_team_pipeline` 三条在
> `ipc_live_capabilities.rs` 里都有实模型场景（讨论断言
> `llmBacked === true` —— 证明真的走了模型而不是 noop 回落；流水线需要
> 一个**与节点标签同名**的 team，这是上游的硬约束）。

**TaskList 模型可见明细的缺口**（v0.0.3 登记）：上游 `TaskList` 工具的
模型可见输出只有「N tasks in list」汇总，任务明细（subject/status/owner）
只在 metadata 里，模型拿不到 —— 模型无法据此认领具体任务。曾以
`#[ignore]` 用例占位（`model_can_read_task_list_details`），与发布门禁
「忽略项 = 未审过」原则冲突，已移除；待上游把明细补进文本输出后在
`ipc_task_tools_runtime.rs` 随实现补用例。

**`zhuye_generate_session_title` 的特例**：它**已覆盖**，但只覆盖到前置
守卫（空会话 → 「session has no user message to summarize」）。真正生成
标题需要模型，不在自动层。

---

## 4. 已知债务（棘轮项）

下列指标当前存量不达标，由 `tests/static/baseline.json` 记录基线，
**新增违规立即失败**，存量逐步偿还：

| 项 | 现状 | 棘轮规则 |
|---|---|---|
| 生产文件 ≤ 500 行 | `src-tauri/src/commands/sessions.rs` 等 11 个文件超限 | 新增超限文件 → L1 失败 |
| `protocol-bridge.md` 命令覆盖率 | 91.9% | 覆盖率跌破基线 → L1 失败 |
| 已完成命令的测试入口 | **198/198** 条命令均有 IPC/命令体单元测试引用或带原因的环境排除（当前 1 条:`zhuye_run_security_scan` 依赖联网 RustSec 数据库；v1.11 新增 10 条已全部接入 `ipc_v11_features.rs` 或 crate 单测） | 新增无证据命令、坏排除表、空原因或过期排除项 → L1 失败 |

另有**已知的真后端行为特征**（能力覆盖层照实记录，不算缺陷）：

- **配置命令是「读快照 → 改一项 → 整份写回」**。`upsert_mcp_server` /
  `lsp_set_enabled` / `save_pipeline_config` / `add_schedule` /
  `toggle_plugin` / `save_config` 都如此。两个这样的命令**并发**执行会
  丢更新（后写的拿的是更早的快照）。真实桌面里命令都从同一个 UI 线程
  发起，不会并发；能力覆盖层里则用 `common::state_lock()` 把它们串起来，
  否则断言不确定（实测会随机丢 MCP 条目）。
- **记忆是「每 scope 一条」而非「每 key 一条」**：`zhuye_list_memory`
  返回的两条记录 `key` 固定为 `"(all)"`，`value` 是该 scope 的
  `MEMORY.md` 全文。增删是按 `## <key>` 块做的。
- **`zhuye_create_session` 只分配 id，不落盘** —— 归档搬的是磁盘上的
  文件，所以对新分配的 id 归档是 no-op（后端日志：`not found (no-op)`）。
- **`zhuye_upsert_mcp_server` 写的是配置**，`zhuye_list_mcp_servers`
  读的是同一份配置快照 —— 两者在同一次调用序列里一致。
- **`zhuye_toggle_plugin` 对不存在的插件幂等返回 `Ok(null)`**，不报错。
- **`zhuye_release_task` 对未认领的任务报错**（`not claimed (nothing
  to release)`）；`zhuye_claim_task` 在无待认领任务时返回 `null`。
- **菜单构建不能在测试线程跑**:muda 绑定主线程(macOS 实测
  `MenuChild can only be created on the main thread`),「构建出的菜单 ↔
  常量表」互校因此退化为静态对齐自检 + 行为派发测试(`menu.rs` 单测)。
- **dock / 全局快捷键为平台运行时绑定**(AppKit 主线程 / global-shortcut
  插件),无纯逻辑可单测;dock 的降级语义由 `ipc_workspace.rs` 的
  「mock runtime 下静默 no-op」覆盖,快捷键由人工验收。
- **启动冒烟默认关**:本机跑门禁会弹真窗口抢焦点;`CI=1` 或
  `ARTIFACT_LAUNCH_SMOKE=1` 时启用,Linux 需 xvfb-run。
- **`kms_list_pages` 的 `Page.name` 实际带 `.md` 后缀**(与 app-core
  结构体文档注释「不含 .md」相悖) —— 契约按**实际行为**对齐(fake 与
  roundtrips 均为带后缀形态),上游文档注释待修正。
- **空字符串工具结果在 OpenAI 兼容网关上有路线性雷**(L6 免费池实测):
  `zhuye-discussion` 的 `read_messages` 空邮箱返回 `text: ""` →
  `zhuye-llm` 序列化为 `"content": ""` → Kilo 网关 Cohere 路线 400
  (`all elements in tool_results must have the 'outputs' property`)。
  wiremock(L3)与 Anthropic 直连不触发,只有部分 OpenAI 兼容路线判死。
  上游待修(工具层占位文本或序列化层归一化);修复前 L6 discussion 场景
  在该路线上稳定 FAIL,属**已定位的上游缺陷**,不是演练层的误判。
- **`EventMsg::AskUserInput` 的 `discriminant()` 与 serde wire tag 不一致**(上游内部):
  discriminant 返回 `"ask_user"`,serde `rename_all=snake_case` 的 wire tag 是
  `ask_user_input`。事件面契约(L3 `ipc_event_contract.rs`)因此锚定
  **wire type**(重序列化后的 `type` 字段)而非 discriminant —— wire 才是
  `zhuye_event` 通道上消费者看到的形态。上游待统一(discriminant 跟随
  serde tag),修复后桌面无感(前端走 wire)。
- **`ContextCompactedStrategy::LlMSummarize` 的 wire 值是 `ll_m_summarize`**
  (serde snake_case 对 `LlMSummarize` 的缩写分段),不是 `llm_summarize`。
  前端 `ContextCompactedPayload.strategy` 已按 wire 修正 —— 此前类型写的
  `llm_summarize` 永远匹配不上真实事件(事件面契约实测抓到)。
- **side-channel `startedAtMs` 双时间源**(L3 实测,毫秒翻边时 flaky):
  `registry.start()` 给句柄打一次 `now_ms()`(快照/列表数据源),上游
  `submission_loop` 构造协议 `SideChannelStarted` 应答时**重新取**
  `now_ms()`(`submission_loop.rs:1190`)—— 两次调用跨毫秒边界时相差
  1ms,桌面 ipc_domains 的严格相等断言偶发失败。桌面测试改为身份字段
  严格断言 + 时间戳 ≤5ms 容差;上游待修(`driver.start()` 返回句柄
  stamp 供协议应答复用,单一事实源),修复后可收回严格相等。

---

## 5. 怎么读这张表

- 某个能力域在「真后端覆盖」列有文件 → 必须查看文件中的具体断言，不能推断该领域的所有操作都已验证；
- 前端测试的模拟后端与真后端测试分别提供证据，不能合并宣称真窗口端到端覆盖；
- 两列都空 → **未覆盖**，应当补用例（不允许默默留着）；
- 在 §3 排除表 → 有意识地不自动跑，理由已备案。

按功能逐项区分前端替身、真后端与真窗口的证据和待补场景，见
[运行态集成覆盖清单](RUNTIME_COVERAGE.md)。
