# crates/zhuye-desktop-host/src/state/ —— AgentThread 宿主

> **何时读我**：动 `MinimalAgent` / AgentThread 宿主行为（安装、提交、换绑、热重载、插件接线）前读我。

## 模块概述

`state.rs` 是 facade：只暴露 `MinimalAgent` 顶壳与 thin 委托方法，真实现按职责拆在同目录子模块（`reload/tests.rs`、`rebind/tests.rs` 就位测试）。外部消费方（`services/*` 与 `zhuye-gpui`）只消费 `MinimalAgent` 公开 API，Submission / Event 形态不随内部重构变化。

## 核心文件导航

| 文件 / 分组 | 一句话职责 |
|---|---|
| `state.rs` | facade：`MinimalAgent` 顶壳、子模块布线、thin 委托 |
| `agent.rs` | `pub(crate) struct MinimalAgentInner` 共享内部状态（含后台线程表、`active_turn_sessions` 活跃轮次会话集合、**已应答 plan gate 注册表 `resolved_plan_gates`**、启动期 `install_started`/`install_ready` 就绪监视） + `MinimalAgent::degraded_reason` / `live_background_session_ids`（`test-support` 特性提供 `set_degraded_for_test`） + `ensure_isolated_zhuye_home`（测试期一次性固定临时 `$ZHUYE_HOME` 阻断污染 `~/.zhuye`） + `new_empty` / `new_empty_isolated`（测试隔离：`build_isolated_inner` 隔离 `$ZHUYE_HOME` 并注入空默认配置，不读写真实用户 `~/.zhuye`） + `active_workspace`/`is_unassigned_workspace` + 状态诊断快照；初始 workspace = cwd，cwd 解析失败回退 `$HOME` |
| `model_spec.rs` | model spec 解析专题：降级原因 / 显式解析兜底（模型组 `[[model_group]]` 按组 id 查组内凭据）/ 动态清单发现（消费方 install / reload） |
| `install.rs` / `thread_factory.rs` | 二段构造第二阶段 `install_agent_thread` / install 与 rebind 共享的线程构造路径；子代理继承父线程配置与工作区，治理配置随线程快照；内置工具注册带 bundled 插件门与 verify-hooks 门控注入；线程构造注入 `with_tool_env`（主线程与侧通道线程同源） |
| `submit.rs` / `session.rs` | per-turn 提交流水（submit / submit_op / interrupt；`ensure_workspace_matches` 识别显式空串无工作区标记 `""`）/ session broadcast 入口 |
| `rebind.rs`（+ `rebind/tests.rs`） / `reload.rs`（+ `reload/tests.rs`） | 会话换绑（后台持续运行：demote/promote/后台表） / provider 栈热重载（plugins 段变更含门控工具差量同步） |
| `plugins/` (`mod` / `mount` / `expand` / `tests`) / `plugin_hooks.rs` / `plugin_status.rs` / `prompt_guard.rs` / `web_search.rs` | Plugin v2 接线（`bootstrap_plugins_v2` / `reload_plugins_v2` / `ModelRoutingPlugin` / `user_command_dirs` / `apply_bundled_tool_gates` 含 `deferred_call`）/ 插件事件桥（含 `BeforeModelCall` / `OnModelPoolExhausted` / `AfterModelCall`）/ 加载快照 / 提示注入守卫装配（共享 `GuardStats`）/ web_search key 判定 |
| `autopilot.rs` / `quota/` (`mod` / `smart_switch`) / `remote_config.rs` | Autopilot 装配 / coding plan 额度与钱包余额（十三家 `make_provider`；`max_tokens=0` = 本地窗口不判耗尽）+ `SmartSwitchController` 主动配额轮询（`GroupDrained`）/ 远端连接配置 |
| `agent.rs` 内 `browser` 字段 | 受控浏览器管理器（`crate::browser_backend`）：启动/attach + screencast 帧流；tokio Mutex |
| `remote.rs` | SSH 远程会话管理器：host 注册表（`$ZHUYE_HOME/remote-hosts.json`）+ serve 子进程传输 + 事件泵 + 远端 bootstrap 安装脚本 |
| `permissions.rs` / `sandbox.rs` / `sandbox_writable.rs` / `recorder_guard.rs` / `side_channel_forwarder.rs` / `subagents.rs` / `task_hooks.rs` / `activity.rs` / `discussion.rs` | 权限层装配 / OS 沙箱落点 / GUI 附加可写目录并入 / 会话写入协调 / 终态事件补发 / 子代理工具注册 / 任务生命周期转发 / activity 订阅 / 讨论运行态 |

## 本地契约与同步点

- 宿主状态不变量（`install_agent_thread` 时机、Lagged 容忍、close-to-tray）只认根 [AGENTS.md](../../../AGENTS.md)「关键不变量」，本篇不复述。
- 与 `domain` 的消费关系：本目录经 `state.rs`、`activity.rs`、`agent.rs`、`sandbox.rs`、`submit.rs`、`thread_factory.rs` 消费 `crate::domain::*`，完整消费方地图与收敛判定见 [../domain/AGENTS.md](../domain/AGENTS.md)。
- 改 `reload.rs` 行为时同步补 `reload/tests.rs`（`#[cfg(test)] mod tests;` 目录形式，与 `memory_store/tests.rs`、`commands/config/tests.rs` 同一模式）。
- **模型接入栈热重载的 diff 段**（`provider_stack_changed`）：`active` / **`model_group`（模型组 `[[model_group]]`，组 id 注册为池名）** / `routing` / `model_discovery` 任一变化即重建 registry —— 上游已删除固定的 `[anthropic]` / `[openai]` / `[ollama]` 段（读入时迁移成等价模型组），新增模型接入相关配置段时**必须**把对应字段加进该比对列表，否则改配置不触发热重载。
- **后台会话线程表（v1.x 后台持续运行）**：`inner.background`（`Vec<(ThreadId, Arc<AgentThread>)>`，上限 `MAX_BACKGROUND_THREADS`）+ `background_tx`（`zhuye_session_event` 通道）+ `background_running`（forwarder 按 turn 生命周期维护）+ `active_turn_sessions`（降级与二次切回均保留后台活跃标志并防误驱逐）。不变量：跨会话换绑**不得 cancel** 旧线程（会话级令牌 = `Op::Shutdown`，「切走即停」的根因）；**同一 session 不允许两个 live 线程**——原地重建（forced 热重载 / pending error 重试）与超限驱逐仍走 cancel，并在驱逐/`clear_background` 时通过 `background_tx` 补发合成 `ShutdownComplete` 通知前端收起呼吸灯；forced 换绑清空后台表（provider 栈已重建，旧线程攥旧 registry）。`session.rs::route_event` 保持 `pub(crate)` 按 ptr_eq 分流前台/后台；`submit.rs` 的 per-turn forwarder 带提交时 bound sid（流式 delta 只走 per-turn 通道，降级后的 turn 靠它路由到后台通道）。
- **rebind 代数信号**：`inner.rebind_generation`（watch）在每次成功换绑时自增；`submit` 里挂在插件挂载等待上的提交据此快速失败（旧实现靠 cancel 旧线程间接解挂，后台化后线程不再被取消）。
- **一个线程一个 forwarder**：`AgentThread::subscribe_session()` 是**追加订阅者**语义（每次调用新建一条 mpsc 通道挂进 `session_subs`），同一线程挂两个 forwarder 会让每条事件被**双发**到前台通道（delta 文本翻倍）。线程的会话 id 终身不变，其 forwarder 自首次绑定起一直存活 —— promote（bind 回后台会话）**不得**再起 forwarder（`rebind.rs` 的 `promoted` 标记）。`inner.forwarder_count` 供回归断言（`rebind/tests.rs::promote_does_not_start_second_forwarder`）。
- **沙箱配置进线程快照（workspace-write）**：`thread_factory.rs` 主线程与侧通道线程都带 `with_sandbox_writable`（`[sandbox].writable_dirs` ∪ GUI 附加目录）与 `with_sandbox_network`（`[sandbox].allow_network`，此前只写盘不被消费）。配置在 bind 时快照 → `[sandbox]` 段变更经 `reload.rs` 强制重绑对当前会话生效（`os_level` 例外：submit 每轮盖章，无需重绑）。**确认启用或以「完全访问（`ApprovalPolicy::FullAccess`）」提交时**，`services::connect::ensure_full_access_network` 会放行 `[sandbox].allow_network = true` 并热重绑当前会话线程以解除 `local_only` 出站拦截；OS 文件写边界（`os_level` 与 `.git`/`.agents`/`.aws` 保护）与 `PlanModeGate` 的 `.zhuye/plan` 白名单约束仍继续生效。

- 恢复历史会话时，仅为新建线程注入未结清工具执行记录；后台线程 promote 不重复注入。治理配置变更需重绑线程。

## 禁止事项

- 不要在异步运行时就绪前调用 `install_agent_thread` —— `new_empty()` 同步初始化、`install_agent_thread()` 在 `HostRuntime::boot` 的异步上下文里安装（见 [../../../docs/architecture.md](../../../docs/architecture.md) §6）。
- 不要绕过 `MinimalAgent` 顶壳把 `MinimalAgentInner` 内部字段直接暴露给 `zhuye-gpui`。
- 新增子模块必须同步更新本篇导航表与 `state.rs` 的 `mod` 布线，两处缺一即导航失真。
- 不要在本目录复制 `crate::domain` 或上游 crate 已有的领域实现——先过 `domain` 篇的收敛判定。

## 注意事项

- `agent.rs`、`thread_factory.rs` 逼近 500 行生产文件预算，新增代码优先拆子模块（全部 `.rs` ≤ 500 行；`plugins/`、`quota/`、`reload/` 已拆目录）。
- `shell_sessions.rs`（本目录之外的同名顶层文件）仅剩类型锚点，实现已收编上游 `zhuye_shell`——别往里回填逻辑。

## 深入阅读

- 根 [AGENTS.md](../../../AGENTS.md) — 架构「关键不变量」
- [../../AGENTS.md](../../AGENTS.md) — `zhuye-desktop-host` 层篇
- [../domain/AGENTS.md](../domain/AGENTS.md) — 领域服务子域与收敛判定
- [../../../docs/architecture.md](../../../docs/architecture.md) — 系统架构
