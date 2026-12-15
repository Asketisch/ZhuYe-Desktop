# crates/desktop-host/src/state/ —— AgentThread 宿主

> **何时读我**：动 `MinimalAgent` / AgentThread 宿主行为（安装、提交、换绑、热重载、插件接线）前读我。

## 模块概述

`state.rs` 是 facade：只暴露 `MinimalAgent` 顶壳与 thin 委托方法，真实现按职责拆在同目录子模块（`reload/tests.rs`、`session_coordinator/*_tests.rs` 就位测试）。外部消费方（`services/*` 与 `gpui`）只消费 `MinimalAgent` 公开 API，Submission / Event 形态不随内部重构变化。

## 核心文件导航

| 文件 / 分组 | 一句话职责 |
|---|---|
| `state.rs` | facade：`MinimalAgent` 顶壳、子模块布线、thin 委托 |
| `agent.rs` | `pub(crate) struct MinimalAgentInner` 共享内部状态（含实例级 `host_workspace: HostWorkspace`、实例级 `sessions: SessionCoordinator`、**已应答 plan gate 注册表 `resolved_plan_gates`、每会话固定审批策略 `pinned_approval_policies` / 未建绑占位 `pending_unbound_approval_policy` 与未建绑提示词占位 `pending_unbound_prompt_selection`**、启动期 `install_started`/`install_ready` 就绪监视、后台记忆整理任务的 `memory_consolidation_started` 去重位） + `MinimalAgent::degraded_reason` / `live_background_session_ids`（`test-support` 特性提供 `set_degraded_for_test`） + `ensure_isolated_zhuye_home`（测试期一次性固定临时 `$ZHUYE_HOME` 阻断污染 `~/.zhuye`） + `new_empty` / `new_empty_isolated`（测试隔离：`build_isolated_inner` 隔离 `$ZHUYE_HOME`、独立临时工作区数据目录与纯内存 `ActivityLog`，并注入空默认配置） + 状态诊断快照；初始 fallback workspace = cwd，cwd 解析失败回退 `$HOME` |
| `construct/model_spec.rs` | model spec 解析专题：降级原因 / 显式解析兜底（模型组 `[[model_group]]` 按组 id 查组内凭据）/ 动态清单发现（消费方 install / reload）/ `sync_context_window_overrides`（模型解析后把上下文窗口覆盖表按**最终模型**重灌到 `zhuye-llm` 全局表；`build_registry` 只用静态 spec 灌过表，`model = "free"` 解析出的真实 id 需要重新键入） |
| `construct/install.rs` / `construct/thread_factory.rs` | 二段构造第二阶段 `install_agent_thread` / `construct_thread` 与 `construct_thread_with_prompt`（install 与 rebind 共享线程构造路径，透传恢复的 `PromptSelection`）；注册进程内原生 `browser_*` 工具并同步 `[sandbox]` URL 策略到 `BrowserActuator`；子代理继承父线程配置与工作区，治理配置（`with_sandbox_default`、`with_sandbox_network_allowlist`、`ResultBudget.emit_locator`、`with_audit_log`、`memory_editor`、`with_per_turn_input_tokens`、`with_ask_user_question_timeout_secs` 与每会话固定 `with_approval_policy`）随线程快照，Plan / Goal / SmartPrompt 运行态交由 `PlanModePlugin` / `GoalModePlugin` / `SmartPromptPlugin` 托管；内置工具注册（`register_builtin_tools_with_gates` + `[ask_user_question].max_options` 注入与 25 核心内置工具）带 `bundled_tool_gates_with_profile` 门控（`resync_builtin_tools_on_config_reload` 供 `[ask_user_question]` 热重载整面重注册）；输出脱敏器按 `[sanitize]` 段构建，子代理工厂接会话 telemetry sink 并共享审批上下文与取消令牌 |
| `construct/session_deps.rs` | 会话级依赖装配 —— 上游 `zhuye-session` 装配单源的桌面落点：会话 telemetry sink（model-io 文件名绑定会话 ID）/ `bootstrap_m4` 直连（返回完整 `M4BootstrapOutput`：deps + 记忆栈 + 偏好库路径，供 exec 专属工具挂载；线程构造期的内存配置快照 + compact 主前缀槽 + telemetry；rollout 由调用方挂 `GuardedRecorder`）/ 侧通道 driver 装配 `build_side_channel_driver`（与上游 `zhuye_session::build_side_channel_factory` 同口径继承 approvals / 权限解析器 / YOLO / 路由策略 / sanitizer / telemetry / compact 独立槽，工具注册表逐 spawn 复制防污染；桌面超集：sandbox 含 GUI 附加目录、prompt_guard、InheritedPlanGate）/ coordinator 模式（`apply_coordinator_from_config` + 团队 spec 在宿主运行时补入） |
| `construct/exec_tools.rs` | exec 专属工具的桌面注册（定义已下沉 `zhuye-session::tools`、`zhuye-exec` 仅重导出；本目录按 headless 口径接线，不复制工具逻辑）：`memory` / `preference` 经 `zhuye_session::register_session_m4_tools` 单源随会话装配注册（Runtime 来源，`memory` 审计记录定位本会话 rollout）/ `cron` 绑 agent 级调度器（Builtin 来源）/ `goal-queue` 插件的 `queue` —— 按 `bundled_plugin_enabled_with_profile` 接线，事件驱动队列 driver（4 参数 `zhuye_session::start_queue_driver`，无跨层探针与轮询）句柄存 `inner.goal_queue`（`goal` 工具与控制器已迁入 `GoalModePlugin`，同会话幂等、换会话重接、停用撤除；`plugins::apply_bundled_tool_gates_with_profile` 的开关变更同步入口） |
| `submit.rs` / `submit_tests.rs` | per-turn 提交流水（submit / `submit_op` 对 `Goal`/`Plan`/`PromptCommand`/`SetPermissionMode` 等插件控制面自动等待异步挂载就绪后投递 / interrupt；`ensure_workspace_matches` 识别显式空串无工作区标记 `""`；单测外置 `submit_tests.rs` 以守 ≤ 500 行预算） |
| `session_coordinator/` (`mod` / `background` / `rebind` / `unbind` / `recorder_guard` / `rebind_tests` / `lifecycle_tests`) | 统一会话生命周期协调器（收拢前/后台线程槽、`background_running` / `active_turn_sessions`、统一 FIFO 作用域广播 `ScopedSessionEvent` 与宿主机全球广播句柄 `GlobalEventTx`（保留 `session_tx`/`background_tx` 兼容）、前/后台事件路由（`start_forwarder` 对 `ev.id != EVENT_ID_NONE` 的 `PluginState` / `PromptList` / `PromptSwitched` / `Error` / `SideChannel*` 与 `serve.rs` 同口径去重避免双发）、换绑与显式前台解绑 `unbind_foreground`（切换目录/回首页时无损降级运行中会话至后台保活表并构建新工作区占位线程，停止旧 `cron_driver`/`goal_queue`）与热 reload 重绑（首次绑定真实会话时继承并清空 `pending_unbound_prompt_selection` 占位提示词选择；含 `prune_idle_background` / `sync_background_runtime_tuning` 清理或同步暖后台线程）、Cron 换向、删除/归档同步清理后台滞留线程与写入闸门 `RecorderGate` / `GuardedRecorder`、过渡与重绑互斥锁、`rebind_generation` 代数通知、`foreground_remote` 远程插槽与 `foreground_remote_ws` 同步远端工作区 `(host, cwd)` 状态） |
| `reload.rs`（+ `reload/smart_prompt.rs` / `reload/tests.rs` / `reload/wiring_tests.rs` / `reload/prompt_switch_tests.rs`） / `config_tx.rs` | 配置热重载（差异判定走上游 `ConfigDiff`：接入栈重建 + 构造期快照段重绑；`hot_reload_provider_stack` 收窄为 `pub(crate)`，在重绑前将 `[token_budget]` / `[cache_warming]` 就地同步至前后台线程、`McpServers` / `LspServers` 增量热重载，`[goal]`（`max_turns` / `verification_model` / `verify_timeout_seconds`）与 `sanitize` 随 `reload_plugins_v2_with_scope(..., sanitize_changed)` 热重挂；未绑定会话切模经 `pending_unbound_prompt_selection` 同步占位选择，`SmartPromptPlugin` 快照经 `reload/smart_prompt.rs` 读取 `ActivePromptPolicySnapshot`，强制重绑保留原会话提示词选择并在 `Auto` 模式下复核切换；`plugins` / `routing` / `prompts` / `goal` / `sanitize` 变更经 `reload_plugins_v2_with_scope` 作用域重载；`[web_search]` 变更同步工具门，`[ask_user_question]` 变更重注册内置工具面） / 单源配置与 UI 目录事务层（`ReloadMode::{Strict,BestEffort,PersistOnly}`、侧车对账、`HostWorkspace` 隔离路径落盘与 `switch_active_group`） |
| `plugins/` (`mod` / `mount` / `expand` / `tests`) / `plugins/plugin_hooks.rs` / `plugins/plugin_status.rs` / `plugins/prompt_guard.rs` / `plugins/web_search.rs` | Plugin v2 接线（`bootstrap_plugins_v2` / `reload_plugins_v2_with_scope` 按 `PluginProfile` 与变更域（含 `sanitize_changed`）统一装配默认内置运行时插件（含 `SmartPromptPlugin::with_initial_selection`、`GoalModePlugin`（`max_turns` / `verification_model` / `verify_timeout_seconds`）、`PlanModePlugin` 等 23 项）与经 `zhuye_session::thread_runtime_plugin_extras_with_selection` 注入的宿主额外状态、`ModelRoutingPlugin`、`user_command_dirs`、`apply_bundled_tool_gates_with_profile`，`refresh_installed_plugins` 同源保留当前提示词选择并重建扩展上下文） / 插件事件桥（`BeforeModelCall` / `OnModelPoolExhausted` / `AfterModelCall` / `TurnSettled`、`sync_plan_mode_gate_marker` 与 `wait_for_plugins`）/ 加载快照 / 提示注入守卫装配 / web_search key 判定 |
| `orchestration/autopilot.rs` / `quota/` (`mod` / `smart_switch`) / `remote_config.rs` | Autopilot 装配 / coding plan 额度与钱包余额（tracker 构建与厂商 provider 映射走上游 `ZhuyeConfig::build_quota_tracker` / `QuotaSource::build_provider` 单源，安装时 `load_state` 恢复持久化窗口；`max_tokens=0` = 本地窗口不判耗尽）+ `SmartSwitchController` 主动配额轮询（`GroupDrained`）/ 远端连接配置 |
| `construct/memory_consolidation.rs` | 后台记忆整理（与 exec headless 同款的宿主侧运维任务）：`install_agent_thread` 起 agent 生命周期唯一一个任务（`memory_consolidation_started` 去重），每个周期按**当时的前台工作区**整理 Project + User 两个 scope 的 MEMORY.md（同名条目合并、空条目剔除；核心 `Consolidator` 幂等）；间隔 `ZHUYE_MEMORY_CONSOLIDATE_SECS`（默认 300，0 = 关闭），sqlite 记忆后端不整理 |
| `agent.rs` 内 `browser` 字段 | `BrowserManager`（内持 `BrowserActuator`），`MinimalAgent::browser_actuator()` 供原生工具与交互通道共控同一多标签浏览器引擎 |
| `remote.rs`（+ `remote/{askpass,bootstrap,config_sync,known_hosts,pump,sessions,transport,workspace_proxy,tests}.rs`） | SSH 远程会话管理器 v2：host 注册表（`$ZHUYE_HOME/remote-hosts.json`，含 `has_password`/`sync_local_models`/`default_cwd`/`ssh_bin`）+ `zhuye-secrets` 加密密码保管与跨平台 `AskpassGuard`（Unix 一次性 0o700 脚本；Windows 独立 `zhuye-ssh-askpass.exe` + `ZHUYE_ASKPASS_SELF` 便携兜底、`CREATE_NO_WINDOW`、`UserKnownHostsFile` 显式透传）+ `bind_foreground_remote`/`update_session_cwd` 同步维护 `foreground_remote_workspace()` + 建连前 `known_hosts` 公钥指纹预检/冲突阻断 + 全量本地 `[[model_group]]`/凭据增量同步至远端 `~/.zhuye/` + 多行事件握手、`zhuye serve --resume` 断线状态保留/远端历史读取 + OpenSSH ControlMaster POSIX 工作区/Git 代理执行器 + 面向全球及中国大陆用户首选 `gh-proxy.com`（直连与 `ghfast.top` 回退及 `tar -tzf` 校验）并随 `global_accel_options` 联动的 `bootstrap` 安装脚本 |
| `governance/permissions.rs` / `governance/sandbox.rs` / `governance/sandbox_writable.rs` / `orchestration/side_channel_forwarder.rs` / `orchestration/subagents.rs` / `orchestration/task_hooks.rs` / `orchestration/activity.rs` / `orchestration/discussion.rs` | 权限层装配（规则集不完整时 fail-closed 为 Ask，桌面有意的加强）与 `MinimalAgent` 每会话固定审批策略存取 / OS 沙箱落点 / GUI 附加可写目录并入 / 终态事件补发 / 子代理工具注册（explorer 回落提示词留空，由工厂按子代理实际模型解析；`call_<role>` 与会话笔记工具 `add_session_note` 经 `register_runtime_tool` 注册，套 runtime 来源的权限 floor 与工具定义扫描） / 任务生命周期转发 / activity 订阅 / 讨论运行态 |

## 本地契约与同步点

- 宿主状态不变量（`install_agent_thread` 时机、Lagged 容忍、close-to-tray）只认根 [AGENTS.md](../../../../AGENTS.md)「关键不变量」，本篇不复述。
- 与 `domain` 的消费关系：本目录经 `state.rs`、`orchestration/activity.rs`、`agent.rs`、`governance/sandbox.rs`、`submit.rs`、`construct/thread_factory.rs` 消费 `crate::domain::*`，完整消费方地图与收敛判定见 [../domain/AGENTS.md](../domain/AGENTS.md)。
- 改 `reload.rs` 行为时同步补 `reload/tests.rs`（`#[cfg(test)] mod tests;` 目录形式，与 `memory_store/tests.rs`、`services/config/tests.rs` 同一模式）。
- **配置热重载的差异判定**走上游 `ZhuyeConfig::diff`（强类型穷尽解构，上游新增顶层段时在 `ConfigSection` 显式归类）：`provider_stack_changed` = `affects_model_registry`（`model_group` / `active` / `model` / `context_windows` / `model_discovery`）+ `routing`，任一变化即重建 registry；`thread_snapshot_changed` 列出 `construct_thread` 构造期读取的全部段（`compact` / `task_budget` / `sandbox` / `sanitize` / `prompt_guard` / `provenance` / `dynamic_context` / `prompts` / `subagent_models` / `subagents` / `coordinator` / `web_search` / `permissions` / `tool_results` / `tool_journal` / `turn_scheduling` / `telemetry`）与派生门控标志，任一变化即强制重绑当前会话。线程构造期新读取配置段时**必须**同步登记进 `thread_snapshot_changed`，否则改配置要等下次切会话才生效。
- **配额窗口持久化**：`quota::install_quota_tracker` 建 tracker 后必须 `load_state` —— 引擎每次 `record_usage` 后写 `~/.zhuye/quota-state.json`，但恢复只在显式调用处发生，漏掉即重启或配置保存后已用额度清零（headless 与库门面同款）。
- **装配单源**：会话级依赖（telemetry sink / `M4Deps` / coordinator）只经 `state/construct/session_deps.rs` 消费上游 `zhuye_session`，本目录不复制装配逻辑；`ZhuyeConfig → AgentConfig` 的治理映射须与 `zhuye_session::apply_zhuye_config` 逐项同源，上游新增映射项时同步 `construct/thread_factory.rs`。本 crate 不依赖库门面 `zhuye` 与 `zhuye-exec`。
- **后台会话线程表（v1.x 后台持续运行）与作用域事件不变量**：由 `SessionCoordinator`（`state/session_coordinator/`）统一持有的 `background`（`Vec<(ThreadId, Arc<AgentThread>)>`，上限 `MAX_BACKGROUND_THREADS`）+ `scoped_tx`（`ScopedSessionEvent { session_id: Option<Arc<str>>, event }` 单一 FIFO 作用域事实源，同步镜像到兼容旧通道 `session_tx`/`background_tx`）+ `background_running`（forwarder 按 turn 生命周期维护）+ `active_turn_sessions`（降级与二次切回均保留后台活跃标志并防误驱逐）。不变量：跨会话换绑或通过 `unbind_foreground` 切往新目录/首页时**不得 cancel** 旧线程（会话级令牌 = `Op::Shutdown`，「切走即停」的根因）；**同一 session 不允许两个 live 线程**——原地重建（forced 热重载 / pending error 重试）、超限驱逐与 `deactivate_session` 删除/归档后台会话仍走 cancel，并在驱逐/`clear_background`/后台停用时通过 `background_tx`/`scoped_tx` 补发合成 `ShutdownComplete` 通知前端收起呼吸灯；forced 换绑清空后台表（provider 栈已重建，旧线程攥旧 registry）。`SessionCoordinator::route_event` 无论前台是否仍指向当前线程，始终带着来源 `sid` 写入 `scoped_tx`；`submit.rs` 的 per-turn forwarder 带提交时 bound sid（流式 delta 只走 per-turn 通道，降级后的 turn 靠它路由到后台通道）。
- **rebind 代数信号**：`SessionCoordinator` 内的 `rebind_generation`（watch）在每次成功换绑时自增；`submit` 里挂在插件挂载等待上的提交据此快速失败（旧实现靠 cancel 旧线程间接解挂，后台化后线程不再被取消）。
- **一个线程一个 forwarder**：`AgentThread::subscribe_session()` 是**追加订阅者**语义（每次调用新建一条 mpsc 通道挂进 `session_subs`），同一线程挂两个 forwarder 会让每条事件被**双发**到前台通道（delta 文本翻倍）。线程的会话 id 终身不变，其 forwarder 自首次绑定起一直存活 —— promote（bind 回后台会话）**不得**再起 forwarder（`session_coordinator/rebind.rs` 的 `promoted` 标记）。`forwarder_count` 供回归断言（`session_coordinator/rebind_tests.rs::promote_does_not_start_second_forwarder`）。
- **沙箱配置进线程快照（workspace-write）**：`construct/thread_factory.rs` 主线程与侧通道线程都带 `with_sandbox_writable`（`[sandbox].writable_dirs` ∪ GUI 附加目录）、`with_sandbox_network`（`[sandbox].allow_network`，此前只写盘不被消费）与 `with_sandbox_protect_git`（`[sandbox].protect_git`）。配置在 bind 时快照 → `[sandbox]` 段变更经 `reload.rs` 强制重绑对当前会话生效（`os_level` 例外：submit 每轮盖章，无需重绑）。**确认启用或以「完全访问（`ApprovalPolicy::FullAccess`）」提交时**，`services::connect::ensure_full_access_network` 会放行 `[sandbox].allow_network = true` 并热重绑当前会话线程以解除 `local_only` 出站拦截，且当 `[sandbox].protect_git` 未显式锁定（`None` / 默认「跟随访问策略」）时，本轮 OS 沙箱与工具路径保护按需放开 `.git` 写入（设为 `true` 则仍强制锁定 `.git`）；其余 OS 文件写边界（系统目录与 `.agents`/`.aws`/`.zhuye` 保护）、`UntrustedGate` 与 `PlanModePlugin` 的 `.zhuye/plan` 白名单约束仍继续生效。

- 恢复历史会话走 `SessionLedger::hydrate_from_records` 单源水合（`bind.rs` 一次重放，`rebind_session_with_recovery` 在提取 `hydrated.prompt_selection` 后经 `construct_thread_with_prompt` 注入 `SmartPromptPlugin`，并在线程就位后调用 `apply_hydrated_to_config` + 写 `pre_hydrated` 槽）：prompt 快照 / 污点源 / 动态清单 / 提示词选择 / 未决工具执行随恢复生效，promote 分支与新建分支同等覆盖；同会话短路不注入（引擎已消费的未决记录不得复活）。治理配置变更需重绑线程。

## 禁止事项

- 不要在异步运行时就绪前调用 `install_agent_thread` —— `new_empty()` 同步初始化、`install_agent_thread()` 在 `HostRuntime::boot` 的异步上下文里安装（见 [../../../../docs/architecture/architecture.md](../../../../docs/architecture/architecture.md) §6）。
- 不要绕过 `MinimalAgent` 顶壳把 `MinimalAgentInner` 内部字段直接暴露给 `gpui`。
- 新增子模块必须同步更新本篇导航表与 `state.rs` 的 `mod` 布线，两处缺一即导航失真。
- 不要在本目录复制 `crate::domain` 或上游 crate 已有的领域实现——先过 `domain` 篇的收敛判定。

## 注意事项

- `agent.rs` 逼近 500 行生产文件预算（`construct/thread_factory.rs` 侧通道装配外移 `construct/session_deps.rs` 后 ~440 行；`state.rs` 收敛至 ~427 行） —— 新增代码优先拆子模块（全部 `.rs` ≤ 500 行；`plugins/`、`quota/`、`reload/` 已拆目录），`state.rs` 只放 `mod` 布线与 thin 委托。
- `shell_sessions.rs`（本目录之外的同名顶层文件）仅剩类型锚点，实现已收编上游 `zhuye_shell`——别往里回填逻辑。

## 子目录路由

| 子目录 | 职责 | 读哪篇 |
|---|---|---|
| `construct/` | 线程构造与装配 | [construct/AGENTS.md](construct/AGENTS.md) |
| `governance/` | 权限与沙箱落点 | [governance/AGENTS.md](governance/AGENTS.md) |
| `orchestration/` | 任务生命周期转发与编排胶水 | [orchestration/AGENTS.md](orchestration/AGENTS.md) |

## 深入阅读

- 根 [AGENTS.md](../../../../AGENTS.md) — 架构「关键不变量」
- [../../AGENTS.md](../../AGENTS.md) — `desktop-host` 层篇
- [../domain/AGENTS.md](../domain/AGENTS.md) — 领域服务子域与收敛判定
- [../../../../docs/architecture/architecture.md](../../../../docs/architecture/architecture.md) — 系统架构
