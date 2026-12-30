# 协议上游升级与 Roadmap

<p align="center">
  <b>中文</b> · <a href="protocol-upstream.en.md">English</a>
</p>

> **口径说明**：本文档记录 `zhuye-agent` submodule（`zhuye-protocol` / `zhuye-core` / `zhuye-tools` / `zhuye-llm`）引入桌面端的**协议可靠性三支柱、治理能力、智能切换与后续演进路线**。桌面端坚持纯 Rust 路线——「类型安全宿主 API + 原始事件直通 `EventMsg` + rollout 重放 + 序号断档检测」，不引入外部多层 RPC 网关。

## 1. 已落地（第一批：可靠性三支柱）

### 支柱一：Gate 真相上收引擎

| 能力 | 引擎与桌面实现 |
|---|---|
| 挂起态权威 | `zhuye-tools` `ApprovalGate` waiter 之外并排维护 `PendingRegistry` 快照行（父子代理共享） |
| 宿主机查询 | `AgentThread::pending_interactions()` 经 `crates/desktop-host/src/services/sessions/bind.rs` 通过 `BindOut.pending_gates` 送达 GPUI |
| 重建与统一归约 | `PendingInteraction.payload` 与对应 `EventMsg` 变体字段同构；GPUI `crates/gpui/src/stores/pending_gates.rs`（`gates_to_synthetic_events`、`filter_stale_plan_request_gates`）与 `AgentStore::apply_pending_gates` 将快照转为合成事件走同一 `reduce_event`（按 `request_id` 去重） |
| 了结广播 | `EventMsg::InteractionResolved` 在应答、TTL 过期、取消、中断或通道关闭时广播，前端无条件清理挂起交互态 |
| 审计与 TTL | `RolloutRecord::{InteractionRequest, InteractionResolution}` 落盘但不参与 resume 幽灵重放；TTL 清扫先摘注册表再投递 Deny 并广播 `InteractionResolved(Expired)` |

### 支柱二：事件序号与缺口检测

- **序号分配**：`Event.seq`（`#[serde(default)]`）由引擎 `submission_loop` 会话扇出出口统一递增赋值；per-turn 专属流不参与 `seq` 单调判定。
- **GPUI 断档收敛**：`crates/gpui/src/stores/event_gap.rs`（`HostEventGap` 通道，独立于 `EventMsg`）与 `AgentStore` 检测前景序号跳跃或广播 `Lagged(n)`，分别触发当前会话增量/回放重对齐与后台会话摘要投影刷新。

### 支柱三：上下文组成分解

- **事件与计量**：`EventMsg::ContextComposition` 输出 `system_prompt / memory / skills / tool_schemas / mcp_tools / messages` 六类估算组成，在 `model_call` 组装请求后生成且指纹未变化时不重复推送。
- **GPUI 消费**：`crates/gpui/src/ui/harness/inspector/inspector_ctx*.rs`（`render_inspector_context_card`、Waffle 构成图与 `SiliconDieView` 3D 硅片可视分解）消费组成指标并叠合回合消息明细展示。

## 2. 已落地（第二批：v1.x 可靠性与治理能力）

- **流锚点恢复事件化**：`stream_recovery_started / anchor_selected / tail_discarded / retry_started` 四变体，从安全锚点续流并持久化 `RolloutRecord::StreamRecoveryDiscarded`；GPUI 对 `stream_recovery_started` 提示显性 Toast，其余作为显式状态分支记录与归约。
- **协议上限**：`MAX_STEER_INPUT_BYTES` 限制 `Op::Steer` 单次注入负载，超限返回 `steer_input_too_large` 错误。
- **治理与缓存事件**：`cache_warming`、上下文前缀快照（`RolloutRecord::PromptSnapshot`）、`InputDisposition` 输入守恒账本、`ResultBudget`（`emit_locator` 大工具输出落盘索引）、`LoopGuard` 与 `rapid-refill` 熔断已在引擎与宿主机协同生效；对应能力条目见 [../architecture/capabilities.md](../architecture/capabilities.md)，线格式见 [../architecture/protocol-bridge.md](../architecture/protocol-bridge.md) §3.14。

## 3. 已落地（第三批：智能切换与认证增强）

- **错误体耗尽分类**：`zhuye-llm` 识别多供应商配额/余额耗尽响应并归类为 `RetryAction::QuotaExhausted` 与 `quota_exhausted` 结果码。
- **钱包与配额集成**：多供应商钱包/套餐配额源与 `QuotaSnapshot` 在宿主 `services::quota` 聚合，并在设置与模型面板直观呈现余额与冷却倒计时。
- **智能切换插件**：门控内置插件 `smart-switch` 默认开启，配合 `[[model_group]]` 与 `RoutingEventKind::group_drained` 协同切换与提前冷却恢复。
- **上游同步与补丁收口**：桌面在 `zhuye-agent` 遵循 [../development/submodule-sync.md](../development/submodule-sync.md) 与 [../../SUBMODULE.md](../../SUBMODULE.md) 流程；原在 `desktop-patches` 暂持的可靠性与体验修复补丁（`zhuye-rollout` 全分片无损保留、`GoalController::from_state` / `GoalModePlugin::with_initial_state` 状态恢复、`FullAccess` git push 凭据环境及 `AgentThread::has_active_turns`）已完成审计修复并正式合入上游 `main`（`190fef4`），`desktop-patches` 分支曾删除归零；当前因 MCP 工具名规整补丁 `aa4bbdc7`（待向上游提 PR）临时重建 `desktop-patches` 分支，后续 `git submodule update --remote` 前需先 rebase。

## 4. 后续 Roadmap 与上游对齐状态

当前 `zhuye-protocol` 已演进至 **`Op` 46 变体 / `EventMsg` 76 变体**（上游提交 `507ee71b`）。

已在上游落地且桌面端已接线的能力：
- **Hook 执行生命周期事件**：`hook_started / hook_finished`（GPUI `reducer.rs` 已消费并输出结构化诊断日志）。
- **模型生成会话标题与 Rename `Op`**：`Op::RenameSession` / `EventMsg::SessionTitleUpdated`（GPUI 已触发侧栏刷新；宿主机侧车重命名后续逐步切换至 `Op::RenameSession`）。
- **Steer 队列可观测事件**：`steer_queued / steer_drained`（GPUI 已消费）。
- **显式数值 `PROTOCOL_VERSION` 握手常量**：`zhuye_protocol::PROTOCOL_VERSION = 1`（`SessionConfigured.protocol_version` 已提供，待宿主与远端桥接显式校验）。
- **回合边界分叉**：`Op::ForkAtTurn` / `EventMsg::SessionForked`（GPUI 已触发刷新并弹出提示）。

仍待推进事项：
1. **跨进程 Gate 复活应答**：为持久化 `InteractionRequest` 补足进程重启后的等待者恢复语义，而非重启即失活。
2. **Rust 端未知 `EventMsg` 变体容错**：在强类型反序列化之外增加向前兼容的未知变体兜底，确保旧客户端面对新事件不整体解析失败。
3. **宿主 `Op` 收敛与版本校验**：活跃会话重命名/分叉切换至 `Op::RenameSession` / `Op::ForkAtTurn`，并在宿主与 `remote-host` 握手期校验 `PROTOCOL_VERSION`。
4. **MCP 工具名规整补丁回传上游**：桌面 `desktop-patches` `aa4bbdc7`（将 MCP 工具全名规整为 `^[A-Za-z0-9_-]{1,64}$`，修复严格 Anthropic 兼容端点对插件 `plugin:<id>:<server>` 工具名含 `:`/`@` 的 400 拒收）待向上游 `ZhuYe` 提交 PR 并回收本地分叉。

## 5. 明确不采纳路线

- **重型服务端投影网关**：继续坚持纯 Rust 进程内直推 + `Event.seq` 校验 + rollout 重放方案，不额外引入状态镜像同步网关层。
- **服务端倒计时自动决策**：延续Fail-Closed TTL 清扫 + `InteractionResolved` 广播方案，确保不悬挂即可，不在引擎内耦合 UI 倒计时状态机。
