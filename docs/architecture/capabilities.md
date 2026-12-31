# 核心能力 → 桌面端覆盖矩阵

<p align="center">
  <b>中文</b> · <a href="capabilities.en.md">English</a>
</p>

> 本文档是烛夜 ZhuYe 桌面端与烛夜 agent 引擎（`zhuye-agent/` submodule）之间的**能力对照矩阵**，回答两个问题：
> 1. 引擎提供了哪些能力，桌面端是否已接入、在 UI 中可用？
> 2. 哪些能力未接入或有意不接，原因与当前落点是什么？
>
> 审计范围：`zhuye-agent/crates/**`（42 个只读上游 crate，独立插件已迁出至 `Asketisch/ZhuYe-Plugins`）对照 `crates/desktop-host/src/**`（纯 Rust 宿主协调层）+ `crates/gpui/src/**`（纯 Rust GPUI 原生前端）+ `crates/browser-{ipc,host}/`（浏览器 IPC 与 CEF OSR Sidecar）。

> 最近审计：submodule `00b2fa3`（指针 `00b2fa39`，分支 `fix/agent-exec-health`，上游 `zhuye v0.1.36` 基础上修复执行健康度问题：收窄 `minimax-m*` 静态窗口表并新增 `is_context_overflow_error` / `is_context_overflow_or_likely_2013` 与 `model_call` 400 超限有界强制压缩重试；`list_model_io_files` 剔除 `.N` 轮转分片聚合去重、`read_session_model_io` 合并分片、`MAX_ROTATED_FILES` 提至 10；`ask_user_question` 超时语义澄清与 ExitPlanMode 清理过期挂起问答；`ToolCallEndEvent` 新增可选 `tool_name`（Protocol v0 additive）及 `ActivityEvent` 补 `call_id`/`tool_name` 成对关联，并同步双 SDK 与 `protocol_shape.json`；`dispatch_ready_async` 无活跃回合批准 Plan 自动派发实施回合、`ExitPlanMode` 按会话目录隔离正文优先级；`JsonlRolloutWriter` 补齐 `pending_interactions` 持久化与 `Op::PlanApproval` 未命中显式报错）。上一审计 `d9c94cb`。**协议面保持 `Op` 46 / `EventMsg` 76（与 `crates/gpui/src/stores/reducer.rs` 穷尽匹配及 `tests/contracts/` 三方奇偶一致）、上游 crate 清单保持 42 crate、`[workspace.dependencies]` 89 键且 `manifest-parity` 门禁通过**。

## 阅读约定

| 记号 | 含义 |
|---|---|
| ✅ | 已接线：宿主机服务 / 引擎装配存在，且 GPUI 前端有完整消费面 |
| 🟡 | 部分接线：宿主机与状态层已接入或自动生效，缺专属交互配置面或实机验收待补 |
| ❌ | 未接线：基座有能力，桌面端未接 |
| ⛔ | 有意不接：本质为 CLI / SDK / 服务端专用能力 |

---

## 1. 能力总览（42 上游 Crate 全覆盖对照）

| 能力族 | 核心 crate | 关键 API / 机制 | 桌面端状态 |
|---|---|---|---|
| 协议 `Op` / `EventMsg` | `protocol`（`zhuye-protocol`） | `Op`（46 变体含 `QueryPlugins` 与 7 项插件控制面 Op）/ `EventMsg`（76 变体含 `PluginsConfigured` / `PluginState` / `WorkspaceChanges`）/ `PluginUiSlot`（8 类）/ `ReviewDecision::ApproveEdited` | 🟡 `Op` 经 `crates/desktop-host/src/services/`（含 `services::plugins::control_plane`）接入宿主机与 UI（46 = Rust `Op` = `ops.json` 三方奇偶）；76 个 `EventMsg` 由 `crates/gpui/src/stores/reducer.rs` 穷尽匹配（无 `_ =>`）并与 `tests/contracts/events.json` 三方奇偶；8 类 `PluginUiSlot` 与 `[plugins.wasm]` 安全策略已接入 GPUI；审批支持 JSON 参数修订提交（`TakeoversView`） |
| 线程运行时 | `core`（`zhuye-core`） | `AgentThread` / `AgentConfig` / `StateGraph` / `SessionLedger` / `PromptPrefixCache` | ✅ `MinimalAgent` 二段构造 + `HostRuntime` 120Hz 批交付与控制流 0ms 直通；切走保活进 `BackgroundSessions`、切回 `promote` 复用或 `SessionLedger` 单源水合；固定每会话 `ApprovalPolicy` 与 `/goal`、后台唤醒继承一致 |
| 会话级装配 | `session`（`zhuye-session`） | `bootstrap_m4` / `apply_zhuye_config` / `default_runtime_plugins` / `start_queue_driver` | ✅ 桌面 `state/{session_deps,thread_factory,exec_tools}.rs` 直连单源装配（`memory`/`preference`/`cron`/`queue` 接线与 `GoalModePlugin`/`PlanModePlugin`/`SmartPromptPlugin` 托管） |
| LLM / Provider | `llm`（`zhuye-llm`） | `ModelRegistry` / `CredentialAuthResolver` / `ProviderCircuitRegistry` / `models_dev` / `pricing_table` / `CursorClient` | ✅ 模型组 `[[model_group]]` 18 品牌家族预设与 OAuth/PKCE/Device Flow；4 维能力（窗口/输出/视觉/思考）目录补缺与发送前视觉门；`RateCard` 直读公开费率表；熔断诊断与手动复位；`quota-state.json` 跨重启恢复 |
| 计价与费率 | `llm::providers` | `pricing_table` / `rate_cards` | ✅ `services::telemetry::model_rate_cards` 直读核心公开费率表，驱动 Usage 费率卡与费用归因 |
| 可靠性与治理（v1.x） | `core` / `llm` / `tools` | 流锚点恢复 / `InputDisposition` / `cache_warming` / `ResultBudget`（`emit_locator`）/ `LoopGuard` / `rapid-refill` 熔断 / `TaskBudget` | 🟡 引擎内部治理机制全部生效；`stream_recovery_started` 触发显著 Toast，`spill-locator`（`list_session_spills`）进入 Inspector 工件卡片；`cache_warming` / 其余流恢复诊断事件类型已接并显式归约，无独立设置开关面板 |
| Autopilot / Cron | `stream`（`zhuye-stream`） | `CronScheduler` / `Autopilot` / `QueueScheduler` | ✅ 桌面维护 agent 级单例调度器（跨会话重绑保留 jobs）与后台到期执行驱动；`AutomationPageView` 提供 Tasks/Teams、Squad、Schedule、Autopilot、Discussion、Pipeline 全管理面 |
| 侧通道（`/btw` / 并发旁路） | `core::side_channel` | `SideChannelDriver` / `SideChannelRegistry` / `Op::{Start,Cancel,Query}SideChannels` | ✅ 原生引擎执行（`state/construct/session_deps.rs::build_side_channel_driver` 继承 approvals/sanitizer/telemetry）+ `state/orchestration/side_channel_forwarder.rs` 终态补发 + `SideChannelPanelView` 三标签页（侧通道 / `/btw` / `Arena`） |
| 媒体 / Computer Use | 桌面自有实现（`xcap` / `enigo`） | `domain::media` / `media_backend` / `services::telemetry` | ✅ 截屏、图像处理与键鼠动作执行接入 `Telemetry` → `MediaTab`（上游 `computer-use` 为独立插件包抽象，桌面按 GUI 需求原生直连并提供官方插件下载） |
| 权限 | `permissions`（`zhuye-permissions`） | 三层权限 store（`config > project > user`）/ `HeuristicYoloClassifier` / `resource_glob` | ✅ `state/governance/permissions.rs` 按 CLI 同构挂载（规则集不完整 fail-closed）；`PermissionsPageView` 支持 `tool_glob` + `resource_glob` 增删与「始终允许」写入 `permissions.toml` |
| 配置与热重载 | `config`（`zhuye-config`） | `ZhuyeConfig` / `ConfigWatcher` / `ConfigDiff` / `paths` / `[context_windows]` / `[sanitize]` | 🟡 结构化表单与原始 TOML 编辑器覆盖核心配置段、`ConfigInfo` 健康检查与 `zhuye_config::paths` 单源路径；热重载差异走上游 `ZhuyeConfig::diff`（构造期快照段变更触发线程重绑与空闲暖后台清理，`[goal].max_turns` 就地重挂，`[token_budget]`/`[cache_warming]` 前后台同步，`mcp`/`lsp` 增量重载）；部分冷门/预留扩展段保留在原始 TOML 中编辑 |
| 思考强度 | `llm::reasoning_effort` | `low \| medium \| high \| xhigh \| max \| ultra` 按模型族钳制 + `models.dev` 投票 | ✅ Composer 内联分段与 `ModelsPageView` 共用 `services::effort::effort_capability`，只展示可用档位并实时生效 |
| 模型清单发现 | `config::model_discovery` / `llm::model_catalog` | `model = "free"` / `FreeModelRules` / `[model_discovery].tos_avoid` | ✅ 动态解析真实模型 ID，模型选择器标注 `免费` / `tos_sensitive` 合规标识，设置页提供 `tos_avoid` 开关；`endpoint = "openai"` 支持免 Key 拉取清单 |
| MCP 与 PKCE OAuth | `mcp`（`zhuye-mcp`） | `McpConnectionManager` / `McpRegistry` / `ToolSource::Mcp` / RFC 9728・8414 PKCE S256 | ✅ `McpPageView` 支持增删、精选目录、资源与 Prompt 浏览、插件自带 MCP 串行对账（`new_plugin_mcp_manager`）、OAuth 2.1 + PKCE 浏览器授权（`services::mcp_oauth`），以及 `ui/conversation/takeover/takeover_elicitation.rs` 全 schema 表单/URL 面板（300s TTL 兜底） |
| LSP | `lsp`（`zhuye-lsp`） | `LspConnectionManager` / `DiagnosticRegistry` | ✅ `FilesPageView` 集成启停（受 `PluginProfile::Pure` 白名单约束）、预热与 Problems 诊断面板；`lsp` 工具走 `register_runtime_tool` 权限下限 |
| 工具注册表与核心工具 | `tools`（`zhuye-tools`） | 25 核心内置工具（22 无条件 + 3 门控）/ `FloorEnforcingTool` / `WorktreeCoordinator` / `checkpoint` | ✅ 与上游共用核心注册清单；外部工具（MCP / LSP / 笔记 / 子代理）统一走权限 floor 与定义扫描；`RiskLevel::High` 强制人工审批；`PlanModePlugin`（`EnterPlanMode`/`ExitPlanMode`/`PlanWrite`）受插件开关控制 |
| 注入防护与脱敏 | `sanitize`（`zhuye-sanitize`）+ `secrets`（`zhuye-secrets`） | `PromptGuard` / `GuardStats` / `Sanitizer` / `privacy-masking` / `secret://<key>` URI | ✅ `PromptGuard` 默认开启并在工具行展示 🛡 审查徽标；`Sanitizer` 与 `privacy-masking` 双向脱敏读 `[sanitize]` / `[plugins.config.privacy-masking]`；`zhuye-secrets` AES-256-GCM 密库承载全部 OAuth 令牌与 `secret://` 凭据解析 |
| 审计日志 | `audit`（`zhuye-audit`） | `open_session_audit_log` + 权限/审批/沙箱不可绕过记录 | ✅ 经 `zhuye_session` 装配接入会话级审计流，并联动 `zhuye_telemetry::activity` |
| Hooks | `hooks`（`zhuye-hooks`） | `HookEngine`（16 类事件 / 13 变体决策含 `TurnSettled`） | ✅ `HooksPageView` 展示注册钩子、启停与事件决策说明；`PluginHookForwarder` 转发模型生命周期与 `TurnSettled` 钩子 |
| Skills 与市场 | `skills`（`zhuye-skills`）+ `skill-curator` | `default_skill_dirs` / `skills.sh` sitemap 搜索 / GitHub tarball 整目录安装 / 候选隔离区 | ✅ `MarketplacePageView` 的 Skills 页签与候选审批队列（`.zhuye/skills-candidates/`），支持多路镜像加速与供应链扫描；`Op::RescanExtensions` 热重扫技能 |
| 记忆与偏好 | `memory`（`zhuye-memory`）+ `notes`（`zhuye-notes`） | `MemoryStore` / `Consolidator` / `memory`・`preference` 工具 / `FileBackedNoteStore` | ✅ `MemoryPageView` 支持记忆 CRUD、段落预算查看、记忆溯源热度（`source_session`/`read_count`）、只读会话笔记，以及「偏好」页签（accept / reject / forget，与 CLI 共享 `preferences.json`）；后台每 300s 定期巩固记忆 |
| 恢复 | `recovery`（`zhuye-recovery`） | `SubagentRegistry` / `ActiveFileRecovery` | ✅ `services::runtime_status::recovery_state` 暴露已完成子代理调用快照；活跃文件在压缩后由引擎自动读回 |
| 提示词库 | `prompt`（`zhuye-prompt`）+ `smart-prompt` | 11 厂商层 + 工具×模型两级目录（36 变体）/ `PromptSelection` / `SmartPromptOpHandler` | ✅ Composer 底部双栏级联 `PromptPicker`、设置页全高「内置提示词」两栏预览（含 `tool.*` 工具说明切换）、切换会话按 rollout 恢复且自动跟随模型切模重算 |
| 压缩 | `compact`（`zhuye-compact`） | 逐级 escalation / `compact_main_prefix_slot` | ✅ Inspector 上下文检查器（3D 硅晶核心沙盘 + 400 格华夫矩阵 + 逐次压缩明细），摘要调用复用主对话 prompt cache |
| Rollout 与会话 | `rollout`（`zhuye-rollout`） | JSONL 持久化 / `replay` / `fork_with_history` / `session_stats` / `to_markdown` | ✅ 全树时间序回放、O(1) 标题扫描、跨切片回退对账、AI 标题生成、归档搬移、Markdown/JSONL 导出、跨会话全文检索与外部会话导入（`domain::session_import`） |
| Telemetry | `telemetry`（`zhuye-telemetry`） | `model-io` / `span` 日志 / `activity` / `PluginUiHints` | ✅ `TracePageView`（已接入 Settings 行为页与命令面板快捷直达）展示 `model-io`、Span 父子树与 `Plugins` 提示页签；`UsagePageView` 展示 KPI、趋势图、环形占比、热力图与费率卡；`ActivityTab` 展示审计事件 |
| 子代理与编排 | `subagent` / `agent-def` / `task` / `discussion` / `pipeline` / `goal` | 异步派发 / 续派 / `ApprovalContext` 共享 / `GoalModePlugin` / DAG / 讨论 | ✅ 全部五大编排原语接线完成：工作区胶囊与底栏子代理计数、父子共享审批与来源徽章、同步 900s/异步挂起激活、`ActiveAgent` 切换、`TodoWrite` 清单、`AutomationPageView` 全流程与 `GoalsPageView` |
| 插件生态与 WASM | `plugin` / `wasm` / `ZhuYe-Plugins` | 24 项内置门控插件（含 `notes-recall`）/ `PluginProfile::{Standard, Pure}` / `plugins-index.json` 动态市场 / 构建期 `builtin-plugins.toml` / 插件按需显隐 UI / WASM | ✅ Marketplace 提供 `Standard`/`Pure` 预设切换卡与实时能力摘要、运行时动态拉取 `Asketisch/ZhuYe-Plugins` 目录并支持多目标校验下载（含通用 `[user_config]` 表单管理的 `code-search`）与端侧 `LFM2.5-350M-GGUF` 模型绑定、支持 `plugins/builtin-plugins.toml` + `scripts/fetch-builtin-plugins.sh` 构建期随包预置及首次启动幂等种子化；Settings 左栏与命令面板按 `is_plugin_active` 动态显隐插件入口；支持本地归档/目录导入、GitHub Topic 市场发现与动态 `[plugins.config]` 表单 |
| 沙箱 | `sandbox`（`zhuye-sandbox`） | Seatbelt / Landlock + seccomp / `network_allowlist` / `strict_network` / `protect_git` | ✅ `SandboxPageView`（已接入 Settings 行为页与命令面板直达）与设置行为页完整控制：`os_level` 每轮盖章、出站域名白名单与严格模式、`.git` 写保护三态开关、`UntrustedGate` 门控状态如实展示及可操作 Toast 引导 |
| BM25 | `bm25`（`zhuye-bm25`） | `rank_lines` / `tokenize` | ✅ `services::search`（`rank=bm25`）与工作区检索界面使用与引擎 `grep` 同口径的相关性排序 |
| AST | `ast`（`zhuye-ast`，`lang-all`） | Tree-sitter 24 种语言网格 | ✅ 开启 `lang-all`，`services::runtime_status::list_ast_languages` 暴露并在设置「行为」页展示；AST 符号搜索/重构工具当前由引擎内置 `ast` 工具承载 |
| 受控浏览器（F39） | `desktop-host::browser_backend`（+ 内联 `chrome`）+ `browser-{ipc,host}` | `BrowserActuator` / `CefSidecarEngine` + `ExternalCdpEngine` / 13 原生 `browser_*` 工具 + `browser_playwright` | ✅ 底栏「浏览器」多标签面板与 Chat/Agents 实时预览卡同源共控：安装包默认内置 CEF OSR Sidecar，macOS `'420f'` `IOSurface` Metal 零拷贝收帧与 120Hz 事件驱动泵 + 跨平台 SHM 三缓冲 / `DynamicTexture` 回退（支持超 4K 动态代际扩容、内部 CDP ID 过滤与 `ImeBoundsChanged` 输入法光标同步）、`USER_TAKEOVER`/`USER_STOP`、`Parked` 保活、Extension Center 内置只读状态展示与 `@playwright/cli` 协同 |
| KMS 知识库 | `desktop-host::domain::kms` | 多 wiki / 页面读写 / grep 检索 / `dream` 洞见固化 | ✅ `KmsPanelView` 仅在 `kms` 插件已安装且启用时在设置导航显隐并挂载，提供完整 Wiki 创建/编辑/搜索与 Dream 洞见生成（独立 `kms` 插件包继续由 `ZhuYe-Plugins` 分发） |
| 文件原语 | `fs` / `git`（`zhuye-fs` / `zhuye-git`） | 原子写 / worktree / checkpoint | ✅ 引擎内自动生效；桌面自有文件使用 `persistence.rs` 统一 `SymlinkPolicy` 原子写，Git 面板与 Worktree 管理覆盖分支/暂存/提交/PR/Worktree 全流程 |
| SSH 与 Tailscale 远程协同 | `remote-connect`（`remote-ipc` + `remote-host` / `zhuye-remote-host` Sidecar） | 默认洁净安装零监听端口、零自启探测；通过 Extension Center / CLI 按需经 `gh-proxy.com` 下载（+ `SHA256SUMS.txt`）或本地构建启用，整合 `gh-proxy` 本机/远端 CLI 引导（锁定 submodule 版本）、`ZHUYE_ASKPASS_SELF` / `known_hosts` / `[[model_group]]` 同步 / `--resume`、Tailscale CLI+WHOIS 鉴权、手动 IP 探测（含多候选直连）与 P2P 共享工作区 | ✅ 已实现独立可扩展 Sidecar 形态（见 [../plans/ssh-remote.md](../plans/ssh-remote.md) 与 [../plans/remote-daemon.md](../plans/remote-daemon.md)）：支持 `remote-connect` 一键安装/启用/卸载、经 `gh-proxy` 下载运行本机及远端锁定版 CLI、SSH 版本不匹配自动升级与 `DesktopRelayFirst` 中继，以及同 Tailscale 账号桌面端发现/手动 IP 补连并加载彼此工作区文件/Search/Git/PTY/托管会话；待补充物理双机 `Windows -> Linux` 现场验收 |

---

## 2. 有意不接线（⛔）

| 能力 | 原因 |
|---|---|
| `exec::serve` stdin JSONL 循环 | 服务端模式；桌面端是宿主运行时而非无头协议客户端 |
| `Op::RegisterTools` / `Op::ToolExecutionResponse` / `EventMsg::ToolExecutionRequest` | 远程工具反向协议仅用于 Python/TS SDK 或 `zhuye serve` 外部客户端 |
| `cli` / `py`（PyO3 绑定） | 独立命令行入口与 Python 扩展模块，无桌面 GUI 类比 |
| `stream::{postgres_session, sse_redis}` | 多租户远端服务端会话存储，非单机桌面定位 |
| `eval`（`zhuye-eval`） / `core::eval` | 离线质量评测套件与测试 harness，非桌面交互能力 |
| `integration::WebhookNotifier` | 上游占位扩展，无桌面配置界面 |
| `services::shell::list_shell_sessions` 独立 UI | 终端多标签页签视图自身持有活动 PTY 会话列表，无需另行轮询后端注册表 |

---

## 3. 演进与关键架构闭合台账

历史各轮详细代码提交流水见 [../development/changelog.md](../development/changelog.md)。下表汇总对桌面端架构影响最深的里程碑式闭合：

| 里程碑 / 子模块范围 | 核心闭合项 | 关键落点 |
|---|---|---|
| **纯 Rust GPUI 重构与自研 Crate 去前缀**（`fa0b26c1`） | 用基于 `gpui-kit`（`gpui-fast`）的原生界面彻底取代历史 Tauri + React 栈，并去除 `crates/` 目录与包名 `zhuye-` 前缀 | `crates/{desktop-host,gpui,browser-ipc,browser-host}/` |
| **浏览器共控 v2 与内置 CEF OSR 一体化打包**（`e10ad34`） | `BrowserActuator` + `CefSidecarEngine`（macOS `'420f'` `IOSurface` 零拷贝 + 120Hz 渲染泵 + SHM/`DynamicTexture`）+ 13 原生 `browser_*` 工具 + `@playwright/cli`；全 5 平台主安装包直接内置 `--features cef-osr` 与 CEF 158 运行时 | `crates/desktop-host/src/browser_backend/`、`crates/browser-{ipc,host}/`、`scripts/stage-cef-bundle.sh`、`.github/workflows/release.yml` |
| **原生 Windows ARM64 与插件独立分发仓**（`14b77ac`..`2531a2b`） | 对接独立 `ZhuYe-Plugins` 发布目录、全平台多架构 `bin/<triple>/` 探测、原生 `windows-11-arm` 流水线与 5 大发布目标矩阵；新增 `docs-gate.yml` 常驻静态门禁 | `services/plugins/upstream_catalog.rs`、`scripts/fetch-builtin-plugins.sh`、`.github/workflows/docs-gate.yml` |
| **`v0.1.24` 核心插件化与 `PluginProfile`**（`2b723bc`） | 接入 `Op::QueryPlugins`（30）与 `EventMsg::{PluginsConfigured, PluginState}`（66）、24 项内置插件、`Standard`/`Pure` 预设切换及作用域热重载 | `stores/reducer.rs`、`services/plugins/bundled*.rs`、`ui/knowledge/extensions/plugin_profile_card.rs` |
| **`code-search` 通用化退场与插件驱动 UI 显隐**（解耦收口） | 移除桌面端专属 `code_search*` 状态探测与 `CodeSearchCard`（全由通用官方市场卡片 + `[user_config.*]` 表单承载）；新增 `services::plugins::visibility` 与 `ShellUiStore.active_plugins` 同步链路，按插件安装启用态动态显隐 Settings（`kms` / `remote`）与 CommandPalette 入口 | `services/plugins/visibility.rs`、`stores/shell_ui.rs`、`ui/settings/{nav_sidebar,view}.rs`、`ui/harness/{palette,palette_catalog}.rs` |
| **安全护栏、PKCE OAuth 与 20+ 内置插件**（`ef1cf7e`） | 接入 `ApproveEdited`、`[sandbox].network_allowlist`/`strict_network`、`protect_git` 三态、HTTP MCP OAuth PKCE、`zhuye-audit`、`Arena` + `/btw`、候选技能审批流 | `services/{mcp_oauth,connect/sandbox}.rs`、`ui/connect/{arena_panel,sandbox_page}.rs` |
| **网页登录授权、密库引用与多模型族**（`f2ef87b`） | 18 品牌家族聚合、`secret://<key>` AES-256-GCM 密库引用、`CredentialAuthResolver` 与 13 家配额/余额查询 | `services/auth/`、`services/models/`、`ui/settings/groups_*.rs` |
| **`zhuye-session` 单源装配与会话可靠性**（`611b20c`..`2ab9ff2`） | `SessionLedger` 单源水合、`zhuye_session` 会话装配单源、`BackgroundSessions` 后台持续运行、固定每会话 `ApprovalPolicy`、Goal 有效用量与无进度熔断 | `state/{session_deps,thread_factory,exec_tools,session_coordinator}.rs` |

---

## 4. 维护约定

1. 升级 `zhuye-agent` submodule 后，须按 [../development/submodule-sync.md](../development/submodule-sync.md) 与 [../../SUBMODULE.md](../../SUBMODULE.md) 核对新增 `Op` / `EventMsg`、crate 清单、`zhuye-session` 装配项与热重载配置段，并更新本文件顶部的 `> 最近审计：submodule \`<sha>\`` 锚行（由 [../../tests/static/run.sh](../../tests/static/run.sh) 强校验）。
2. 表中状态判定严格要求「宿主机实现」与「GPUI 界面消费」同时闭环方可标为 ✅；仅有底层能力而无前端配置或展示面时诚实标为 🟡。
3. 协议面奇偶变更须同步更新 [protocol-bridge.md](protocol-bridge.md)、`tests/contracts/{events,ops}.json` 与 `crates/gpui/src/stores/reducer.rs`。
