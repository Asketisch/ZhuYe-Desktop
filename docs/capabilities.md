# 核心能力 → GUI 覆盖矩阵

> 本文档是烛夜 ZhuYe（GUI）与烛夜 agent 基座（submodule，上游更名 ZhuYe）之间的
> **能力对照表**。它回答两个问题：
> 1. 基座提供了哪些能力，GUI 是否能用、能看到？
> 2. 还没接的能力有哪些、为什么、后续怎么接？
>
> 审计范围：`zhuye-agent/crates/**`（submodule 只读镜像）对照
> `crates/desktop-host/src/**`（宿主机协调层）+ `crates/gpui/src/**`（纯 Rust GPUI 原生前端）+ `crates/browser-{ipc,host}/`（浏览器扩展 IPC 与 Sidecar）。
> 历史各轮审计流水见文末「[历史审计记录](#历史审计记录)」。

> 最近审计：submodule `b135f56`（上一审计 `2b723bc`）。本批上游仅两笔（`2b723bc2..b135f56b`：`787e404b` + `b135f56b`），**Rust crates、`Cargo.toml` 依赖清单、协议面（`Op` 30 / `EventMsg` 66）与装配面零变化**：移除上游开发/CLI/SDK 文档中的下游 CLI/Desktop 接线章节与交叉链接，并删除下游路径迁移脚本 `scripts/migrate_downstream_paths.py`、其测试及新旧路径对照表；桌面端无引用、零代码适配，见 §3.62。
> 上一轮审计（`2b723bc`）：本批升级上游 `main`（含 `v0.1.24` 收尾与内核精简重构：49 个上游 crate 目录与 `[package].name` 统一去除 `zhuye-` 前缀并保留 `zhuye_*` lib 别名；移除嵌套 `.gitmodules` / `third_party/agent-browser`；协议新增 `Op::QueryPlugins`（`Op` 29→30）与 `EventMsg::{PluginsConfigured, PluginState}`（`EventMsg` 64→66），并将 `GoalState` / `GoalStatus` / `GoalVerdict` 上提 `zhuye-protocol`；内置运行时插件由 20 项扩至 **23 项**（新增 `plan-mode`、`goal-mode`、`smart-prompt`，25 个核心内置工具）；`PluginProfile::{Standard, Pure}` 预设、作用域热重载与提示词快照单源落地并接通 Marketplace `Plugins` 预设开关卡），见 §3.61。
> 上一轮审计（`b8b1289`）：本批升级上游 `main` 至 **Release `v0.1.23`（`cd21df9b..e10ad34e`）**：**Rust crates、`Cargo.toml` 依赖清单（87 键 + 11 clippy allow）、协议面（`Op` 29 / `EventMsg` 64）与 `zhuye-session` 装配面零变化**；上游仅包含版本号 bump（`0.1.21` → `0.1.23`）、PyPI 总下载徽章/SDK 文档更新与 `tests/verification/differential.py` 测试稳健性修复。桌面端同步实现 CEF 浏览器运行时随主版本 `v*` 同步构建发布并自动追踪最新兼容 Release：`.github/workflows/release.yml` 经 `workflow_call` 复用 `browser-runtime.yml` 将全 5 平台 CEF OSR 扩展直接附着至同版 `v*` Release 并刷新 `browser-runtime-latest`（保持 `make_latest: 'false'`，亦保留 `browser-runtime-v*` 作独立热修通道）；客户端移除 `browser-runtime-v0.1.0` 硬编码钉定，按 `browser-runtime-latest` → 同版本 `v<CARGO_PKG_VERSION>` → `releases.atom` / Releases API / `/releases`（覆盖 `v*` 与 `browser-runtime-v*`）选择兼容 `IPC_PROTOCOL_VERSION` 的最新扩展；补齐 Linux `$ORIGIN` rpath / `LD_LIBRARY_PATH`、修复 tar 含空格路径软链截断与 UI 错误状态识别，闭环见 §3.59。
>
> 上一轮审计：submodule `cd21df9`（上一审计 `2531a2b`）。本批升级上游 `main` 至 **`cd21df9b`（`2531a2b7..cd21df9b`：`62ddd352` + `ff706109` + `cd21df9b`）**：**Rust crates、`Cargo.toml` 依赖清单（87 键 + 11 clippy allow）、协议面（`Op` 29 / `EventMsg` 64）与 `zhuye-session` 装配面零变化**；上游三笔均为文档与 CI 流水线治理 —— README 平台矩阵收敛为速查表 + `<details>` 折叠完整矩阵并同步生成脚本（`62ddd352`）、双语 README 顶部接入 14 枚居中徽章行（`ff706109`）、docs-only 推送 `paths-ignore` 跳过 ci/release 重型流水线且五项文档门禁拆分常驻 `docs-gate.yml`（`cd21df9b`）。桌面端同步：两版 README 语言切换区下方接入同款居中徽章行（CI 状态 / license / release 版本 / 平台 / 架构 / MSRV 1.85+ / Python ≥ 3.10 / gpui-fast / 100% Rust / Release 总下载量 / stars，动态端点逐一 curl 验证），并移植上游 `cd21df9b` 的文档门禁拆分模式：新增常驻 `docs-gate.yml` 承载 L1 静态审查（每次 push/PR，不受 paths 过滤），`ci.yml` / `audit.yml` 对 docs-only 推送加 `paths-ignore` 并迁出 `static-audit` job，闭环见 §3.58。
>
> 上一轮审计：submodule `2531a2b`（上一审计 `14b77ac`）。本批升级上游 `main` 至 **`2531a2b7`（`14b77ac3..2531a2b7`）**：**Rust crates、`Cargo.toml` 依赖清单（87 键 + 11 clippy allow）、协议面（`Op` 29 / `EventMsg` 64）与 `zhuye-session` 装配面零变化**；插件与 CI 能力包含上游近期（`f8ad00e6`..`2531a2b7`）插件多架构 `bin/<triple>/` + `${PLUGIN_TARGET}` 解析、彻底删除 `-universal.tar.gz` 与 `has_universal` 转向纯平台化独立分发包、新增 `aarch64-pc-windows-msvc` 目标并迁至原生 `windows-11-arm` runner。桌面端同步补齐 Windows ARM64 原生工具链/CI/发版/扩展侧车自检与 L4/L5 门禁，下线 32 位 `windows-x86`（`i686-pc-windows-msvc`），官方插件服务补齐 `aarch64-pc-windows-msvc`、移除 `-universal` 并切换默认追踪 `latest`（按远端 `SHA256SUMS.txt` 实态判缺），GPUI 增设支持平台矩阵与已装多架构徽标，闭环见 §3.57。
>
> 上一轮审计：submodule `14b77ac`（上一审计 `fa8a6b9`）。本批升级上游 `main` 至 **`14b77ac3`（`fa8a6b94..14b77ac3`：`ae1f0ce0` + `14b77ac3`）**：**Rust crates、`Cargo.toml` 依赖清单（87 键 + 11 clippy allow）、协议面（`Op` 29 / `EventMsg` 64）与 `zhuye-session` 装配面零变化**。上游新增 `plugins/catalog.toml` 插件目录单一事实源（SSOT）、`scripts/sync_plugin_tables.py` 与 `scripts/gen_release_notes.py`（Fail-Closed 下载矩阵 + 单插件 `make_latest: 'false'` 防抢占 `latest` 保护）。桌面宿主机同步引入 `upstream_catalog.rs` 消费 `catalog.toml` 与各 `plugin.toml`（支持热修 `release_tag` 覆写与单包 `*.sha256` 校验回退），并将同一 `make_latest` 防劫持保护与 `gen-desktop-release-notes.py` 下载矩阵机制整理接入桌面主发版（`release.yml`）与扩展侧车发版（`browser-runtime.yml`），闭环见 §3.56。
>
> 上一轮审计：submodule `fa8a6b9`（上一审计 `c5f2d86`）。本批升级上游 `main` 至 **Release `v0.1.21`（`c5f2d865..fa8a6b94`）**：**协议面（`Op` 29 / `EventMsg` 64）与 workspace 依赖清单零新增键**，上游开放官方独立二进制插件发布包（`kms` / `shell` / `git-tools` / `computer-use` / `memory-distill` + `SHA256SUMS.txt`）及 `v0.1.21` 配套特性。① **共享多路镜像加速与断点续传底座**：下沉 GitHub Proxy / HuggingFace 镜像故障转移与三种加速模式（`AutoFailover` / `DirectFirst` / `CustomOnly`）至 `domain::download_mirrors`，抽离共享 HTTP Range `.part` 断点续传、SHA-256 强制校验与防 Zip-Slip/越界符号链接解压引擎至 `services::download`，统一供 CEF 运行时扩展、官方二进制插件、`memory-distill` 端侧 GGUF 模型、`Marketplace` 归档拉取与 `skills.sh` / GitHub 技能安装复用。② **官方 Release 二进制插件与端侧 GGUF 一键下载绑定**：新增 `services::plugins::{release_catalog, release_installer, model_downloader, marketplace_ops}`，支持 `Asketisch/ZhuYe` Release 清单探测与内置静态兜底、按平台 triple 或 `-universal` 归档安装后经 `MarketplaceName::inline()` 落盘并自动启用重载、`LiquidAI/LFM2.5-350M-GGUF` 量化预设下载（`hf-mirror.com` 故障转移 + `GGUF` 魔数校验 + 自动绑定 `memory-distill.model_path` + `LFM Open License v1.0` 合规提示）、本地 `.tar.gz`/`.tgz`/`.zip`/目录导入以及 Marketplace 增删/刷新/GitHub Topic 自动发现；同步修复 `uninstall_plugin` 对 `@inline` 插件 ID 的解析校验。③ **全量接线与历史细节补齐**：开启 `zhuye-ast/lang-all`（24 种语言网格）并于设置「行为」页展示；补齐插件自带 MCP 服务器连接管理器 `new_plugin_mcp_manager`（串行 `ToolRegistry` 对账、`ToolsChanged`/`Elicitation`/`McpToolInvoked` 与 `services::mcp` 合并查询）；对话思考块渲染 `ThinkingDeltaKind::{Summary, Raw}` 徽章、`Permissions` 规则列表与表单暴露 `resource_glob`、`NavController::open_chat_with_prefill` 在 Composer render 消费预填文本、`RemotePageView` 维持按 [docs/plans/ssh-remote.md](plans/ssh-remote.md) 编译但隐藏入口状态，闭环见 §3.55。
>
> 上一轮审计：submodule `c5f2d86`（上一审计 `ef1cf7e`）。本批为上游四笔（`ef1cf7e7..c5f2d865`：`bb489315` / `0bfcc2ec` / `9634954a` / `c5f2d865`）：**协议面（`Op` 29 / `EventMsg` 64）、外部依赖与桌面装配面零变化**。①`zhuye-core` 把插件动态提醒（turn-meter 等）从持久历史改为请求级 `pending_plugin_reminder`，由 `model_call` 在提取真实 last-user 之后追加为尾部 `<system-reminder>`，避免 Stage 2 默认开启 turn-meter 后逐迭代撑爆上下文，并避免提醒占住「最后一条用户输入」；②`zhuye-prompt` 的前缀锚点跳过仅含 `<system-reminder>` 的临时 User 尾注，避免 cache breakpoint 每轮失效；③`privacy-masking` 的 `safe_markers` 改为精确字面量、`scheme://marker` 与 `[marker:type]` 三种形态（短标记不再靠子串放行真实密钥），提醒版本号改为 `v{hex}` 以免十进制哈希触发银行卡正则误掩，并由 `zhuye-session::default_runtime_plugins` 注入 `[sanitize].marker`；桌面沿用该单源，零代码适配。④SDK 补齐 `ReviewDecision` 五变体类型断言。以上均在引擎内自动生效。
>
> 上一轮审计：submodule `ef1cf7e`（上一审计 `f2ef87b`）。本批对齐上游与桌面端的全部客户端/无头运行能力：**协议面新增 `EventMsg::WorkspaceChanges`（`Op` 29 / `EventMsg` 64）与 `ReviewDecision::ApproveEdited` 参数修订裁决，`HookEventKind` 新增 `TurnSettled`**。① **核心安全与调度增强**：`zhuye-audit` 审计日志（`open_session_audit_log` + 权限/沙箱/审批留痕）、`[sandbox].network_allowlist` + `strict_network` 出站域名白名单、`[model_discovery].tos_avoid` 与 `tos_sensitive` 合规过滤标识、`ResultBudget.emit_locator`、多凭据 `RoutingStrategy`（`Sticky`/`Rotate`/`Usage`/`ExpiryFirst`）/`intent_routing` 意图分流/`CircuitBreaker` 熔断器，以及 `memory_editor` / `prompt_sections` / `traffic_transforms` 接入；`zhuye-tools` 堆装 `AuthorizationOutcome::Blocked(Box<ToolResult>)` 修复工作区 clippy 大错误体积告警，`zhuye-session::mount_sync_bundled_plugins` 同步挂载全部默认内置运行时插件消除 `build` 与 `build_async` 漂移。② **默认内置插件与 HTTP MCP OAuth 扩展**：宿主机 `state/plugins` 委托上游 `zhuye_session::{default_runtime_plugins, reload_runtime_plugins}`，接通 `privacy-masking` / `deliverables` / `btw` / `arena` / `spill-locator` / `memory-curator` / `skill-curator` / `turn-meter` / `harness-profile` / `code-mode` / `workflow-dag`（共 20 项默认内置插件），新增 `PluginUiHints` / 溢出工件 / `/btw` / `Arena` 宿主服务，以及 HTTP MCP OAuth 2.1 + PKCE（瞬时回环 `127.0.0.1:0`）登录与加密令牌管理（`services::mcp_oauth`）。③ **GPUI 原生消费面**：64 变体穷尽归约器、`ApproveEdited` JSON 参数编辑、交付物 `presented` 徽章、`Arena` + `/btw` 工作台、路由策略与熔断监控/复位、候选技能审批队列与 `PluginUiHints`、记忆溯源统计、`TraceTab::Plugins`、Inspector 溢出工件卡片、`Sandbox` 网络白名单与严格模式、HTTP MCP OAuth PKCE UI 与 `tos_avoid` 开关；并完成双仓全量 `AGENTS.md` / `README*` / `docs/*` / SDK README / 覆盖口径文档同步（`ef1cf7e`），详见 §3.54。
>
> 上一轮审计：submodule `f2ef87b`（上一审计 `0106fa4`）。本批为桌面端 `desktop-patches` 本地补丁（`0106fa4d..f2ef87b8`，5 笔提交：`238eab94` / `313adbe3` / `2d29e5d4` / `9fb6d81f` / `f2ef87b8`）：**协议面（`Op` 29 / `EventMsg` 63）与外部依赖键零变化**（`zhuye-agent/Cargo.toml` 与根 `Cargo.toml` 同步对齐 `sha2 = "0.11"` / `aes-gcm = "0.11"` / `hkdf = "0.13"`，86 键清单奇偶全绿）。①`zhuye-secrets` 新增 `OAuthSecretPayload` / `OAuthSecretKind`（`OpenAIChatGpt` / `GitHubCopilot` / `MiniMaxCode` / `XiaomiMimo` / `Cursor` / `GenericOAuth`）、`secret://<key>` URI 解析与 `lock_filename_for` 跨进程刷新锁名；②`zhuye-llm` 新增 `CredentialAuthResolver` trait、`AuthRequestProfile`（6 种线协议画像）、`send_with_auth_retry`（遇 `401` 至多 1 次强刷并重放）、纯 Rust `CursorClient`（Connect + Protobuf `RunSSE` / `BidiAppend`）以及智谱团队席位 / MiniMax Code / Step Plan 套餐配额查询；③`zhuye-config` 的 `CredentialConfig` 增 `auth_mode` / `extra_headers`（`api_key` 支持 `secret://<key>` 引用），`build_client_auth` 与 5 类 OAuth 解析器（双检锁 + `fs2` 文件锁提前 600s 续期）及 `endpoint = "cursor"` 建池打通全链路。§3.52 所列 `zhuye-secrets` ⛔ 项与观察项 ②「config 侧无 secret 引用机制」均已闭合，详见 §3.53。

> 上一轮审计：submodule `0106fa4`（上一审计 `038b4e4`）。本批为桌面端 `desktop-patches` 本地补丁（`038b4e47..0106fa4d`）：**协议面（`Op` 29 / `EventMsg` 63）、外部依赖、公开 API 与装配面零变化** —— `zhuye-prompt` 的 `catalog::auto_profile` 与 `library::provider_hint` 新增多级路径叶段剥离与词边界后缀匹配（兼容 `autoclaw-cn/zai_glm-5.3-flash`、`openrouter/z-ai/glm-5.3-flash` 等聚合商/厂商前缀模型名，并对 2 字符超短前缀与非词边界加护栏防误判），桌面宿主同步接入切模型智能提示词自动重算与设置页内置提示词预览。

> 上一轮审计：submodule `038b4e4`（上一审计 `e790f44`）。本批为上游 `main` 一笔（`e790f44c..038b4e47`）：**协议面（`Op` 29 / `EventMsg` 63）、外部依赖、公开 API 与装配面零变化** —— `zhuye-tools` `builtins/exec/bash.rs` 的 `untrusted_force_sandbox_preserves_allow_git_write` 测试补 `SANDBOX_ENV_LOCK` 持锁串行化 env 保存/恢复（测试二进制并发跑时 env 改写与 `sandbox-exec` spawn 交错会打穿 Seatbelt 的元数据 deny，CI macOS runner 实证 flaky，单跑必过），纯测试层修复，桌面零适配。**同批加严做上游 47 crate 级能力覆盖审计**（33 个桌面直依赖 + 14 个未直依赖逐项核实）：功能面全覆盖、无新增真缺口；修正 3 处登记失准 —— 闭环见 §3.52。

> 上一轮审计：submodule `e790f44`（上一审计 `e48db9a`）。本批为上游 `main` 五笔（`e48db9a8..e790f44c`）：**协议面（`Op` 29 / `EventMsg` 63）、外部依赖与公开 API 零变化**。①`132487c3` 构建与 CI 批——上游 CI 加 rust-cache/nextest、`[profile.dev]` / `[profile.test]` 改行号表 `line-tables-only` + 外部依赖 `debug = 0`、`make gc` 适配 Cargo 1.100 v2 build-dir（桌面已同步镜像根 `Cargo.toml` profile 与 `scripts/gc.sh`，`sccache` 快速回填口径一致）；②`1c4a4a70` `zhuye-core` `model_call` RetrySame 回执码改 `map_or_else`（clippy 机械改写，行为等价）；③`51605fdc` / `6b452e18` / `e790f44c` 纯测试稳健性（goal 功能覆盖同步直连 goal 自动续跑语义、serial_turns 等待窗口 5s→30s、task_deadline 截止 500ms→5s 修 CI 随机挂）。装配面（`zhuye-session` 单源 / 宿主引导注册 / reload 配置段）零变化；借此升级完成的全量装配面审计发现 3 真 + 2 轻历史装配缺口（父子审批上下文 / 侧通道安全继承 / set_cancel 级联 / ask_user_question 热重载 / 插件子代理装配），桌面本轮全部闭合 —— 闭环见 §3.51。

> 上一轮审计：submodule `e48db9a`（上一审计 `fda396d`）。本批为桌面端 `desktop-patches` 本地补丁（`fda396d0..e48db9a8`）：**协议面（`Op` 29 / `EventMsg` 63）与外部依赖零变化**。①`zhuye-llm` 收敛流式默认读空闲超时 `DEFAULT_STREAM_READ_TIMEOUT = 120s`（覆盖 `anthropic`/`openai`/`google`/`responses`，建连仍封顶 10s）；②`zhuye-core` `model_call` 将 `RETRY_TOTAL_BUDGET` 升至 `1200s` 以匹配 `10 × 120s` 重试预算，收敛就地重试与冷却切换逻辑到统一辅助函数，且对「单凭据 + 无 fallback」遇 `5xx`/`Overloaded` 改走指数退避就地重试直至跑满 `max_attempts = 10`（保持 `429`/`401`/配额耗尽即时冷却切换语义不变），同时在 `record_failed_model_call` 留存完整 `tried` 与诊断日志；③`zhuye-core` `submission_loop` / `turn_runner` 在 `final_state.deferred_error.take()` 前捕获 `error:{code}:{message} [tried: ...]` 写入 `RolloutRecord::InputDisposition.reason`，并在因凭据/重试/限流/鉴权耗尽终态失败后设置 `suppress_auto_bg_wake` 抑制已完结后台任务立刻自唤醒 0ms 幽灵续跑，待用户主动续行再恢复投递；闭环见 §3.50。

> 上一轮审计：submodule `fda396d`（上一审计 `2ab9ff2`）。本批为桌面端 `desktop-patches` 本地补丁（`2ab9ff2d..fda396d0`）：**协议面（`Op` 29 / `EventMsg` 63）与外部依赖零变化**。①`zhuye-core` `turn_runner::handle_user_input` 在排空 `steering_queue` 时保留 `SteeringPriority::Attachment` 语义并用 `reminder::wrap_inline` 包裹文本，且 `goal-cont-*` 在 `steering_queue` 已含 `[goal continuation]` 时不叠放重复唤醒文案；②`input::build_goal_continuation_submission` 与 `zhuye-session::queue_driver` 对内部 `/goal` 自动续跑提示统一包裹 `<system-reminder>` 并对齐 `goal-cont-` / `__goal_auto_continue__` 标识；桌面端闭环见 §3.49。

> 上一轮审计：submodule `2ab9ff2`（上一审计 `e3974ed`）。本批为桌面端 `desktop-patches` 本地补丁（`e3974ed7..2ab9ff2d`）：**协议面（`Op` 29 / `EventMsg` 63）与外部依赖零变化**。①`zhuye-core` 在 `AgentConfig` 新增会话级固定审批策略槽 `approval_policy: Arc<RwLock<Option<ApprovalPolicy>>>`（`with_approval_policy` / `set_approval_policy` / `current_approval_policy`），并在 `submission_loop::LoopState` 记录最近根回合设置 `last_turn_settings`；②`build_goal_continuation_submission`（`goal-cont-*`）与 `build_background_wake_submission`（`bg-wake-*`）改由 `effective_continuation_settings` 沿用「实时固定策略优先 + `last_turn_settings` 兜底 + `sandbox_default` 回填」，`turn_runner` 为缺省覆盖统一回填会话级 `approval_policy` / `sandbox_policy`（同时消除子代理与 `.git` 写锁在续跑时退回）；桌面端闭环见 §3.48。

> 上一轮审计：submodule `e3974ed`（上一审计 `c5615f8`）。本批为桌面端 `desktop-patches` 本地补丁（`c5615f8c..e3974ed7`）：**协议面（`Op` 29 / `EventMsg` 63）与外部依赖零变化**。①`zhuye-goal` 修正 `token_budget = None` 的语义为「不设 token 预算上限」（`DEFAULT_TOKEN_BUDGET = 500_000` 仅作常量兼容保留）、新增 `GoalStopReason::{BudgetLimited, RepeatedBlocker, NoProgress}` 与连续无工具 `unmet` 熔断（`NO_PROGRESS_THRESHOLD = 3`），并在 `on_turn_end_with_signals` 中确保 `verdict.is_met() && command_passed` 优先于预算判停且暴露 `turn_count` / `tokens_used` / `stop_reason`；②`zhuye-core` 在 `turn_runner` 新增 `goal_effective_tokens`（先调 `repair_unfolded_cache_segments()` 再按 `(input - cached) + output` 排除 KV 缓存重读）、修正直连 `/goal` 非 `Complete` 终态前发射显式 `GOAL_BUDGET_EXCEEDED` / `GOAL_BLOCKED` / `GOAL_NO_PROGRESS` 错误、修正 telemetry `"goal_turn"` 为真实 `tr.turn_count`、补充无正文时基于工具统计的校验兜底上下文，并将 `[goal].max_turns` 接入 `AgentConfig::goal_max_turns`（经 `zhuye-session::config_map` 与宿主同步支持）；③`zhuye-core` `pre_loop` / `nudge` / `model_call` 在 Goal 活跃态遇到 `max_iterations` / nudge 检查点时不再注入误导性的 `FINAL ANSWER:` 强收口文案，改为引导总结已验证进度与剩余工作供下一轮续跑，桌面端闭环见 §3.47。

> 上一轮审计：submodule `c5615f8`（上一审计 `6933840`）。本批为桌面端 `desktop-patches` 本地补丁（`69338409..c5615f8c`）：**协议面（`Op` 29 / `EventMsg` 63）与外部依赖零变化**。①`zhuye-tools` 为 `Tool` 新增 `execution_timeout(&self, args) -> Option<Duration>`（`DEFAULT_TOOL_TIMEOUT = 120s`），`ToolExecutionQueue` 在不突破调用方收紧预算前提下允许长工具扩展超时（`background_wait` / 长 `bash` 补 `+5s` 宽限），`FloorEnforcingTool` 透传该声明；②`zhuye-subagent` `CallSubAgentTool` 在 `mode="sync"` 下返回 `900s` 执行超时并补充「并发/长耗时优先 `mode="async"`」描述；③`zhuye-rollout` `CachedSessionMeta` 保留 `parent_session_id`，跨 256 KiB 轮转新建分片时延续父会话绑定；④`zhuye-goal` `verify_with_model` 将剥离模型组前缀的非空模型名写入 `ChatRequest.model` 与 `Telemetry`，`GoalController` 增加 `model` / `externally_driven`；⑤`zhuye-core` 在 `submission_loop` / `turn_runner` 补全直连 `/goal` 的自主续跑闭环（上限 `MAX_STANDALONE_GOAL_TURNS = 16`，校验异常发 `Error { code: "GOAL_VERIFY_FAILED" }`，`Op::Interrupt` 清理活跃 Goal，且 `__queue_goal_driver__` 队列驱动不双触发）并在 `pre_loop` 的 `m4` 与轻量化路径注入 `## Goal Mode Active`，桌面 UI/Replay 闭合见 §3.46。

> 上一轮审计：submodule `6933840`（上一审计 `7756839`）。本批为桌面端 `desktop-patches` 本地补丁（`7756839d..69338409`）：①`zhuye-protocol` 的 `ApprovalRequestEvent` 新增可选来源字段 `source_role` / `source_session_id`（`serde(default, skip_serializing_if = "Option::is_none")`，双 SDK `protocol.py` / `protocol.ts` 同步；**枚举数 `Op` 29 / `EventMsg` 63 零变化**）；②`zhuye-tools` / `zhuye-core` 在 `NodeContext` → `ToolEventForwarder` → `ToolContext` 透传每回合 `approval_policy` / `sandbox_policy`，`InheritablePolicy` 新增 `compactor` 并提供 `subagent_m4_deps`（缺失时以 `WindowRatio(0.85)` 兜底，消除 10k 测试默认值误触发 `compact_rapid_refill`）；③`zhuye-subagent` 通过 `SpawnThreadOverrides` 下传 `approval_policy` / `sandbox_policy`（保留 `subagent_scope` 越界写与保护目录硬边界）、转发 `ApprovalRequest` 补齐来源身份、在 spawn 与终态退出主动广播 `EventMsg::SubagentStatus`，并按运行中子代理数量报告 `activeWorkers`，桌面宿主/UI 闭合见 §3.45。

> 上一轮审计：submodule `7756839`（上一审计 `7157b5d`）。本批为桌面端 `desktop-patches` 本地补丁（`7157b5d2..7756839d`）：①`zhuye-config` `[sandbox]` 新增 `protect_git: Option<bool>`（默认 `None` 按访问策略自动判断）；②`zhuye-sandbox` `OsSandbox` 新增 `allow_git_write: bool`（仅放行已有仓库 `.git` 写权，系统目录与 `.agents`/`.aws`/`.zhuye` 及敏感凭据读保护维持锁定）；③`zhuye-tools` / `zhuye-core` / `zhuye-session` 将 `sandbox_protect_git` 与 `allow_git_write` 贯通 `AgentConfig`、每轮 `turn_runner`（`protect_git = Some(false)` 或「`None` + `ApprovalPolicy::FullAccess`」时按需放开）、`ToolContext`、前后台 bash（并在 `UntrustedGate::ForceSandbox` 强制加沙箱时保留该标记）与工具路径分类（`classify_writable_path_with_git`）。**协议面 `zhuye-protocol`（`Op` 29 / `EventMsg` 63）与外部依赖零变化**，桌面宿主/UI 闭合见 §3.19 与 §3.44。

> 上一轮审计：submodule `7157b5d`（上一审计 `611b20c`）。本批为上游 `main` 四笔（`611b20c4..7157b5d2`）：①`9b953fd5` wasmtime 36.0.22→36.0.24 + url 2.5.9（RUSTSEC 批次，桌面 pin 已同版，清单奇偶过）；②`b369d1fd` **架构深化**——会话装配进一步单源化到 `zhuye-session`（新增 `extensions`：`register_session_m4_tools` / `wire_cron_scheduler` / `wire_goal_queue_plugin` / `mount_sync_bundled_plugins` / `session_side_channel_post_m4_hook`；五个 exec 专属工具下沉 `zhuye-session::tools`，`zhuye-exec` 仅重导出）；新增 `queue_driver::start_queue_driver`——runtime 层事件驱动的队列 + 目标多轮驱动器，直持 `AgentThread` 与 `AgentConfig.goal` 控制器槽，取代跨层 `GoalProbe` + 150ms 轮询（`zhuye-stream::QueueScheduler` 收敛为纯持久化 FIFO 存储，goal 任务在纯存储路径诚实拒绝）；`zhuye-core` 新增 `ledger.rs`（`SessionLedger` 会话启动水合单源：prompt 快照 / 污点源 / 动态清单 / 提示词选择 / 未决工具统一恢复，`AgentConfig.pre_hydrated` 槽消除重复重放）、`prompt_cache.rs`（`PromptPrefixCache` 代际 + 工具指纹）、`reminder.rs`（引擎内部）；`zhuye-tools` 新增 approval `authorizer.rs` 与 `guards/result_budget.rs`、`PreauthorizedWrite`（引擎内自动生效）；`zhuye-permissions` 新增 `command_semantics.rs`（`readonly.rs` 内部搬移）；`zhuye-mcp` 新增 `McpConnectionManager::with_runtime_sync`（manager 内串行对账 + elicitation 桥 + `on_tools_synced` 回调）；`zhuye-llm` 配额冷却决策内化；新增 loop-guard（同一工具 + 完全相同参数连调 block=6 次起结果替换为 `[loop-guard] blocked` 占位文且不再计入上下文，引擎内自动生效）；`zhuye-exec` bootstrap/headless/serve 瘦身（activity 审计改 `SessionEventBus` 单通道 tee、`bootstrap_m6` 改 `with_runtime_sync`）。③`e4da767a` exec `bootstrap_session` 审计日志构建调用修正（exec 内部）。④`7157b5d2` e2e compact_auto 夹具适配 loop-guard（测试层）。**引擎对外协议面零变化**（`zhuye-protocol` crate 无 diff：`Op` 29 / `EventMsg` 63 不变），外部依赖零新增。桌面适配与接线闭合见 §3.43：goal-queue 队列驱动器切 `start_queue_driver` 事件驱动（删除桌面 GoalProbe 探针闭包）、memory/preference 注册改调 `zhuye-session` 单源、bind 恢复改 `SessionLedger::hydrate_from_records` 单源水合（`pre_hydrated` 消除重复重放，promote 分支不再漏恢复态）；cron 维持桌面 agent 级单例生命周期（跨 rebind 保留 jobs，语义有意不同）、hook / activity 管线为上游单源的超集、MCP 维持桌面等价对账实现（`with_runtime_sync` 的串行化桌面已以「注册收拢 Started 分支」达成）、ledger / prompt_cache / reminder / authorizer / result_budget / loop-guard 引擎内自动生效无需宿主接线。

> 上一轮审计（zhuye-session 单源接线批）：submodule `611b20c`（上一审计 `dd46857`）。本批为上游 `main` 两笔（`dd468570..611b20c4`）：①`2b2f0603` 新增 `zhuye-session` crate（46→47）—— headless 与库门面的「`ZhuyeConfig → AgentConfig` / `M4Deps` / `HookEngine` / `Sanitizer` / `Telemetry` / coordinator / side-channel」装配收敛为单一事实源；`zhuye-core` 大模块拆分（`submission_loop/`、`plan/`、`session_io`、`config/handles`，纯内部搬移）；`zhuye-config` 新增 `ConfigDiff` / `ConfigSection` 与 `ZhuyeConfig::build_quota_tracker`；`QuotaConfig` / `QuotaSource` 迁至 `zhuye-llm`（`zhuye-config` 根级重导出兼容）并新增 `QuotaSource::build_provider`；`zhuye-sandbox` 把「两处手工同步」的凭证读拒绝后缀 / `.zhuye` 写保护子项 / 候选 home 提升为唯一定义；`zhuye-tools` 把执行队列里按工具名硬编码的 bash 特判上提为 `Tool` trait 的模式感知权限与风险声明；`zhuye-rollout` 的 `truncate_file_after_turn` 让位给跨轮转的 `index::truncate_session_after_turn`（桌面未使用）。②`611b20c4` 修复队列 goal 任务的回合错位校验与校验失败探针停摆（引擎内建目标模式）。**引擎对外协议面零变化**（`zhuye-protocol` crate 无 diff：`Op` 29 / `EventMsg` 63 不变），外部依赖零新增，新增继承键 `zhuye-session`。**行为面增量（引擎内自动生效，协议形状不变）**：声明 `PermissionMode::Deny` 的工具在 Auto / 无 gate 模式下同样被拦截；任意声明 `RiskLevel::High` 的工具强制显式审批（从 bash 专属泛化到全部工具）；`FloorEnforcingTool` 钳制外部 / 插件工具（Plan 模式不得自降 Auto、风险不得自报 Low）。桌面适配与接线闭合见 §3.42（装配 7 处 + 以 exec 引导流程为对照查出的宿主侧滞后 7 处 + exec 专属工具能力缺位 1 处）。

> 上一轮审计（回合截断回退代码 clippy 跟进）：submodule `dd46857`（上一审计 `ec80946`）。本批为上游单笔跟进修复：`dd468570` 清理 `4f305cb3` 回合截断回退代码的 clippy 违规（仅 `zhuye-rollout` `writer.rs`：`extract_active_header` 改 `map_or` 写法、一处测试由 `collect` 收集改 `count` 计数）。**引擎对外协议面（`Op` 29 / `EventMsg` 63）、内置工具、配置 schema 与公开 API 零变化**，桌面端零代码适配。

> 上一轮审计（desktop-patches 合入与跨轮转截断回退）：submodule `ec80946`（上一审计 `b65a330`）。本批为上游 `desktop-patches` 分支合入 `develop`（`ec80946e` 合并收口）的两笔：`4f305cb3` 修复 `zhuye-rollout` 回合截断仅能作用于当前 JSONL 的限制——新增 `truncate_session_files` 跨已轮转历史分片回退截断（按 `resolve_target_turn_id` 定位目标回合、保留活跃会话头、边界回合清零并原地重写受影响分片），「回退到更早回合」在日志已轮转的长期会话上不再漏删（全部 `pub(crate)` / 私有实现）；`116ab3f7`（`fa1a5753` 合并收口）升级事故回放用例：跟进询问档只读语义与差分投影配对修复（纯 `tests/verification` 测试与回放脚本改动）。**引擎对外协议面（`Op` 29 / `EventMsg` 63）、内置工具、配置 schema 与公开 API 零变化**，桌面端零代码适配。

> 上一轮审计（background-watch 合入后的 CI 修复批次）：submodule `b65a330`（上一审计 `d3a8be1`）。本批为上游 `main` 两笔修复（`b65a330a` 合并收口）：`8025be99` 修复 `fbb5c03` background-watch 插件合入后的上游 develop CI 三处门禁失败——①协议文档与类型层：`kill_background_task` / `background_task_updated` 补齐双 SDK `README` / `PROTOCOL.md` 与 Python / TS 类型层（Rust 协议面在 `fbb5c03` 已落地，本笔为文档追赶，`Op` 29 / `EventMsg` 63 零变化）；②`zhuye-core` `BackgroundTaskQueue::drain_undelivered_finished` 回归修复：`include_failed=false` 时 failed 任务不再被 drain 永久丢弃，留在队列供 `background_status` 查询原始退出码（v0.1.19 T29 回归），补单测锁定「不投递仍可查询」；③functional T29 与 e2e 多模态场景显式关闭自动唤醒与失败任务注入（测试隔离，断言不弱化）；`95307a87` 修复 `zhuye-recovery` `active_files.rs` Windows `unused_mut` 编译失败。**引擎对外协议面（`Op` / `EventMsg`）、内置工具、配置 schema 与公开 API 零变化**，桌面端零代码适配。

> 上一轮审计（`background-watch` 合并回 `main` 与 v0.1.19 维护）：submodule `d3a8be1`（上一审计 `fbb5c03`）。本批将上游 `feat/background-watch-plugin`（`fbb5c038`）正式合并回 `main`（`d3a8be1a`），并随带上游 `main` 的 4 笔维护提交：`82fad480`（`README.en.md` 文档更新）、`99bf98b9`（上游 workspace / 双 SDK 版本号 bump 至 `0.1.19`）、`5b91ca9c`（`zhuye-secrets` 测试模块增加 `SPAWN_LOCK` 消除 Linux 并发执行 `ETXTBSY` 偶发 + 上游 `scripts/build-dmg.sh` 遇 `Resource busy` 最多重试 6 次）及 `101552ca`（上游 `release*.yml` 在 `main` 推送时执行非发布演练）。**引擎生产代码、协议面（`Op` 29 / `EventMsg` 63）、内置工具、配置 schema 与公开 API 零变化**，桌面端零代码适配；`zhuye-agent` 指针回归上游 `main` 主线。

> 上一轮审计（`background-watch` 插件与空闲唤醒）：submodule `fbb5c03`（上一审计 `e8b04b3`）。本批落地上游分支 `feat/background-watch-plugin` 提交 `fbb5c038`（Plugin v2 后台进程监听插件化 + 会话空闲自动唤醒 + MCP `shell_wait`）：①**Protocol & Kernel 原语**：`zhuye-protocol` 新增 `Op::KillBackgroundTask`（28→29）与 `EventMsg::BackgroundTaskUpdated`（62→63，含 `BackgroundTaskStatusMirror`）；`zhuye-core` `BackgroundTaskQueue` 补齐 `watch::Sender<u64>` 事件通知、每任务独立取消令牌、`Failed` 状态唤醒与 `submission_loop` 空闲态自动注入 `bg-wake-*` 回合；②**`background-watch` 可插拔运行期插件**：`zhuye-tools` 提供 `background_wait` / `background_kill`（与 `BackgroundWatchPolicy`、`ALWAYS_ON_TOOLS` / `PlanModeGate` 对齐），`zhuye-plugin` 新增 `BackgroundWatchPlugin` + `plugins/background-watch/plugin.toml`（默认启用，支持 `[plugins].disabled_plugins` 热卸载并复位 `auto_wake_on_finish`）；③**`zhuye-shell` 阻塞等待扩展**：新增 `shell_wait` MCP 工具按输出正则或退出事件阻塞唤醒，消除短轮询；④**桌面宿主机与 GPUI 原生前端接线**：`services::agent::kill_background_task`、`bundled` 9 项内置门控含 `background-watch` 配置面板、`rebind` 驱逐保护活跃后台进程、GPUI `BackgroundTaskMirror` / `BackgroundStrip` 与侧栏运行态呼吸灯（同时随本批落地侧栏超 5 工作区折叠、未使用上下文空圆环与 `ask_user_question` 历史问答选项卡）。

> 上一轮审计（Plugin v2 与智能路由）：submodule `e8b04b3`（上一审计 `d79b2d8`）。本批前移至上游 `main` 最新提交 `e8b04b37`（涵盖 Plugin v2 模型路由插件化、`smart-switch` 恢复重告警、Protocol `AskUserInput` 判别标签对齐、`zhuye-rollout` / `zhuye-memory` / `zhuye-llm` 修复与能力矩阵同步）：①**Plugin v2 与 `ModelRoutingPlugin` 全链路接线**（`zhuye-model-routing` 进根/宿主清单，`state/plugins/` 升级 `bootstrap_plugins_v2` / `reload_plugins_v2`，`PluginHookForwarder` 转发 `BeforeModelCall` / `OnModelPoolExhausted` / `AfterModelCall`，热重载监听 `[plugins.config]` 与 `[routing]`）；②**`SmartSwitchController` 主动配额轮询 + `tool-defer` 完整门控**（`state/quota/smart_switch.rs` 启动后台轮询并发射 `GroupDrained`；`apply_bundled_tool_gates` 与 `thread_factory` 接入 `deferred_call` + `tool_defer_enabled`）；③**运行时治理与上下文能力补齐**（`thread_factory` / `reload` 接入 `[cache_warming]`、`[tool_results]` 预算、`build_read_before_edit`、`CrossSessionRecallHook` 及用户 slash 命令目录 `user_command_dirs`）；④**桌面 UI 暴露上游特性**（扩展中心 Plugins 页「内置门控插件 8 项 + `[plugins.config]` 与磁盘 `user_config` 动态配置表单」、设置→模型新增「智能路由 Model Routing」工作台支持 `TierRouter` / `[routing.main.complexity]` / `fallbacks` / `smart-switch`、设置→行为新增运行时优化门控卡，Composer `/` 补全合并插件与用户命令目录）。

> 上一轮审计（桌面缓存与智能切换）：submodule `d79b2d8`（上一审计 `aff1654`）。本批包含两笔本地桌面直改提交：①`8f6968dd` 整理 `zhuye-llm` `smart-switch` / 冷却边界测试与格式对齐；②`d79b2d82` 修复提示词前缀缓存失效与兼容中继缓存统计遗漏（`zhuye-core` `pre_loop` 移除同回合每步递增的 `Iteration {}/{}` 系统块漂移、`zhuye-tools` `ToolRegistry::list_specs` 按工具名确定性排序、`zhuye-llm` OpenAI 兼容 SSE `parse_chunk` 补齐 `cached_tokens` / `prompt_cache_hit_tokens` / `cache_read_input_tokens` / `cache_write` 兜底提取与未折叠分段 `fold_cache_segments` 修复，并新增 `pre_loop_m4` 多步迭代前缀稳定性测试）。协议面（`Op` / `EventMsg`）零变化，桌面端配套修复 `TokenState` 单次请求与 `turn_total` 回合累计隔离（`crates/zhuye-gpui/src/stores/contract_tests.rs` / `crates/zhuye-gpui/src/stores/replay.rs`）。

> 上一轮审计（v1.12 智能切换批）：submodule `aff1654`（上一审计 `2eb2937`）。本批为 **v1.12 智能切换批**（上游 feat/smart-switch，develop 合入前桌面 pin 分支 commit）：①**错误体耗尽分类**（4xx 余额类 `QuotaExhausted` 长冷却 + failover 而非 GiveUp；`outcome_code` 增 `quota_exhausted`）—— 桌面已接线：planFailover 主路径升级 routing 信号持久化跟随。②**钱包余额 QuotaProvider 九家**（`QuotaSource` 九变体 + `QuotaSnapshot.balance/currency`）—— 桌面已接线：凭据行 `check_via` 下拉 13 家 + 查余额 chip。③**smart-switch 门控插件**（默认开：余额轮询提前冷却 / 恢复解除 / `Routing{group_drained}`，协议 additive）—— 桌面已接线：`group_drained` 持久化迁移 + GroupNav 耗尽徽标；轮询任务引擎侧自持（serve/exec 装配），桌面主 agent 由 `state/quota.rs` 镜像同步。④**`max_tokens=0` = 本地窗口不判耗尽**。命令面零变化；上一批（Gemini / Persona）桌面接线不变。本批为能力批（上游 main 曾强制重写，31aeaba8 → 2eb29377，网关测试批次为重写前已并入内容的同 SHA 换皮）。①**Gemini 线格式**（`endpoint = "google"`，streamGenerateContent，env 兜底 `GEMINI_API_KEY` / `GOOGLE_API_KEY`）—— 桌面已接线：模型组编辑器线格式下拉收录 `google`（base_url 留空 = 官方端点），模型清单 / 连通性测试补 google 第三分支（`models_wire.rs` 派发 + `models_google.rs` Gemini 专属纯逻辑，鉴权与引擎 provider 同口径）。②**F19 Persona / 用户偏好**（`[active] persona: Option<bool>`，`None` 默认开启；persona 文件 + `preference` 工具学到的偏好过 `zhuye preference accept` 审批门）—— 桌面已接线：开关进设置「高级配置」结构化表单。③**子代理越界写恒为硬拒**（堵权限规则直通逃逸向量）+ Linux 死代码清理，桌面零适配。④**官方提示词按模型智能切换**（归档仓库提示词整合：mimo/step/gemini-cli/deepseek 等工具变体入 catalog）。命令面、协议面（Op/EventMsg）零变化；桌面 cargo/vitest 全绿。此前一轮为纯测试基建批（假 LLM 网关 + plan 会话测试全集）。

> 上一轮审计（v1.12 前一批）：submodule `2eb2937`：Gemini 线格式（`endpoint = "google"`）+ Persona 开关 + 子代理越界写硬拒 + 官方提示词按模型切换；命令面、协议面零变化，桌面已全部接线。
>
> 上上一轮审计：submodule `ea7039d`（更早 `502a620`）：范围 502a620b..ea7039db（2 提交）—— `8a52b295` 托盘透明图标修复（纯资源，零代码）；`ea7039db` 桌面授权的 submodule 直改（已直推上游 main）：zhuye-subagent 两条事件转发白名单放行 `EventMsg::InteractionResolved`，子代理挂起交互的了结广播（§3.34 `interaction_resolved`）得以进入父会话事件流 —— **事件变体已存在，协议 / 命令面 / 配置零变化**，仅转发路径补全；桌面配套接线（reducer 移除连坐清理 + 提交门控）见 changelog「多 agent 同回合提问不再提前放行提交」条。
>
> 上一轮审计：submodule `545fe21`（上一审计 `6a4e773`）：范围 6a4e773e..545fe218（1 提交，桌面授权的 submodule 直改落 main）—— **zhuye-kms Windows 编译修复**：`platform/windows/browse.rs:121` 裸引用 `page::pinned_modified`，但该文件只命名导入 `{PinnedDir, pin_child, pin_root, read_file_at}`，Windows 平台编译 `zhuye-kms` 直接 E0433（0.1.17 平台目录重组 `5c96b391`/`abdb3ad8` 的残留；上游跨平台 CI 未跑此 crate，桌面端 native e2e windows 在 `cargo build -p zhuye-desktop` 处暴露）。修法按同目录 `admin.rs` 命名导入惯例补 `pinned_modified` 并改直接调用；host 侧 `cargo check -p kms` 复验通过。**协议 / 命令面 / 配置零变化**，桌面零适配（仅 rustfmt 顺带重排 `commands/lsp.rs` 的 let-else）。
>
> 上一轮审计：submodule `6a4e773`（上一审计 `9e96988`）：范围 9e969884..991ab86b（上游 main 37 提交，v0.1.17）—— **引擎目录大重组 + 大输出头尾回执 + 压缩熔断修复**。①**目录重组（本轮 37 提交中的 30 个）**：上游把 45 个 crate 的内部实现按职责分入子目录（`zhuye-llm/billing`、`zhuye-memory/{insight,lifecycle,retrieval,storage}`、`zhuye-tools/{builtins,guards,checkpoint,interaction,execution,fs,web,human,plan,exec,meta}`、`zhuye-mcp/{protocol,protocol_ext,client,tools,catalog}`、`zhuye-lsp/{protocol,session}`、`zhuye-task/task`、`zhuye-cli/commands`、`zhuye-kms/platform`、`zhuye-exec/tools`、`zhuye-skills/market`、`zhuye-config/model_discovery`），并同步上游 18 篇 AGENTS.md。**协议 crate 零变更**（`crates/protocol/` diff 为空），`Op` / `EventMsg` / `Submission` 线格式不变。桌面适配 4 处模块路径（均为「模块搬家、根级 re-export 未覆盖」）：`zhuye_tools::worktree::worktree_dirty` → `zhuye_tools::worktree_dirty`（根级 re-export）、`zhuye_lsp::matching` → `zhuye_lsp::session::matching`、`zhuye_mcp::registry` → `zhuye_mcp::catalog::registry`、`zhuye_config::discovery` → `zhuye_config::model_discovery`（`discovery` 改名消解同名歧义）。②**大输出回执改头尾预览**（`056f13a5`）：工具输出模型预算从「只留开头 8 KiB」改为头尾各半，回执标注引擎收到文本总字节数与头尾 UTF-8 偏移；bash 新增 `stdout_truncated` / `stderr_truncated`（100 KiB 捕获上限后是否真丢弃），落盘文案由「完整输出」改「已捕获输出」；`read` 分页指引保留 `next_byte_offset`。桌面零适配（回执是工具文本内容，`ToolOutput.metadata` 为 `unknown` 透传）。③**压缩管线四缺陷修复**（`53909596`）：单行超长内容绕过字符预算 → 按字符截断；快速回填守卫上膛条件误用 `below_trigger` → 拆独立判据；手动强制压缩静默失效；`Skip` 不推进窗口锚点。桌面零适配（`ContextCompacted` 事件形状未变）。④其余：`c80b6e26` 项目描述进默认提示词、`991ab86b` README 整理、`55ea2966` 版本对齐 0.1.17。**产品命令 / 配置 schema / SDK 公开面零变化**，前端零改动。
>
> 上一轮审计：submodule `9e96988`（上一审计 `a7e5858`）：范围 a7e5858a..9e969884（上游 main 前移 + 桌面授权的 submodule 直改落 main）—— **Windows 沙箱敏感路径结论如实分平台 + 上游 mock 冒烟数据目录隔离**。①`zhuye-sandbox`：`path_protection_report()` 的判定按后端分述 —— 「可写根外的写被默认拒绝」（`EnforcedByDefault`）只在沙箱**真的接管了命令执行**时成立（macOS Seatbelt / Linux Landlock 会包裹命令）；Windows 的 Job Object 后端（F24）**已实现但未接入 bash spawn 路径**（`tools/builtins/bash.rs` 只对 Seatbelt / Landlock 包裹命令），Windows 上命令透传执行、写权并未被撤销，此时报「已强制只读」是对宿主撒谎，故结论为 `Unsupported`（附「未接入 bash spawn 路径」原因），`strict_paths=true` 时失败关闭。修正前该结论被写死成 `EnforcedByDefault`，在桌面端 CI 的 Windows runner 上判红（上游跨平台 CI 不跑本 crate，未暴露）。②新增跨平台回归用例（显式构造 `backend=WindowsJobObject` 跑同一份断言），避免「只在 Windows runner 才红」的盲区。③上游 `scripts/`：mock 冒烟（`e2e.sh` / `sdk_smoke.sh` / `full_link.sh`）统一把 `ZHUYE_HOME` 指向一次性临时目录，引擎进程不再写真实 `~/.zhuye`（避免 mock 会话在桌面端会话列表留下空壳条目）；`discussion_smoke.sh` 因走真实 provider 鉴权保持不隔离。**产品命令 / Op / EventMsg / 配置与 SDK 公开面零变化**，桌面端零代码适配。
>
> 上一轮审计：submodule `a7e5858`（上一审计 `ef27752`）：范围 ef27752fa..a7e5858a（6 提交，`feat/async-subagent-suspend-turn` 合入 main）—— **子代理异步派发 + 回合挂起激活**：`call_<role>` 新增可选 `mode` 参数（缺省 / 非法值回落 `sync` = 旧行为，退化方向安全）；`async` 立即返回占位回执（`tool_call_end` 的 `output.metadata` 带 `async` / `pending` / `child_id`），子代理由后台任务接管继续跑，父回合在 `check_stop` 收尾前查 `PendingSubagentRegistry`（每线程一份：工具侧 `ToolContext.pending_subagents` 写、引擎侧 `NodeContext.pending_subagents` 读；等待与取走按**派发回合令牌**筛选，避免 A 回合的结果注入 B 回合）挂起等待；结果作为 user `<system-reminder>` 注入当前回合并落盘后**同轮续跑**（仍只有一次 `turn_complete`）。四条级联保障：①后台任务同时监听放弃句柄与父回合令牌（异步后台任务不随工具 future 析构，「打断父回合 ⇒ 级联取消在途子代理」须显式接线）；②`abandon_turn` 在回合任务收尾清掉来不及等待的条目（打断 / 出错 / 触顶收尾时子代理不再跑完后污染后续回合）；③`PendingCompletionGuard` 兜底后台任务意外中止（条目永不滞留「在飞」，否则此后每回合收尾都为它挂起）；④终态首个为准、迟到补写忽略。配套：`7ef666a0` 修 main 既有 CI 红（clippy / 编译 / 溢出预算 / 审批弹窗用例）；`a7e5858a` 能力覆盖矩阵计数同步至 401（异步子代理 +3 用例）。**协议面零变化**（`zhuye-protocol` crate 未动，`Op` / `EventMsg` 无新增；`mode` 是工具入参非 wire 协议）。桌面接线：**零代码适配**（`AgentConfig::new` 自动建表；占位回执照常走 tool_call_end 进消息流，子代理进度事件照常进 dock feed，挂起期表现为回合持续运行）+ **lock 配套**：tokio-util 0.7.18 → 0.7.20（`PartialEq/Eq for CancellationToken` 为 0.7.20 新增，登记表按令牌匹配依赖该 impl；上游 lock 一直在 0.7.20，桌面 lock 滞留旧版致新 tip E0369 编译失败）。GUI 可选增强（未做，不阻断）：dock feed / 检查器可用占位 metadata 标注「后台运行中」。
>
> 上一轮审计：submodule `ef27752`（上一审计 `ff32c15`）：范围 6b1031aa..ef27752f（1 提交，桌面授权的 submodule 直改落 main）—— **计划审批呈递修复**（会话 889c3bd0 实证：模型写完 plan 后被引擎注入的模式无关 `runtime.nudge-final` 诱导纯文本收尾，从未调 `ExitPlanMode` → 无 `plan_ready` → 前端拿不到 pendingPlan）。①`maybe_inject_progress_nudge_with_set` 增加 `mode` 参数，Plan 模式预算收尾改 `runtime.nudge-final-plan`（明确「写好 plan 就立即调用 ExitPlanMode，不要用 FINAL ANSWER」）、web nudge 追加 `runtime.nudge-plan-tail`；②`PlanWrite` 输出末尾提示下一步调 `ExitPlanMode`；③`system.plan-mode` / `runtime.active-mode` 提示词把「PlanWrite 成功后必须以 ExitPlanMode 结束本轮」写成硬约束（builder 内嵌默认同步）；④`AgentState` 新增 `plan_draft_written` / `plan_ready_dispatched` / `plan_stop_guard_attempts`，`check_stop` 在 Plan 模式「已写 plan 却未派发 PlanReady」时否决收尾并注入 `runtime.nudge-plan-submit`（上限 2 次）；⑤强制收尾轮 Plan 模式保留全量工具且工具调用真正走 `ToolExec`（此前直接 `CheckStop`，导致「保留 ExitPlanMode」是死功能）；⑥`Op::ExitPlanMode` 先读最新 `.zhuye/plan/*.md`，读不到才用占位回退 —— 桌面「提交并执行」兜底提交真实计划。**Op / EventMsg / 命令面零变化**，桌面配套见 changelog「右侧栏对齐 ZCode + 计划自动展开 / 可滚动 / 可执行」。
>
> 上一轮审计：submodule `ff32c15`（上一审计 `fbee643`）：范围 edd749c5..fbee6433（1 提交，桌面授权的 submodule 直改落 main）—— **询问档只读语义 + full_access 放行 plan bash + /compact 附加指示**（桌面权限三档与 `/` 命令对齐 ZCode 的引擎侧配套）：①`HookContext` 增加 `approval_policy`（serde default，additive；来自 `zhuye-tools` 审批门的回合策略快照）；`PlanModeGate` 在 Plan 模式 + FullAccess 下放行任意 bash（write/edit 仍受 `.zhuye/plan` 白名单约束）；`dispatch_plan_request(_blocking)` 在会话已处于 Plan 模式时跳过 `PlanRequest`（桌面选计划后模型不再弹确认框）。②新增 `builtins::ask_mode`（`classify_ask_mode_tool`：只读工具与 Safe bash → Allow，写类工具与 Risky/Dangerous bash → Deny，其余 FallThrough；复用 PlanModeGate 只读白名单与 bash 分级），`zhuye-tools` 审批门 Prompt 臂据此放行/拒绝/落 modal —— **Prompt 档从逐工具弹窗升级为只读探索 + 危险拦截**；`pre_loop` 的 write/edit 工具裁剪同步扩展到 Prompt 模式。③`Op::Compact` 增加可选 `instructions`（serde default，wire 兼容），经 `AgentConfig::compact_focus` 槽在手动压缩轮注入摘要 prompt（`Summarizer::summarize_*_with_focus`，默认实现回落旧方法，旧 summarizer 实现零适配）。桌面配套见 changelog；上游 `docs/tools-and-hooks.md` 与 zhuye-hooks AGENTS 同步。后续追加（`ff32c15`）：**计划/询问档 ask 工具可见性修复**——`ask_user_question` / `ask_user` / `request_human_input` 纳入 zhuye-skills `ALWAYS_ON_TOOLS`（修复「工具受限无法弹窗」：三工具被 curated 过滤隐藏，模型在计划/询问档退化纯文本提问，实测 session 7bf1393b）；PlanModeGate 放行只读发现面 `tool_search`；询问档新增 `runtime.active-mode-ask` 模式告知段；ask_mode 拒绝文案收窄边界（提示提问不受影响）。—— **压缩水位按同一次模型上报校准**：本地估算偏低时 microcompact 会在真实上下文仍超阈时提前返回，rapid-refill 守卫把这次弱压缩登记成成功，后续更强阶段被熔断拦住。现用「本次上报值 / 本地估算」计算 1–3 倍缩放（无上报 / 上报为 0 / 手动压缩哨兵时比例为 1），microcompact 与 smart_prune 都按缩放水位决定是否继续升级；`CompactionOutcome` 新增 `below_trigger`，只有校准后低于触发阈值才登记快速回填锚点，仍超阈的有效裁剪照常回写、发事件、记快照，但不挡下一次更强压缩。压缩决策日志提升到 info（阶段 / 本地值 / 缩放值 / 上报值 / 阈值 / 停止原因，不记消息正文）。**Op / EventMsg / 命令面零变化**，桌面零代码适配。
>
> 上一轮审计：submodule `edd749c`（上一审计 `407c6fb`）：范围 407c6fbb..edd749c5（2 提交，`calibrated-compact` 分支合入）：范围 df99688f..407c6fbb（9 提交）—— **CLI 端到端场景套件**：仅上游 `tests/live/` 变更（单流程脚本扩成 31 场景的套件：共享库 + 单场景执行器 + 场景模块 + 套件入口 + 配置模板补全；真模型不配合时判跳过而非失败，转向/续作断言改用 rollout 观测口，并新增 guard 组：沙箱越界拦截 / read_before_edit hook / 回合级审批策略），引擎 crate / 协议 / 命令面 / 事件面零变化，桌面零代码适配。
>
> 上一轮审计：submodule `98072c5`（上一审计 `d5e2912`）：范围 d5e29122..98072c5e（3 提交）—— ①**沙箱顶层 `.git` 归属改会话快照 + 空仓库归 agent**（16ccf1f5 + a6bd50c1，后者取代前者）：两轮真实模型演练（桌面 sess_99d9bf0a）实证的保护口径缺陷。第一轮：`DEFAULT_PROTECTED_ENTRIES` 对每个可写根无条件 deny 顶层 `.git` 写入，非仓库 workspace 的 `git init` 直接 EPERM（mkdir/touch .git 全拒）。第二轮（「存在才 deny」）：profile 每条命令重建，「存在性」逐命令重判 —— agent 同一条命令里 `git init` + `git add` 成功，下一条命令起整个 `.git` 变只读，commit 永远拿不到 index.lock。定案（a6bd50c1）：`GitProtectionSnapshot`（会话级归属快照）—— 只读保护**会话开始前已有提交历史的用户仓库**（改 hook 即提权面）；agent `git init` 的空仓库（unborn HEAD）归 agent、全程可写；提交历史一经产生，下个会话起恢复保护；判定失败（worktree 指针 / 读不到 HEAD）fail-closed 视为用户资产；`.agents` / `.aws` / `.zhuye` 恒保护。机制：`AgentConfig::new` 创建 → `tool_context()` 透传 `ToolContext.git_protection` → 前台 BashTool 与后台 bash（`BackgroundBashSandbox` 同源）应用，子代理工厂显式继承父判定；无快照的直连调用方保持恒保护历史口径。真机回归 `agent_can_init_add_and_commit_across_commands`（反向验证变异回逐命令语义即红，精确复现 index.lock EPERM）。②**compact 阈值按当前模型重算**（98072c5e）：启动时冻结的阈值在模型热切后失配；「只截断、无移除」的真实压缩被当成空操作。现每次压缩决策按当前模型窗口重算阈值，实际改动写入 `RolloutRecord::Compaction.context_snapshot`（可选字段，serde default 容忍旧记录）供 resume 恢复，上下文超限且无法压缩时返回可诊断错误。**Op / EventMsg / 命令面零变化**（RolloutRecord additive 可选字段）；桌面零代码适配。桌面配套：CLI 真模型端到端演练脚本落地上游 `tests/live/cli_e2e.sh`（本地专用，配置模板 `cli_e2e.example.toml` 入库、真实 toml gitignore），桌面仓库不保留副本。
 **沙箱顶层 `.git` 归属改会话快照 + 空仓库归 agent**（16ccf1f5 + a6bd50c1，后者取代前者）：两轮真实模型演练（桌面 sess_99d9bf0a）实证的保护口径缺陷。第一轮：`DEFAULT_PROTECTED_ENTRIES` 对每个可写根无条件 deny 顶层 `.git` 写入，非仓库 workspace 的 `git init` 直接 EPERM（mkdir/touch .git 全拒）。第二轮（「存在才 deny」）：profile 每条命令重建，「存在性」逐命令重判 —— agent 同一条命令里 `git init` + `git add` 成功，下一条命令起整个 `.git` 变只读，commit 永远拿不到 index.lock。定案（a6bd50c1）：`GitProtectionSnapshot`（会话级归属快照）—— 只读保护**会话开始前已有提交历史的用户仓库**（改 hook 即提权面）；agent `git init` 的空仓库（unborn HEAD）归 agent、全程可写；提交历史一经产生，下个会话起恢复保护；判定失败（worktree 指针 / 读不到 HEAD）fail-closed 视为用户资产；`.agents` / `.aws` / `.zhuye` 恒保护。机制：`AgentConfig::new` 创建 → `tool_context()` 透传 `ToolContext.git_protection` → 前台 BashTool 与后台 bash（`BackgroundBashSandbox` 同源）应用，子代理工厂显式继承父判定；无快照的直连调用方保持恒保护历史口径。真机回归 `agent_can_init_add_and_commit_across_commands`（反向验证变异回逐命令语义即红，精确复现 index.lock EPERM）。**协议 / 命令 / 事件面零变化**；桌面接线零代码（`AgentConfig::new` 自动生效）。桌面配套：`tests/live/cli_e2e.sh` + `cli_e2e_driver.py` —— CLI 真模型端到端演练脚本（plan → 确认 → 开发 → git commit 全流程自动化，隔离假 HOME，端点不可达判 SKIP），本批沙箱 / 压缩修复的真实模型回归载体。
> 上一轮审计：submodule `d5e2912`（main tip；上一审计 `e246299`）：范围 e246299e..d5e29122（2 提交）—— ①**幽灵压缩修复**（87f18aeb）：压缩器三级（microcompact 提前退出 / smart_prune 未越阈 / 摘要不可用）全部空转时，消息列表原样却被包装成 `SmartPrune(removed=0)` 返回，pre_loop 只看策略名就给 rapid-refill 守卫登记锚点，上下文没变小 → 后续每步越阈被判 refill、3 连击 Abort 误杀健康 turn（实证：MiniMax-M3.1-Flash（1M 窗口）的 12K token plan-mode 会话被 `compact_rapid_refill` 熔断，本地估算 chars/3.5 对中文偏低是幽灵的主通道）。修复：提前返回与尾部兜底在 removed=0 且 truncated=0 时一律降级 `Noop`（不回写、不广播、不上膛）；pre_loop 上膛与 wire 事件口径收紧为「有效压缩」（removed>0 或有摘要，与落盘空压守卫同齐）。②**触发阈值按模型窗口推导**（d5e29122）：`触发点 = 模型上下文窗口 × [compact].trigger_ratio（默认 0.85）`，窗口解析顺序 显式配置（`[context_windows]` / `[model].context_window`）→ 静态表 → models.dev → 128K 兜底，取代一刀切 10K（1M 窗口模型在 12K token 就触发压缩判定）；配置面新增 `[compact].trigger_ratio`（`Option<f32>`，>1 钳 1、≤0/非有限回落默认）与 CLI `config set compact.trigger_ratio` 键，`trigger_tokens` 保留为显式绝对值逃生舱；exec 与库 facade（`build_default_m4`）两条装配路径统一走 `compactor_config_with_window`（此前 facade 只认 env/TOML 显式值、窗口联动静默失效）。桌面接线：零代码，facade 路径升级即受益；GUI autoCompact 控制器的组级 `auto_compact`（默认 0.85）与引擎新阈值口径天然对齐。Op / EventMsg / 命令面零变化。
> 上一轮审计：submodule `e246299`（main tip；跟踪分支自 develop 切回 main；上一审计 `28c0b9a`）：范围 28c0b9a8..e246299e（5 提交）—— ①**协议面增量**：`Op` 27→28（新增元组形式 `McpElicitationResponse(McpElicitationResponse)`，回执按 request_id 解锁阻塞中的 rmcp 请求）+ `EventMsg` 59→60（`McpElicitation`，MCP server 的人机交互请求：form 收集字段 / link 引导 url）；`McpLifecycleEvent` 宿主互操作通道新增 `Elicitation`（带 oneshot 回执）与 `ToolsChanged`（服务端 `notifications/tools/list_changed` 后的完整工具清单，按注册表现状求差集）两变体。②**执行边界加固**：`tool_exec` 节点承接工具结果预算（原 `AgentThread` 构造期 `with_result_budget` 接线移除，`AgentConfig.result_budget` 字段保留，模型上下文在发送宿主事件后应用）；`background_tasks` 宿主互操作扩容。③**权限求值安全加固**：带 `shell_pattern` 的 Allow 规则命中含未解析 shell 语法（`$` / 反引号 / 重定向 / `{}` / `()` 等）的命令时，glob 命中也降级 `Ask`（glob 不理解 shell 展开，命中 ≠ 已授权）。④**facade 修复**：`build_default_m4` 透传 `[compact].trigger_tokens`（桌面路径阈值配置此前失效）；gated-bundled-plugins 分支合入 main；清除其它产品品牌名 + 下线外部 harness 导入能力。桌面接线：lifecycle 转发器对齐 exec bootstrap 处理两新变体（elicitation 先登记 waiter 再推事件、ToolsChanged 按 `McpTools` 所有权增量同步注册表）、`zhuye_mcp_elicitation_response` 命令 + 前端四层契约（op/event 类型 + ops/events/payloads 样本 + fakeBackend handler）+ IPC 测试（§3.12）；permissions 测试按新契约改写（`escaped_literal_shell_pattern` Allow→Ask + 无特殊字符正向对照）；`op-parity` 门禁变体正则补元组形式。GUI elicitation 面板与宿主侧 TTL 兜底在 `611b20c` 轮闭合（见 §3.12 / §3.42）。
> 上一轮审计：submodule `28c0b9a`（fix/effort-xhigh-ladder tip；基于 develop `70291c4`；上一审计 `73f61e5`）：模型组新增 `auto_compact` 字段（`ModelGroupSection.auto_compact: Option<f64>`，占上下文窗口比例 0.0-1.0）—— **引擎本体不消费**（Option 容忍、builder 零接线），仅作桌面 GUI 自动压缩阈值的持久化位：runtime 自动压缩只认全局 `[compact].trigger_tokens`（固定 token 数），桌面 autoCompact 控制器按「已上报输入 token ≥ 窗口 × 本字段」触发 `Op::Compact`（缺省 None = GUI 默认 0.85；桌面落盘走 serde 重序列化，GUI 私有键会被静默丢弃，故必须进 schema）。桌面接线：`[[model_group]]` 解析/渲染 `auto_compact`（groups.ts）、GroupDetail 高级配置加「自动压缩阈值」百分比输入（空 = 默认 85%）、autoCompact 控制器读组级阈值（越界钳 5%-95%）、设置页全局自动压缩开关移除。Op / EventMsg 与内置工具集合零变化，无新增命令。（2026-11-24 起：该 fix 分支已经 b31b02a6 合入 main，gitlink 漂移风险解除。）
> 上一轮审计：submodule `73f61e5`（fix/effort-xhigh-ladder tip；基于 develop `70291c4`；上一审计 `637eb52`）：effort 菜单精确化 —— 新增 `effort_menu_for_model`：models.dev 收录该模型时把厂商档位词表逐词映射（去重、阶梯升序、`none`/`minimal` 等非阶梯词丢弃）后**原样作为 UI 菜单**，目录未收录回落 `supported_efforts_for_model` 阶梯合成；钳制语义不变（wire 前仍 `clamp_effort_for_model` 线性 min）—— 菜单忠实于厂商声明（qwen3.8 系 `low/medium/xhigh`，不凭空补厂商没声明的 `high`），钳制保守于线性阶梯，职责分离。桌面接线：`zhuye_effort_capability` 的 `supported` 改用菜单函数。Op / EventMsg 与内置工具集合零变化，无新增命令。⚠️ gitlink 指向未合入 develop 的 fix 分支，合入前 `update --remote` 会重置回 develop。
> 上一轮审计：submodule `637eb52`（同分支上一提交）：思考强度阶梯新增 `XHigh` 档（wire 词 `xhigh`，声明序 High < XHigh < Max）—— ①**zhuye-protocol / zhuye-llm**：`ReasoningEffortMirror` 与 `ReasoningEffort` 各加 `XHigh`（serde 显式 `rename=xhigh` 避开 snake_case 的 `x_high`；`From` 桥接同步）；`EFFORT_CAP_TABLE` 增 `("qwen3.8" → XHigh)` 排在泛 `("qwen" → High)` 之前（starts_with 先命中先用），使 qwen3.8 系上限为 XHigh、选 `max` 降钳到厂商顶档 `xhigh`；`ladder_cap` 补 `xhigh` 词表映射（此前 models.dev 的 `xhigh` 被静默丢弃，目录投票取 max 得 `medium` 的反常修复）。②**zhuye-config / zhuye-cli**：`ComplexityRoutes` 加 `xhigh` 字段 + `route_for` 穷尽分支 + 反查表；`FromStr` / `config set model.reasoning_effort` 校验清单 / `doctor` 路由 JSON 同步。桌面接线：`commands/effort.rs` 三处 match 加 `XHigh` 分支 + `parse_effort` 认 `xhigh`；前端 `ALL_EFFORTS` / `/effort` 校验 / ModelsBinding 档位提示纳入 xhigh；`EffortPicker` 显示值改随 capability 生效档。Op / EventMsg 与内置工具集合零变化，无新增命令。
> 上一轮审计：submodule `70291c4`（develop tip；上一审计 `bfa2869`）：缓存用量口径批次（2 提交 38fd69e5 + 70291c4e）—— ①**zhuye-llm**：Anthropic 适配器发射 `ChatEvent::Usage` 前把 cache_read / cache_creation 两段折入 `input_tokens`（`TokenUsage::fold_cache_segments`），使「缓存分段是 input 子集」的不变式成立 —— Anthropic 线缆的 `input_tokens` 不含这两段，原样透传导致 `cached > input`，连带四个问题：缓存命中率算出 > 100%（真实事故 1052%）、`pricing::price` 的 `non_cached` 饱和到 0（新鲜输入按缓存价计费）、`total_tokens` 漏掉缓存段（上下文占用与配额低报）、压缩触发判据只看 fresh delta 而几乎永不触发。②**zhuye-protocol**：新增 `repair_unfolded_cache_segments`（幂等修复历史 rollout 的旧口径记录，特征 = 缓存分段之和 > input）；`SessionStats::cache_hit_rate()` 钳到 `[0, 1]`；`TokenCountEvent` 新增 `turn_total`（additive，逐次调用的 wire 逐字节不变）标记回合收尾补发的**回合累计**事件 —— 它与逐次调用语义不同，一并累计会让会话总量与费用翻倍；双 SDK 类型同步。③**zhuye-rollout**：聚合与导出时按旧口径特征修复历史记录。④**zhuye-core**：回合收尾那条事件标记 `turn_total = true`，逐次调用显式 `false`。桌面接线：reducer 只累计逐次调用事件 + 新增 `tokens.turn` 回合级累计（回合收尾由引擎的累计事件校准）；工作台与检查器的命中率改「本回合」口径并钳制；检查器 Token 构成条四段改互斥（未缓存提示词 = input − 缓存命中 − 缓存写入）；用量面板的会话级命中率同步钳制。详见 §3.6。
> 上一轮审计：submodule `6d238c6`（develop tip；上一审计 `467607c`）：v1.x 可靠性与治理能力批次（feat/zcode-gap-v1x 合入 develop，9 提交，含 main 线的 v0.1.16 发布 bump）—— ①**协议面增量**：`EventMsg` 54→59 变体（`cache_warming` + `stream_recovery_started/anchor_selected/tail_discarded/retry_started`，均为引擎主动推的诊断事件，无对应 Op）+ 协议常量 `MAX_STEER_INPUT_BYTES = 200_000`（`Op::Steer` 输入 wire 字节上限，超限引擎侧拒绝入队）；`RolloutRecord` 新增 `StreamRecoveryDiscarded` / `PromptSnapshot` / `InputDisposition` 三变体（桌面 export 不 exhaustive match，零适配）；Op 27 变体零变化。②**可靠性**：流锚点恢复（SSE 中断从安全锚点重开流、丢弃尾部留痕 rollout 不回放）+ Prompt Snapshot（跨重启保已发送前缀字节，prompt cache 不因重渲染全量失效）+ 输入守恒 ledger（turn 终态显式落盘，崩溃窗口永不静默重放）+ rapid-refill 熔断器 + 空结果防护。③**治理/经济性**：prompt cache 保温（`[cache_warming]` 默认关闭）、工具结果预算（`[tool_results]`，超限落盘 artifacts + 信封替换）、tool-defer 按需加载、stop_turn 级联、strict schema 折叠、cache TTL 端到端透传。桌面接线：TS 协议镜像 +5 事件（payload 对齐 wire）+ 契约样本 +5（三方奇偶门禁 59=59=59 过）；reducer 对 `stream_recovery_started` 发「正在自动恢复」toast（半成品输出被 reset 清空后的显性反馈），其余四事件 no-op 保穷尽；config/Builder 变更全部 `serde(default)` 增量，零适配。
> 上一轮审计：submodule `467607c`（上一审计 `c34c5a1`）：CI 门禁修复批次 —— ①子代理父上下文交接回归修复：v1.12 子线程落独立 rollout 后 submission_loop 历史装配走 replay 分支，首回合 replay 只有 SessionMeta，`preload_messages`（`context_tail` / pass_context_messages 父上下文交接）被整体丢弃 —— 修复为 rollout 无对话记录时用 preload 作种子历史，已有记录维持 replay 口径不叠加；②测试适配：子/孙会话落独立 JSONL 后 sessions 多文件，parallel / subagent_failure / nested 三文件按场景标记与 Fork 血缘定位父会话文件（`[-1]` 字典序口径失效）、resume 目标同步修正；③rust stable 1.100 起 `map_unwrap_or` 进默认告警组，四处机械改写（zhuye-tools approval/gate + plan_approval 的 now_ms / created_at_ms、zhuye-core model_call 上下文组成计量）+ 清理 12 个零引用 workspace 依赖声明（pollster / sled / walkdir / zhuye-audit / browser / cli / eval / git-tools / import / kms / py / shell）；④plan 草稿测试夹具写前兜底重建目录（macOS runner 实测 create_dir_all 成功后数微秒内 fs::write ENOENT，疑与并行 Drop 的 remove_dir_all 竞态相关）。桌面配套：compact 确认 e2e 改逐条扫描全部 info toast（提示词预设入口的相邻 toast 堆叠）。Op/EventMsg 与内置工具集合零变化，无新增命令。

> 上一轮审计：submodule `c34c5a1`（v1.12 三支柱：§3.40；子代理会话落盘+血缘+workspace 继承 c0c41d94/c34c5a1f —— SessionMeta.parent_session_id / Fork.child_session_id / 子线程 JSONL 持久化到 sessions 树，桌面侧栏父下缩进树消费）（上一审计 `86d1dd7`）：上游四修复批次 —— ①配置模型 v2 落地后功能测试断言对齐（dump_config / login / doctor 文案 / 免 key 组判定 / 一键导入读 `[[model_group]]` / cli_modules 报错文案，纯测试层）；②plan 审批回执改可靠广播：`apply_plan_approval_choice` 的 PermissionModeChanged / PlanApproved / PlanRejected 经新增 `fan_out_session_reliable`（订阅者通道满等待容量、单订阅者 5s 上限，而非 `try_send` 静默丢）投递，修 CI 慢管道下 test_A8b 断言落空（行为修复，Op/EventMsg 零变化）；③`zhuye-skills` tar 条目路径统一 `/` 分隔（Windows 上 PathBuf 反斜杠形态令布局探测整链失配，修下游 `cargo test (windows)` 的 marketplace 五连败）；④wasmtime 36.0.20→36.0.22（RUSTSEC-2026-0569/0566/0571/0587）+ xcb 1.7.0→1.7.1（连带 quick-xml 0.30 消失，RUSTSEC-2026-0194/0195）。桌面配套：本仓 wasmtime pin 同步 36.0.22，视觉 surfaces 用例超时 30s→90s（Windows runner 冷启动挂载 settings v3 十四分区超 30s，ubuntu/macOS 无此压力）。Op/EventMsg 与内置工具集合零变化，无新增命令。

> 更早轮次：submodule `8da90e5`（上一审计 `0d51379`）：上游 0.1.16 门控型 bundled 插件基建 —— `zhuye-plugin::bundled`（`BUNDLED_PLUGIN_DEFAULTS` 表 + `bundled_plugin_enabled` / `bundled_tool_gates` 判定）+ `[plugins].disabled_plugins` 配置键（显式禁用 > 显式启用 > 默认开关；默认开 web-search / notebook，默认关 verify-hooks / lsp / goal-queue）+ 新增 `plugins/{lsp,notebook,verify-hooks,web-search}` 插件定义；另 `zhuye-kms` 从 abilities 归位 integrations（纯移动，桌面 Cargo.toml path 已随之改）。桌面配套接线：启动装配走 `register_builtin_tools_with_gates`、设置保存后 `apply_bundled_tool_gates` 差量同步共享工具表（web_search / notebook_edit register/unregister）、verify-hooks 门随线程构造注入 hook engine、lsp 手动开启在命令边界对禁用态显性报错、`zhuye_toggle_plugin` 语义对齐 CLI（bundled 停用写禁用表 / 启用清禁用表）；设置页 PluginsEditor 补 `disabled_plugins` 按行编辑。Op/EventMsg 零变化，无新增命令。

> 最早轮次：submodule `0d51379`（完整 SHA `0d513790`；上一审计 `9cab0469`： `f5edab5` ∪ `feat/browser-plugin` 变基 tip）：模型组 `[[provider_group]]` schema/builder 装配 + `active_provider` String 化（env / `[active]` 均可点名组 id）+ anthropic `list_models`（`GET {base}/v1/models`，`model = "free"` 与 `zhuye models list` 对 anthropic 格式端点自此可用），桌面配套「模型组」统一设置页与 Composer 组切换，详见 §3.37。其上：上游 `34e19acf` 引入 `zhuye_llm::models_dev` models.dev 社区目录 —— 窗口 / 输出上限 / 视觉 / 思考档位四维能力，跨厂商投票 + 兜底链 + 内嵌快照 + 24h 磁盘缓存，级联进 `context_window_for` / `output_budget` / `reasoning_effort`，策展静态表优先、目录只填空缺；桌面配套 `zhuye_lookup_model_abilities` 命令 + 模型列表四维标签 + 一键填充最大上下文 + 视觉降级警示/确认弹窗 + provider `max_tokens` 表单，详见 §3.36。更早 `29aa9ad`：`ce57058` 回归测试之上上游 CI functional 套件（test_A8b_plan审批_工具路径全链路）证伪「非 Plan 模式调 ExitPlanMode」守卫 —— 该路径是被测试钉住的合法工作流，且 plan 审批走独立 PlanApprovalGate 永远人工弹窗、不经 approval policy 自动批准，守卫回退（历史保留注释）；另修 main 上预存 CI 红项：single_turn.rs 的 redundant clone 与 COVERAGE.md 计数过期。桌面配套：workspaces/tests.rs fmt、视觉基线重生成（WorkspacesView 新增移除按钮/已移除分区）。更早 `ce57058` 补齐组合穷举回归测试，见 §3.32。其上 `feat/browser-plugin`（f064c1cd 变基为 306dbc1d）新增 `zhuye-browser` crate + `plugins/browser`（F39 受控浏览器）—— 非 Op/EventMsg 变更，能力面为独立 MCP server 二进制 + 桌面显示通道（`zhuye_browser_*` 命令 + `zhuye_browser_frame` 事件），矩阵已补行（§3.38）。Op/EventMsg 与内置工具集合比对仍零变化。）


## 阅读约定

| 记号 | 含义 |
|---|---|
| ✅ | 已接线：命令存在 + 前端有消费面 |
| 🟡 | 部分接线：能看到一部分，缺细节或缺配置面 |
| ❌ | 未接线：基座有能力，GUI 用不到 / 看不到 |
| ⛔ | 有意不接：本质是 CLI / SDK / 服务端专用，无 GUI 类比 |

---

## 1. 能力总览

| 能力族 | 核心 crate | 关键 API | GUI 状态 |
|---|---|---|---|
| 协议 Op / EventMsg | `zhuye-protocol`（`crates/protocol/protocol`） | `Op`（30 变体含 `QueryPlugins`）/ `EventMsg`（66 变体含 `PluginsConfigured` / `PluginState`） | 🟡 28 个 Op 有桌面命令/服务接线，另 2 个是远程工具协议专用；66 个事件均由 GPUI reducer 穷尽匹配（含 `WorkspaceChanges` / `PluginsConfigured` / `PluginState`）并与 `tests/contracts/events.json` 保持三方奇偶。`ReviewDecision::ApproveEdited` 已接入内联 JSON 参数修订提交（§3.54 / §3.61） |
| 线程运行时 | `zhuye-core` | `AgentThread` / `AgentConfig` / `TurnHandle` | 🟡 权限解析器已接线（§3.1）；运行态覆盖缺口见 `tests/RUNTIME_COVERAGE.md` |
| LLM / Provider | `zhuye-llm` | `ModelRegistry` / `CredentialPool` / `RoutingPolicy` / `output_budget` / `reasoning_effort` / `models_dev` | 🟡 plans / quota、凭证池健康度、自适应输出预算、`max` / `ultra` 档位与按模型钳制已接线；**models.dev 四维能力（窗口/输出/视觉/思考）经目录补齐并展示**（§3.33）；配额窗口经 `quota-state.json` 跨重启恢复（§3.42）；冷却原因在核心内不公开 |
| 计价 | `zhuye-llm::providers` | `pricing_table` / `pricing_for` / `RateCard` | ✅ 费率卡直接读核心公开费率表（develop 收编;桌面反解 shim 已删） |
| 可靠性与治理（v1.x） | `zhuye-core` / `zhuye-llm` / `zhuye-tools` | 流锚点恢复 / Prompt Snapshot / 输入守恒 ledger / cache warming 调度器 / 结果预算 / tool-defer / rapid-refill 熔断 | 🟡 恢复启动 toast 已接线，保温 / 恢复审计事件类型层已接、无独立消费面（§3.41）；功能面默认关闭或引擎内部自愈，无配置 UI |
| Autopilot | `zhuye-stream::autopilot` | 配置/历史持久化 + 到期判定 + `fire_if_due` 闭环 | 🟡 桌面后台驱动已接线，指定 agent 经 side-channel 执行；历史终态关联存在并发错配风险，见 `tests/RUNTIME_COVERAGE.md` |
| 侧通道 | `zhuye-core::side_channel` | `SideChannelDriver` / `SideChannelRegistry` / `Op::Start\|Cancel\|QuerySideChannels` | ✅ **引擎原生执行**(develop WP9 收编):driver 经线程工厂注入,命令走协议三 Op,事件三变体全接线(reducer + 视图订阅);registry 进程级共享,跨会话 rebind 存活 |
| 媒体 / Computer Use | 桌面自有实现（`xcap` / `enigo` 直接依赖） | `ComputerBackend` / `RealComputerBackend` / `screenshot_base64` / `execute_computer_use` | ✅ 截图与键鼠执行面已接线 + GPUI 媒体页（`ui/telemetry/media_tab.rs`）；上游 `zhuye-computer-use` crate 是**上游零消费**的插件形态抽象（`real` feature 默认关），桌面按 GUI 需求自有实现（登记口径见 §3.52） |
| 权限 | `zhuye-permissions` | `FilePermissionStore` / `StorePermissionResolver` / 回合审批策略 | ✅ 三层 store 已挂载；Settings 与 Permissions 页支持规则 `tool_glob` + `resource_glob` 增删与查看，会话可独立选择审批策略及 Plan 工作模式 |
| 配置 | `zhuye-config` | `ZhuyeConfig`(~40 段) / `ConfigWatcher` / `ConfigDiff` / `[context_windows]` / `[prompt_guard]` / `[sanitize]` | 🟡 结构化表单覆盖大部分 + **配置位置 / 分析健康度**（§3.15）；上下文窗口、思考强度、prompt guard 与输出脱敏随配置生效；动态模型（`model = "free"`）解析出真实 id 后上下文窗口覆盖表按最终模型重灌（§3.42）；热重载差异判定随上游 `ConfigDiff`，构造期快照的段变更即对当前会话重绑（§3.42）；**provider 段 `max_tokens` 表单已补**（§3.33），但 guard / 窗口明细仍没有专属配置面 |
| 思考强度 | `zhuye-llm::reasoning_effort` | 按模型族与端点描述支持档位 / 拒绝后逐级降档 / **models.dev 目录档位映射** | ✅ Composer 与 Models 页共用 `zhuye_effort_capability`，只提供可用档位并显示实际生效值；静态表未收录的新模型由目录档位投票补档（§3.33） |
| 模型清单发现 | `zhuye-config::discovery` / `zhuye-llm::model_catalog` / `zhuye-llm::models_dev` | `resolve_model_spec` / `fetch_catalog` / `pick_free_model` / `FreeModelRules` / `abilities_for` | ✅ `model = "free"` 解析成真实 id + **`[model_discovery]` 可配** + 模型列表标注免费（§3.24）+ **models.dev 目录补四维能力**（§3.33） |
| MCP | `zhuye-mcp` | `McpConnectionManager` / registry | ✅ 观测 + **增删 + 精选 catalog + 资源/prompt 浏览**（§3.12 / §3.16）；**elicitation 宿主互操作全链路已接**（TTL 兜底 + GUI 表单/URL 面板，§3.12）；用户配置与**插件自带 MCP（`new_plugin_mcp_manager` + `McpToolsSync` 串行对账）**统一进工具注册表与 MCP 管理视图/资源 prompts 列举（§3.55） |
| LSP | `zhuye-lsp` | `LspConnectionManager` / `DiagnosticRegistry` | ✅ 启停 + 预热 + **诊断可见**（§3.10）；`lsp` 工具经 runtime 来源权限 floor 注册（§3.42） |
| 工具注册表 | `zhuye-tools` | `register_builtin_tools` / `ToolRegistry` / `Sanitizer` / `WorktreeCoordinator` / `LoopGuard` / `checkpoint_tool` | ✅ 与上游共用 25 个核心内置工具清单（原 `EnterPlanMode`/`ExitPlanMode`/`PlanWrite` 迁入 `PlanModePlugin`），桌面注入 AST；工具列表、worktree 状态、checkpoint 与循环失控守卫随运行时生效（§3.16）；输出脱敏读 `[sanitize]` 段（§3.42）；审批路由由 `Tool` trait 声明（`RiskLevel::High` 强制显式审批、`Deny` 统一拦截，引擎内自动生效）；外部来源工具（MCP / LSP / 会话笔记 / skills / `call_<role>`）统一经上游权限 floor 与定义扫描注册（§3.42） |
| 注入防护（F01） | `zhuye-sanitize` | `PromptGuard` / `GuardStats` / `Op::QueryGuardStats` / `EventMsg::GuardStats` | ✅ 默认开启（设置「提示注入防护」开关）；工具输出 Block/Review 在消息流渲染 🛡 注入徽标；外部工具定义注册期扫描由引擎侧 fail-closed 执行 |
| Hooks | `zhuye-hooks` | `HookEngine` / `HookEventKind`(12) | ✅ 当前引擎注册表与启停 + **事件类型与可用决策**（§3.16）；未注册的内置项需先在配置中启用 |
| Skills | `zhuye-skills` | `SkillsCatalog` / `scan_skills_dirs` / `merge_bundled` | ✅ 与运行时同源（§3.2）；支持 GitHub 与 `skills.sh` 生态多路镜像加速下载（`services::skills_accel`）+ 安全供应链扫描与候选审批流（§3.54 / §3.55） |
| 记忆 | `zhuye-memory` | `MemoryStore` / `retrieve_relevant` / `Consolidator` | 🟡 CRUD + 路径对齐（§3.9）+ **分段视图 + 注入预算**（§3.15）；后台记忆整理任务已接线（§3.42）；agent 侧 `memory` 工具已注册（§3.42）；相关性排序仍不可见；`preference` 工具已注册且审批面已接（§3.42） |
| 会话笔记 | `zhuye-notes` | `NoteStore` / `FileBackedNoteStore` | ✅ 只读面已补（Memory 视图 §3.3）；`add_session_note` 工具经 runtime 来源权限 floor 注册（§3.42） |
| 恢复 | `zhuye-recovery` | `SubagentRegistry` / `ActiveFileRecovery` | ✅ **已完成的子代理调用**可查（§3.15）；活跃文件恢复仍需消息历史 |
| 提示词 | `zhuye-prompt` | `PromptLibrary` / `PromptSet` / `split_spec` / `catalog`（v1.7：工具×模型两级目录 + auto 匹配） | ✅ 层列表 + 重扫 + **生效正文**（§3.8）+ **两级菜单（工具 → 模型变体）**（§3.8） |
| 压缩 | `zhuye-compact` | `Compactor` / `CompactReport` | ✅ 次数 / 节省 token + **逐次明细**（§3.7）；摘要请求复用主对话 prompt cache（compact 主前缀槽，§3.42） |
| Rollout / 会话 | `zhuye-rollout` | `replay` / `to_markdown` / `session_stats` / `all_model_usage` | ✅ |
| Telemetry | `zhuye-telemetry` | model-io + **span 日志** | ✅ 两面都已接线（§3.4）；子代理与压缩摘要的模型调用进会话 model-io（§3.42） |
| 子代理 | `zhuye-subagent` | `SubAgentSpec` / `SubAgentFactory` / `Op::Interrupt.child_id` | ✅ 运行态可见与取消、**agent 侧 `call_*` 已注册**（§3.14）+ **spec 可编辑**（§3.16）；`mode=async` 异步派发引擎侧自动生效，spawn 与终态主动推送 `SubagentStatus`、子代理工具步骤折入活动分组、审批弹窗展示来源子代理徽章、底栏「子代理」按钮联动胶囊面板（§3.45） |
| Agent 定义 | `zhuye-agent-def` | `AgentDefinition` / `source` | ✅ 含 v1.6 `source` 字段语义 + **活跃 agent 可切换**（§3.9） |
| 目标模式 | `zhuye-protocol` + `goal-mode` 内嵌插件 | `GoalModePlugin` / `zhuye_protocol::{GoalState, GoalStatus, GoalVerdict}` | ✅ enter/exit + **状态快照读口**（`GoalController::snapshot()`，`zhuye_goal_snapshot` 命令 + 徽标 tooltip + 投影校准，§4.1）；`goal` 工具与控制器迁入 `GoalModePlugin`（`max_turns` 支持热重载重挂而不重绑线程，`queue` 保留在 `goal-queue`）（§3.42 / §3.61） |
| 任务 / 团队 | `zhuye-task` | `TaskManager` / `TodoWriteTool` | ✅ CRUD + claim + **产出 / 停止 / 释放**（§3.11）+ **agent 侧任务工具**（§3.14）；**todo 清单已展示**（§3.18），清单回灌已由上游闭合（§3.18）；**coordinator 模式已接线**（worker worktree 隔离 + scratchpad 笔记工具，§3.42；暂无专属配置面，经高级 TOML 配置） |
| 讨论 | `zhuye-discussion` | `DiscussionOrchestrator` | ✅ 顺序和并发讨论可运行，实时事件、失败与取消终态、历史筛选、取消入口和 transcript 持久化已接线 |
| 流水线 | `zhuye-pipeline` | `Pipeline::from_toml` / `PipelineReport` | ✅ shell 节点可执行；桌面适配层透传自定义模板输入并保留失败传播 |
| 插件 | `zhuye-plugin` / `zhuye-wasm` | `PluginManager` / `PluginManifest` / Wasm Hook + Tool / `BUNDLED_PLUGIN_DEFAULTS` 门控 / `PluginProfile` | ✅ **23 项默认内置插件**全接通（含 `plan-mode` / `goal-mode` / `smart-prompt`）+ **`Standard` / `Pure` 预设切换与 `PluginsConfigured`/`PluginState` 实时能力摘要（Marketplace `Plugins`）** + **官方 5 款 Release 独立二进制插件（`kms`/`shell`/`git-tools`/`computer-use`/`memory-distill`）一键多路加速下载・SHA-256 校验与自动启用重载** + **`memory-distill` 端侧 GGUF 模型（`hf-mirror.com` 故障转移）下载绑定** + `.tar.gz`/`.tgz`/`.zip`/目录本地导入 + **Marketplace 添加/删除/刷新/GitHub Topic 发现** + 插件自带 MCP 全生命周期接入；支持 `[plugins.config]`/`user_config` 动态表单、`PluginUiHints` 插槽提示与 WASM hook/tool（§3.54 / §3.55 / §3.61） |
| 沙箱 | `zhuye-sandbox` | `OsSandbox` / `detect_backend` | ✅ 有效状态在状态栏可见（§3.5）+ **开关真正生效**（§3.19，每轮协议策略） |
| BM25 | `zhuye-bm25` | `rank_lines` / `tokenize` | ✅ GUI 搜索可选 **BM25 相关性**（§3.16，与 agent 的 grep 同款） |
| 浏览器控制（F39） | `zhuye-browser`（收编上游 `zhuye-browser`）+ `browser-ipc` / `browser-host` + `@playwright/cli` 协同 | `BrowserActuator` / `BrowserViewerTabDriver` / `CefSidecarEngine` + `ExternalCdpEngine` / 13 项进程内原生 `browser_*` 工具（含 `browser_playwright`） / `plugins/browser` | ✅ 桌面进程内原生 **13 大浏览器工具（`tabs/navigate/snapshot/interact/screenshot/eval/console/network/wait/emulate/storage/route/playwright`）与 UI 共控同一实例**：多标签 + `Parked` 保活与操作自动唤醒、OOPIF 子帧与 Shadow DOM 穿透、`Session Lease`、`USER_TAKEOVER`/`USER_STOP`、零 Base64 推流与 macOS `IOSurface` 零拷贝、`CefSidecarEngine`（`--features cef-osr`）+ 本机 Chrome CDP 自动回fallback、独立 Release 分发（多路国内镜像代理 + SHA-256 + 离线 `.tar.xz` 导入）、Playwright CLI 一键同步（`.trace` / 60fps 视频 / Codegen / Firefox & WebKit / `--cdp` 附着）与 URL/下载/上传安全策略；仍保留 `DevToolsActivePort` 供旁路 `plugins/browser` 与 `DevTools` 一键调试 |
| AST | `zhuye-ast`（`lang-all`） | `LanguageGrid` / `list_languages` | ✅ 已启用 `lang-all` 全部 24 种 tree-sitter 语言语法树网格，由 `services::runtime_status::list_ast_languages` 暴露并于设置「行为」页（`sections_ast`）展示（§3.55） |
| 配置分析 | `zhuye-config::analytics` | `status_line` / `Health` | 🟡 设置页显示配置路径与分析状态；watcher 健康度不可见 |

---

## 2. 有意不接线（⛔）

| 能力 | 原因 |
|---|---|
| `zhuye-exec::serve` stdin JSONL 循环 | 服务端模式；桌面端是宿主而非客户端 |
| `Op::RegisterTools` / `Op::ToolExecutionResponse` | 远程工具协议要求客户端侧执行器进程 |
| `EventMsg::ToolExecutionRequest` | 同上 —— 桌面端不注册远程工具 |
| `zhuye-py` Python 绑定 / `zhuye-cli` 参数解析 | 无 GUI 类比 |
| `zhuye_stream::postgres_session` / `sse_redis` | 多租户服务端会话存储 |
| `zhuye-core::eval` | 测试/评测 harness，非用户面 |
| `zhuye-eval`（独立 crate：断言库 + LLM judge + 批量 runner） | 与上一行的 `zhuye-core::eval` 是**两个不同 crate** —— 上游仅自带 `bin/zhuye-eval-score` 自用、全仓无消费者；质量评测无 GUI 类比 |
| `zhuye-ast` `search` / `replace` / `rename_symbol` | 上游 P0 未实现，仅 `list_languages` 可用 |
| `zhuye-integration::WebhookNotifier` | 上游 stub，无 GUI 配置面对应 |
| `zhuye_list_shell_sessions` | 桌面端**本地**诊断命令（列后端 shell 进程注册表的**当前活动**会话 id）。Terminal 视图自己就持有这批会话的状态并渲染成页签，比再查一次后端更准 → 界面用自己的状态即可 |
| 远程控制器入口（`RemotePageView`） | 受控隐藏（[docs/plans/ssh-remote.md](plans/ssh-remote.md)）：宿主机 `services::connect::remote` 与 `NavRoute::Remote` 保留编译与测试接线，前端导航与设置入口暂不开放，待真机 SSH 全链路验证完成后解禁 |

---

## 3. 缺口闭合台账

各条目的完整「问题 / 修复 / 取舍」论证见 git 历史与对应轮次的变更日志条目；此处保留台账与关键落点。

### 3.1 权限层接线（安全行为分叉修复）

CLI 三层权限 store 桌面端此前未挂载（deny 规则被静默忽略）→ `src-tauri/src/state/permissions.rs` 按 CLI 同构装配三层链式 store + `HeuristicYoloClassifier`；`zhuye_list_permission_rules` + Settings → Permissions「生效的权限规则」只读列表。

### 3.2 Skills 列表与运行时对齐 / skills.sh 市场

桌面手写扫描与运行时两处分叉（目录不同 + 漏内置技能）→ `zhuye_list_skills` 改用核心 `scan_skills_dirs` / `bundled_skills`，DTO 补 `bundled` / `whenPaths` / `version` / `body` / `pluginId`，UI 标注「内置」徽标。

加载链目录收敛到上游唯一出口 `zhuye_config::default_skill_dirs`：`<ws>/.zhuye/skills` → `<ws>/.agents/skills` → `~/.zhuye/skills` → `~/.agents/skills`（顺序即同名优先级）。两个 bootstrap（zhuye-exec / zhuye m4）与 GUI 列表、运行时 `Op::RescanExtensions` 全部消费同一份清单，不重启即生效；`.agents/skills` 是业界通用 agent 目录约定（业界通用约定），属「路径只经 paths 取」红线的说明性例外（非烛夜私有目录，不走 `ZHUYE_HOME` 重定向）。GUI 已装列表按 path 给 `.agents` 来源打徽标。

skills.sh 市场（搜索 + 安装）GUI 全接通：搜索 API 需 Vercel OIDC 认证故不可直调，改用其**公开 sitemap** 建全量本地索引（`~/.zhuye/cache/skills-market.json`，24h TTL，失败降级旧缓存）；安装走 GitHub codeload tarball 整目录提取（skills.sh 生态的技能在 `skills/<name>/` 子目录且带 scripts/references 附属文件，此前只拉仓库根单 SKILL.md 的 `zhuye_install_skill` 对该生态失效）。三条命令 `zhuye_search_skill_market` / `zhuye_install_skill_from_market` / `zhuye_refresh_skill_market_index` 由上游 `zhuye_skills::{directory, marketplace}` 承载，装到用户级 `~/.zhuye/skills/`；搜索结果带 `source`（owner/repo）与 `official`（第一方厂商）来源标签；安装含 zip-slip 防护 / 跳符号链接 / 装前 supply_chain 扫描 / staging 原子替换。原 `zhuye_install_skill`（单仓直装）保留为 UI 高级入口。

### 3.3 会话笔记只读面

笔记链路只有写没有读 → `zhuye_list_session_notes` / `zhuye_list_note_sessions` + Memory 视图「会话笔记」面板。

### 3.4 Span 日志（trace 树）

Traces 只读 model-io，turn → model → tool 父子链不可见 → `app-core/src/traces.rs` 新增 `list_span_log` / `read_span_log`（树深度推导，父链缺失与成环防护）+ Traces 视图「Span 树」标签页。

### 3.5 OS 沙箱有效状态

设置开关看不到实际是否生效 → `zhuye_sandbox_status` + 状态栏徽标（口径在 §3.19 重做为每轮协议策略）。

### 3.6 Token 计算做深（模型级用量 + 计价可解释）

只有「最后一次调用」快照 → `TokenSnapshot` 增 `byModel` / `sessionTotal`；Inspector / `/usage` 视图扩展；费率卡经 `app-core/src/pricing.rs` 反解核心静态费率表（该 shim 已在 §3.25 退役，直接读核心公开费率表）。

**缓存命中率口径（v1.x 修正）**：工作台与 Inspector 的「**本回合**缓存命中率」是回合级口径（`tokens.turn` = 本回合逐次调用的累计 `Σcached / Σinput`），右侧用量面板的「缓存命中率」是会话级口径（后端 `zhuye_session_stats` 的 token 加权累计）—— 两个口径各标各的，不用「平均」这种跨口径词；一律钳到 `[0, 100%]`。上游配套修正（zhuye-agent `develop`）：Anthropic 线缆的 `usage.input_tokens` 不含 cache_read / cache_creation 两段，适配层上报前折入，使「缓存分段是 input 子集」的不变式成立；引擎回合收尾补发的**回合累计** `token_count` 由 `turn_total` 标记，消费方只累计逐次调用的事件 —— 否则会话总量与费用翻倍。

### 3.7 逐次压缩明细

Inspector 只有一行 hover 摘要 → `CompactionStats.records` 逐次明细（封顶 50 条）+ 可展开列表（策略 / 前 → 后 token / 节省量）。

### 3.8 提示词选择与预览

`/prompt` 与设置页选择器（ZhuYe 默认 / 智能选择 / 手动方案 + 共享默认 + 恢复跟随）；面板展示生效方案、回落原因、系统文案与工具描述；会话覆盖随 rollout 恢复。**会话创建时选择入口**（v1.12 引入，**v1.7(submodule) 两级化**）：composer 底栏空会话态提供「提示词」pill —— `prompt_list.groups` 驱动的**两级菜单**（一级工具名 Claude Code / Codex / Kimi / Qwen / Gemini CLI / DeepSeek / GLM / Grok / MiniMax，二级模型变体如 `claude-code-opus-4.6`；单变体组为一级叶项，旧引擎无 groups 平铺回退），顶部固定跟随默认 / 智能匹配模型；选择存 per-session localStorage（`'new'` 键随会话 id 转正），bind 时 `syncSessionPromptSelection` 恢复该会话选择 —— 会话内提示词恒定（入口即消失），保证供应商 prompt cache 命中。引擎侧「智能匹配模型」在两级目录（`sources.json` `tools` 段，26 份英文策展变体内嵌 `prompts/tools/`）按模型 spec 匹配：精确型号 > 最长家族前缀，命中按 default → 家族层 → 变体三级叠加。

### 3.9 活跃 agent 接线（Agents 视图死胡同 + 记忆路径对不上）

桌面硬编码 `"desktop"` 导致 `~/.zhuye/agents/*.md` 定义永远找不到、记忆写读路径分裂 → `src-tauri/src/agent_state.rs`：活跃名由 `~/.zhuye/desktop.json` 决定（缺省 `"default"`，与 CLI 共用定义与记忆目录）；记忆路径经核心 `zhuye_memory::resolve_path`；旧目录一次性迁移；`zhuye_get/set_active_agent` 切换后重放重绑。

### 3.10 LSP 诊断（Problems）

诊断只进核心被动缓存 → `zhuye_lsp_diagnostics(path)`（只读，不主动 pull）+ `LspStatus.diagnostics` 聚合 + Files 视图 Problems 面板（随文件打开轮询刷新）。

### 3.11 任务产出 / 停止 / 释放

任务板只读 → `zhuye_get_task_output`（不阻塞）/ `zhuye_stop_task` / `zhuye_release_task`（守卫与动作同核心 `TaskStopTool` / `TaskReleaseTool`）+ 行内按钮与详情抽屉。核心 `TodoWriteTool` 工具本身实装，占位的只是 `manager` 字段。

### 3.12 MCP 服务管理

GUI 只能观测，加 server 要手改 config → `commands/mcp.rs` 四命令：`list_mcp_servers`（含运行状态与失败原因）/ `mcp_catalog`（核心精选 catalog）/ `upsert` / `delete`（经核心 `mcp_server_configs()` 编译校验，非法不落盘，运行时起停复用 `bootstrap_mcp` 同款路径）；Collaboration 视图 McpManager 面板。

**宿主互操作**：lifecycle 转发器（`mcp.rs::spawn_mcp_lifecycle_forwarder`）与 exec bootstrap 同款处理四个变体 —— `Elicitation`（先登记 waiter 进 agent 生命周期唯一的等待表（thread_factory 装进线程 `approval_context`，插件挂载级 manager 同表共享；rebind 清空重建）再推 `mcp_elicitation` 事件；broadcast 无订阅者时立即 cancel 不杀循环，有订阅者则起 TTL 兜底任务（默认 300 秒，`ZHUYE_MCP_ELICITATION_TTL_SECS` 可覆盖），到期未裁决按 `cancel` 了结，rmcp 请求不会永久挂在连接上）、`Started` / `ToolsChanged`（按 manager 最新快照对账注册表：消失的反注册、新增绑活连接注册；对账先于 `McpServerStarted` 发出，事件里的清单即注册表现状；插件挂载级 manager 工具不经注册表，只记日志）与 `Failed`。MCP 工具以 `ToolSource::Mcp` 注册并套权限 floor —— tool-defer 目录、`deferred_call` 展开、外部来源标注与工具搜索标签都按该来源识别。回执经 `services::agent::mcp_elicitation_response` 提交 `Op::McpElicitationResponse`，由线程提交环路路由回等待表的 waiter。

**GUI 面板**（`ui/conversation/takeover_elicitation.rs`）按 `McpElicitationKind` 逐字段渲染：表单模式收集文本 / 掩码 / 数值 / 布尔 / 单选与多选枚举，必填缺失或数值非法时不放行并给出对应提示，回执 `content` 为 `{字段名: 值}`；URL 模式提供「打开链接 / 完成 / 拒绝」。

### 3.13 插件管理

只能看 slash 命令，启停卸载要手改文件 → `commands/plugins.rs`：`list_plugins`（启用状态与运行时同源）/ `list_marketplaces` / `toggle_plugin`（`reload_plugins` diff 同步，不打断会话；上游 0.1.16 起语义对齐 CLI —— bundled 门控插件停用写入 `disabled_plugins`（默认开插件仅移出 enabled 是 no-op），启用同时清禁用表，并即时差量同步工具门）/ `uninstall` / `install`（经核心 `PluginManager`，含 manifest 校验）；PluginsPanel + 设置页 PluginsEditor（`enabled_plugins` / `disabled_plugins` 两个按行编辑的 textarea）。

### 3.14 工具注册表补齐（agent 侧「能不能用」的关键缺口）

桌面此前只有 15 个基础工具，缺任务 / 会话笔记 / 子代理三族 → `state/subagents.rs`：`register_task_tools`（进程级）、`register_note_tool`（每会话）、`bootstrap_subagents`（按 CLI 口径合并 spec + 注册 `call_<role>` + 补进 always-on 可见集）；注册表测试断言在册。

### 3.15 运行时状态可观测（S 级批量）

四项只读面落 `commands/runtime_status.rs`：凭证池健康度（`healthy_clients()` 反推冷却数，原因核心不公开不编造）、已完成子代理调用（`SubagentRegistry::snapshot()`）、记忆分段与注入预算、配置位置与分析健康度。AST 语言网格**有意不接**（桌面未启用任何 grammar，列表恒为空，属独立构建决策）。

### 3.16 worktree / MCP 原语 / 子代理 spec / BM25 搜索 / Hook 事件

| 能力 | 命令 | 落点 |
|---|---|---|
| worktree 状态 | `zhuye_list_worktrees` | Git 视图 Worktrees 面板（`isolated` / `stranded` 标注丢工风险） |
| MCP 资源 / prompt | `zhuye_list_mcp_resources` / `zhuye_list_mcp_prompts` | McpManager 折叠区（直问 rmcp peer，与核心工具同源） |
| 子代理 spec 编辑 | `zhuye_{list,get,save,delete}_subagent_spec` | Agents 视图子代理页签（编辑原始 md，写前核心校验非法不落盘） |
| BM25 搜索 | `zhuye_search_files` 增 `rank` 参数 | Search 视图排序切换（k1/b 与核心 grep 逐字一致） |
| Hook 事件类型 | `zhuye_list_hook_events` | Hooks 视图可挂载事件折叠区 |

### 3.17 Pipeline 配置编辑 + 安全扫描

Pipeline 只能跑不能编 → `zhuye_validate_pipeline`（校验走核心 `Pipeline::from_toml`，与实际运行同一路径）+ `list/save_pipeline_config`（写前校验非法不落盘）+ Collaboration 编辑器（防抖实时校验）。安全扫描：审计初稿误判「上游 stub」，核实为真实实现 → `zhuye_run_security_scan`（`spawn_blocking`，30s 超时）+ Settings 安全扫描卡片。

### 3.18 agent 的 todo 清单（`TodoWrite`）

前端纯消费：`TodoWrite` 工具产出的 `metadata.todos` 经 reducer 采集（仅 `toolName === 'TodoWrite'` 采信，整体覆盖）+ Inspector TodoPanel 渲染；上游回灌已闭合（v1.7 `todos_slot` 共享槽 + `pre_loop` 注入 `## Current Todo List` 段）。

### 3.19 OS 沙箱开关真正生效（此前是死旋钮）

三条来源（配置 `[sandbox].os_level` / 协议每轮覆盖 / env）桌面一条都没接，配置写 false 也没用 → `app-core/src/sandbox.rs` 纯函数唯一事实源（`normalize_os_level`：`None` → 基线开启；env 优先于配置）+ `state/submit.rs::stamp_sandbox_policy` 每轮在 `Op::UserInput.thread_settings.sandbox_policy` 盖章（**无条件覆盖**客户端传值——沙箱是安全设置）+ 配置归一恒写有效值 + 状态口径与工具同构造器（env 覆盖如实标注 tooltip）。上游 schema v1.7 改 `Option<bool>` 后原始 TOML 嗅探 workaround 已移除；后续桌面补齐 `[sandbox].protect_git` 与 `FullAccess` 按需放开 `.git` 写入（§3.44），并如实报告 `UntrustedGate`（模型命令门控）在 `os_level = false` 时仍生效的状态，避免「直通 Passthrough」误导。

### 3.20 「有命令无界面」的三处漏网（反向审计）

拿「命令存在 + 前端有消费面」双标准反扫全部 182 个后端命令：**零死命令**；12 个前端包装无界面消费，逐个核实后——`set_dock_badge` 假阳性、Markdown 转录导出与更新检查为真缺口并已接线（命令面板「导出当前会话(Markdown)」+ 新建 `UpdatesSection.tsx`）、team 编辑见 §3.22、allowlist 改写见 §3.23、shell 会话列表归入 §2 有意不接。

### 3.21 两条「有类型无渲染」的事件（`plan_step` / `plugin_loaded`）

reducer 有 case 但 `return {}` → `plan_step` 按 `index` 就地更新/追加（Plan 视图「执行进度」清单）+ `plan_ready` 到达清空；`plugin_loaded` 记进程级 `loadedPlugins`（同 id 覆盖）+ Plugins 面板「运行时已挂载」列表。

### 3.22 团队可建可改可删

加团队只能手写 JSON → `TeamEditor.tsx`：团队面板（列表 + 编辑 / 删除 + 表单成员行增删）；口径与核心对齐（`lead_agent_id` 前端推导 `team-lead@<name>`、名字规则同 `validate_team_name`、`SystemTime` JSON 形态订正 TS 类型错误）。

### 3.23 「始终允许」写进核心权限层（消灭桌面端私有第二套真值）

桌面端私有 `approval_allowlist.json` 与核心权限层功能重复且不可见 → **不接旧机制，改写它**：`zhuye_add_permission_rule` 追加到 `~/.zhuye/permissions.toml`（CLI/GUI 共用，resolver 每次评估重读即生效）；审批弹窗第四动作「始终允许…」；授权范围刻意保守——Bash 整条命令精确匹配（不用首词通配）、只读工具整体放行、写类工具不给按钮（规则模型无路径维度）。

### 3.24 模型清单发现（`model = "free"` 跨模型降级链接线）

上游 v1.7 R3 动态模型 id 桌面三处断点（同步解析拿占位串 / app-core 镜像函数脱节 / 协议缺 `spec_fallback`）→ `state/agent.rs::resolve_model_spec_with_discovery` 统一入口（静态同步、动态走清单发现、失败如实上报）；`install_agent_thread` 改 async，registry 延迟到解析完成才发布；热重载失败保留旧 model 进 `degraded_reason`；前端 `spec_fallback` 变体 + `[model_discovery]` 配置面 + 模型列表免费标记 + 数组字段直接写字面量修复二次编码。

### 3.25 submodule develop 重叠收敛（app-core 九模块切换上游单一事实源）

| app-core 模块 | 处置 |
|---|---|
| `paths` | 删除 → `zhuye_config::paths`（同名 1:1，上游多 getpwuid 兜底） |
| `actor` | 删除 → `zhuye_task::Actor` |
| `squad` | 删除 → `zhuye_task::squad`（上游修 created_at 丢失 / NotFound 映射） |
| `autopilot` | 删除 → `zhuye_stream::autopilot`（真实 cron 到期 + `fire_if_due`） |
| `pricing` | 删除 → `zhuye_llm::providers` 公开费率表（反解 hack 退役） |
| `kms` | 删除 → `zhuye_kms`（API 逐字一致） |
| `activity` | 收缩为再导出垫片 → `zhuye_telemetry::activity`；桌面留 `ActivityLog` 句柄支撑 Inbox 清空 |
| `sandbox` | 收缩为两小助手 → 解析/优先级走 `zhuye_sandbox::os_sandbox` |
| `side_channel` | 删除 → `zhuye_core::side_channel` 引擎原生（§3.26） |

保留（无重叠的桌面装配）：`media` / `stats` / `tailscale` / `traces` / `discussion` / `pipeline`。

### 3.26 Side-channel 引擎原生执行（driver 接线 + 事件面全通）

develop WP9「桌面缺失的那一半」→ `thread_factory.rs` 构造 `SideChannelDriver` 注入 `AgentConfig`；`SideChannelRegistry` Arc 共享（跨会话 rebind 存活）；四命令保持 wire 形状、内部改提交协议三 Op 等配对应答；三事件变体进类型联合 + reducer + 视图订阅；终态经 `side_channel_forwarder` 以 `EVENT_ID_NONE` 信封补发。

### 3.27 submodule 接线 main（`0220677` → `321cb825`，v0.1.10 + 5）

| 上游能力 | 桌面接线 | 状态 |
|---|---|---|
| `Op::RescanExtensions` + 事件 | 命令四方接线 + reducer toast；GUI 触发按钮待接 | 🟡 |
| 思考档位 `max` / `ultra` | Composer 控件 + `/effort` + Models 视图 | ✅ |
| `ThinkingDelta.kind` | payload 经 `ThinkingRenderOpts.variant` 区分渲染 `Summary` / `Raw` 徽章（§3.55 已闭合） | ✅ |
| `PermissionRule.resource_glob` | 命令/服务与 Permissions 页表单/规则列表均已暴露（§3.55 已闭合） | ✅ |
| WASM 插件宿主 / 配置导入 / 会话队列调度 | 随引擎自动生效，无专属消费面（WASM hook/tool 经 `zhuye-plugin` 的 `wasm` 默认 feature 随插件加载） | 🟡 |
| `zhuye-secrets`（加密密钥存储） / `zhuye-audit`（审计日志） | **上游核心零消费**（`zhuye-secrets` 仅 `zhuye-cli` 的 `secrets set/get/list/delete` 命令依赖，`zhuye-audit` 全仓无消费者）→ 桌面亦无自动生效面。config schema 无 secret 引用机制，引擎无法消费加密存储 → 上游尚未启用的独立能力库，非桌面接线缺口。登记口径修正见 §3.52 | ⛔ |
| `RolloutError` / `build_default_m4` 不可失败化 | `recorder_guard` / `thread_factory` 跟随适配 | ✅ |

主仓 workspace 镜像 8 个新继承键（wasmtime 锁 `=30.0.1` 与上游同代）。

### 3.28 submodule 跟随 main（`321cb825` → `54c8a001`，v0.1.11）

版本 bump 四处同步；协议/运行时 API 零变化，桌面无适配；全量门禁复跑通过。

### 3.29 submodule 跟随 main（`54c8a001` → `5f45f0ac`，v0.1.12）

SDK 文档门禁进 CI、协议全集补齐；运行时新增 `[prompt_guard]`（opt-in）。桌面适配一处：zhuye-llm `ChatEvent::AgentMessage` 变体补穷举 match；前端协议面零变更。

### 3.30 完整复审 `d063a5f → 5f45f0ac`（v0.1.12）

审计 538 个文件。协议面：`Op` 26 变体（24 有桌面命令，2 个远程工具协议专用）；`EventMsg` 50 变体三方奇偶覆盖。能力族结论：

| 能力族 | 桌面状态 |
|---|---|
| 运行时安全（PromptGuard / 审批 TTL / 循环守卫 / 中毒判定） | 🟡 自动生效；guard 与中毒退役无专属 UI |
| Provider / 配置（输出预算 / 档位钳制 / 上下文窗口 / 免 Key） | ✅ Composer / Models / plans 消费 |
| 工具（单一事实源 / checkpoint / 循环守卫 / Bash 参数面） | ✅ 共享清单，语义纳入 IPC 回归 |
| 编排（side-channel / steering / queue scheduler / cron / autopilot） | ✅ 已接线（GUI 会话队列走桌面自有实现；goal-queue 启用时模型侧另有 `queue` / `goal` 工具与队列 driver，§3.42） |
| 导入 / 插件（外部会话导入 / WASM / 用户级 slash） | ✅ 外部会话导入（`claude_code` / `"codex"` / 原生 JSONL 发现、预演、批量落盘与侧栏/命令面板/设置入口）及插件与用户级 slash 已全端打通 |
| Rollout / KMS / 费率 / 编排 / CLI SDK | ✅ 已接线；⛔ CLI/SDK 形态不强制映射 GUI |

复审证据：静态门禁、真后端 L3 全量 3,407 条、前端全量 1,529 条测试通过；运行态证据见 `tests/RUNTIME_COVERAGE.md`。

### 3.31 增量复审 `5f45f0ac → f4bb7057`（v0.1.12）

上游 5 个提交集中在测试与 lint 收口；协议、命令面、事件面、工具接口与配置 schema 零变更，桌面无适配。桌面静态门禁 26/26、真后端 3,443 条、前端 1,536 条测试通过。

### 3.32 submodule 跟随 develop（`893faa95` → `199a3d3b`，v1.x）

上游修复「首条消息前切权限模式的会话被索引丢弃」（写路径 SessionMeta 守卫 + 读路径前 8 条扫描恢复存量坏文件）。桌面消费面：

| 能力 | 现在 |
|---|---|
| 会话列表完整性 | 存量坏文件免迁移恢复，workspace 归属找回（L3 回归在案） |
| `plan_draft_updated` | reducer 存 `planDraft`；Inspector「计划」tab 实时渲染；`plan_ready` 终稿优先展示；重放经最后一条 `plan_ready` 恢复 |
| Inspector 计划/Git tab | 补齐缺失的 `onClick` |
| 工作区移除语义 | `zhuye_set_workspace` 可选 `unhide`；remove 按规范化路径匹配所有变体 |

同批上游 `893faa95`（折叠内联 System 消息）修复严格 provider 对压缩摘要中置 System 的 400 拒绝。

### 3.33 附件管线 / 消息渲染 / 消息操作对齐 chat demo（v1.x，桌面侧）

对照 DeepSeek chat demo 的差距审计后接线，引擎协议面零变更（`UserInputItem::File/Image` 本就支持）：

| 能力 | 现在 |
|---|---|
| 通用文件真实进上下文 | `zhuye_pick_files`（原生多选拿真实路径）+ `zhuye_ingest_upload`（webview 字节流落盘 `<workspace>/.zhuye/uploads/` 转路径）；文件按钮 / 粘贴 / DOM drop 三入口不再产生 `(file) 名字` 假占位 |
| 历史消息附件渲染 | `user_attachments` TurnItem：live 提交与回放（image 字节数组 → data-URL；`@path(:Ls-Le)` 标注块 → 文件 chip）两条数据路径同型；`(N attachments)` 占位文本删除 |
| 附件状态机 | pending / ready / error + 失败重试；任一非 ready 禁发 |
| 消息渲染 | LaTeX（KaTeX 行内 + 块级）、Mermaid 按需渲染（strict 安全 + 图表/代码切换）、Prism +18 语言与别名归一、图片 Lightbox |
| 消息操作 | 气泡级整条复制（助手侧剥离思考链）；一键重生成（Rewind 到目标轮含 + `userItemsFromTurn` 原样重发，纯附件轮亦可）；末轮「继续生成」（引擎无 Continue Op，以续写指令 UserInput 近似） |
| 回退语义修正 | `turn_rewound` reducer 此前保留目标轮（与引擎 `truncate_after` 「丢弃该轮含之后」相悖）；`editRewindTargetFor` index>0 时误传前一轮 id 会连带删掉前一轮 —— 两处已与引擎对齐 |

### 3.34 会话后台持续运行（v1.x，桌面侧）

此前换绑会话会取消旧线程的会话级 cancel token（= `Op::Shutdown`），运行中的 turn 被真正中断 ——「切走即停」。引擎本就支持多 `AgentThread` 实例并存，是桌面编排层的单槽设计把它限制成了单活动会话。现在：

| 能力 | 现在 |
|---|---|
| 后台保活 | 跨会话换绑不再 cancel 旧线程：有会话归属的旧线程迁入后台表（上限 8，超限按「空闲优先、最旧兜底」驱逐）继续跑；bind 回该会话时 promote 复用 warm 线程（免重建、免重灌上下文） |
| 后台事件通道 | 新 `zhuye_session_event` 通道（载荷 `{session_id, event}`）；前台 `zhuye_event` 线格式与 reducer 语义不变 |
| 运行可见性 | 会话列表徽标（运行中圆点 + 待确认数，`useBackgroundSessions` 投影）+ 新待确认 toast 引导切回 |
| 后台待确认交互 | gate 请求（审批/提问/ask_user/plan）不落 rollout —— 切回水合后由 `mergePendingInto` 注回主 store，后台会话不再静默卡死在审批上 |
| 队列按会话隔离 | 排队项入队时盖章 session id；展示与排空只取前台会话队列，后台会话的队列回到前台才排空 |
| 边界（诚实声明） | 后台会话不能远程停止/应答（须切回）；切回时 in-flight turn 从首个到达的 delta 起续流（此前增量在后台通道由 `mapTurn` 惰性建 turn 承接，前缀缺失）；原地重建（热重载 / pending error）与后台清场仍走 cancel |

### 3.35 上下文注入接线（v1.x，桌面侧）

引擎已有 AGENTS.md 注入 hook（`zhuye-exec::builtin_hooks`）但只在 headless CLI 路径注册，桌面 `thread_factory` 从未挂载（该文件头注释声称桌面已注册——半接线）；环境上下文（OS 版本 / 平台 / 日期 / 工作目录 / shell）则引擎与桌面均无注入。现在：

| 能力 | 现在 |
|---|---|
| AGENTS.md 项目指令 | `app-core::prompt_env::AgentsMdHook`（复刻 exec 版语义：用户级（`<数据目录>/AGENTS.md`，即设置页「个性化」所写）+ 项目级（`<workspace>/AGENTS.md`）合并，用户级在前、`---` 分隔、各带 `Source:` 标注、`## Project Instructions` 段格式经 `append_agents_md_section` 生成；**注入字节上限可配**：桌面偏好 `desktop.json` 的 `agents_md_max_bytes`，缺省 `None` = **不截断、完整注入**（此前硬编码 32K 静默截断已移除），超限时在字符边界截断并附可见提示）；`[active] agents_md` 开关（缺省开，与 headless 同口径）；每会话只注一次（`AtomicBool`，不随轮次堆叠）。端到端覆盖见 `src-tauri/tests/ipc_agents_md_inject.rs`（真后端 + 假网关，断言注入进了首个 LLM 请求体）。exec crate 拖 clap/opentelemetry 不适合 GUI 依赖，属上游收敛候选 |
| 环境上下文块 | `app-core::prompt_env::EnvContextHook`：会话首轮注入 `## Environment Context`（工作目录、平台/架构、OS 版本 best-effort 缓存探测、今天日期、shell），对齐主流 agent 的 `<env>` 块实践 |
| 注入通道 | `UserPromptSubmit` 首轮 `HookDecision::InjectMessage`（引擎包 `<system-reminder>` user 消息），引擎循环零触碰；`AtomicBool` 每会话只注一次 |

### 3.36 模型四维能力智能化（上游 `34e19acf` + 桌面接线，v1.x）

多来源聚合策略：provider 实拉清单是 live 权威，models.dev 社区目录补缺，用户配置/策展静态表压顶。

| 维度 | 上游级联（策展优先、目录填空缺） | 桌面消费 |
|---|---|---|
| 上下文窗口 | `context_window_for` = override → 静态表 → models.dev 目录 | 用量条 / 压缩阈值（既有链路，目录自动插档）+ 模型列表标签 + 一键填充 `[context_windows]` |
| 输出上限 | `output_budget::model_output_limit` = 精确表 → 目录 | 自适应预算（既有）+ 模型列表标签 + provider `max_tokens` 表单（显式覆盖） |
| 视觉 | `ModelInfo.supports_vision`（live / 目录） | 模型列表标签 + composer 警示条 / 发送确认弹窗（剥离图片），未知不拦截 |
| 思考强度 | `reasoning_effort::max_effort_for_model` = 静态表 → 目录档位映射 → 保守默认 | Composer / Models 页 `zhuye_effort_capability` 档位自动变准（无需改 UI） |

目录实现要点：`zhuye_llm::models_dev` 解析 api.json → 跨 provider 投票（窗口/输出取众数、平票取小；视觉/思考多数表决；档位集合取众数）→ 变体拼写（`.`/`-` 归一）+ `-128k`/`-1m` 名字后缀兜底链；内嵌 gzip 快照（`scripts/fetch-models-dev.sh` 产出）+ 磁盘缓存（`zhuye_config::paths` 用户级目录 `cache/models-dev.json`，24h TTL）+ 显式刷新，**引擎启动不联网**，失败静默用旧数据。桌面新增 `zhuye_lookup_model_abilities`（纯内存查询）供模型卡片与发送前视觉检查；`zhuye_list_provider_models` 条目经 `enrich_with_catalog` 补缺（Anthropic 官方端口从此也有四维能力）。目录数据只补 `None`，从不覆盖 live 披露或用户配置（与上游 Decorate 同语义）。

---

### 3.37 模型组唯一（`[[model_group]]`，上游 `feat/model-group-only` + 桌面接线）

模型配置从「anthropic / openai 两个内置端口」升级为「**模型组是唯一接入单元**」：
固定接入段（`[anthropic]` / `[openai]` / `[ollama]`）整层移除，所有端点一律
是命名模型组（provider 分组模型惯例）。

| 维度 | 落点 |
|---|---|
| schema | `zhuye-config::schema::model_group`：组 id（= 模型 spec 前缀与 registry 池名）/ label / endpoint（openai\|anthropic\|ollama\|google，`google` 为 Gemini `streamGenerateContent`，env 兜底 `GEMINI_API_KEY`/`GOOGLE_API_KEY`）/ base_url / api_key / model / responses_api / timeout / temperature / max_tokens / ollama 三项 / 嵌套 credentials。桌面编辑器 `GROUP_ENDPOINTS` 已收录 `google`；清单拉取 / 连通性测试经 `models_wire` + `models_google` 支持三分支 |
| builder | 组 id 直接 `register_pool`；非法 / 重复 id、未知 endpoint warn 跳过不阻断；池名即组 id |
| active 解析 | `[active].group`（旧 `[active].provider` 由 serde alias 读入）：env 与配置均可点名组 id；fallback 探测追加首个可用组 |
| 迁移 | `CURRENT_CONFIG_VERSION = 2`；`load_from_str` / `load_from_file` / `load_default` **都跑** v1→v2 迁移：旧固定段就地转成等价模型组（组 id = 段名，credentials 原样下沉），已有同 id 的组不被覆盖，迁移幂等，写回不含旧段 |
| 清单发现 | `AnthropicClient::list_models`（404/405 诚实降级）—— anthropic 格式端点的 `model = "free"` 与 `zhuye models list` 自此可用 |
| 桌面命令 | `zhuye_set_model` 的入参由 `provider` 改名为 `group`，值域收敛为「已声明的模型组 id」；热重载 diff 纳入 `model_group` 段；凭证池健康度改为遍历模型组（旧实现漏掉自定义组，本次一并修好） |
| 桌面 UI | 设置页只留「模型组」页（组卡片 + 组内凭据编辑，默认组 = 点卡片写 `[active].group`）；「提供商」分区与「编码套餐」子面板整体删除（多 key / 配额下沉到组内凭据）；Composer 模型选择器只列模型组 |

旧配置**自动迁移**（读入即转组，写回即新格式），用户无感。详见 `docs/protocol-bridge.md` §2 与上游 `docs/configuration.md`「模型组」段。
### 3.38 受控浏览器协同架构（F39 桌面与 Agent 同源共控）

桌面宿主 `crates/zhuye-desktop-host/src/browser_backend/` 实现 `BrowserActuator` + `BrowserViewerTabDriver` + 双引擎后端（`CefSidecarEngine` via `zhuye-browser-host` / `zhuye-browser-ipc` + 持久 `ExternalCdpEngine`）：
- **进程内原生工具**：经 `ToolRegistry::register_runtime_tool` 注册 **13 项原生工具** —— 基础操控 `browser_tabs` / `browser_navigate` / `browser_snapshot`（含 OOPIF 子帧索引）/ `browser_interact`（含 `drag`、`select_option`、`upload_file`、`double_click`/`right_click`、`selector` 与 `frame_id`）/ `browser_screenshot`（支持 `full_page` 与 `export_pdf`）/ `browser_eval`（隔离世界 + 子帧透传），Playwright 对等调试操控原语 `browser_console`、`browser_network`（含 `Network.getResponseBody` 正文读取）/ `browser_wait` / `browser_emulate` / `browser_storage` / `browser_route`（`Fetch.requestPaused` 本地拦截与 Mock），以及直控 `@playwright/cli` 协同工具 **`browser_playwright`**（支持 `tracing-start/stop`、`video-start/stop`、`recording-start/stop`、`run-code`、`Firefox/WebKit` 与一键 `--cdp` 附着当前浏览器）。
- **共控与独立扩展分发**：多标签页与 `Parked`（停泊保活 + 工具操作自动短暂唤醒）+ `Session Lease` + 面板与预览卡一键 `USER_TAKEOVER`（立即 cancel 在途动作）/ `USER_STOP`；零 Base64 `BrowserFramePayload`（macOS `IOSurface -> CVPixelBuffer -> gpui_kit::surface`、SHM 三缓冲 `RawBgra` 与直解 `EncodedJpeg`）直推 GPUI `BrowserStore`；CEF 运行时与 `zhuye-browser-host` Sidecar 经 GitHub Releases 独立 tag `browser-runtime-v*` 打包发布，并在扩展中心（`browser_runtime_card.rs` + `playwright_cli_card.rs`）提供多路国内加速（自定义镜像 / `gh-proxy.com` / `ghfast.top` / `npmmirror`）、Range 断点续传、离线 `.tar.xz` 导入、Playwright CLI + 官方 `SKILL.md` 一键同步、`DevTools` 调试与多内核按需安装。

### 3.39 Git worktree 完整管理（桌面侧）

`app-core::worktree` 提供 UI 无关的 `worktree_list/add/remove/prune`（判脏复用
`zhuye_tools::worktree::worktree_dirty`），命令层 `commands/git.rs` 薄封装并新增
`zhuye_create_worktree` / `zhuye_remove_worktree` / `zhuye_prune_worktrees`（与既有
`zhuye_list_worktrees` 合为完整面）。GUI Git 视图 WorktreePanel 可内联新建（同名
新分支或指定已有分支）、一键「在此开会话」（切 workspace → 建会话 → 导航）、
脏树 confirmDialog 后 force 删除；`stranded` 告警标出改动滞留隔离工作树的风险。
worktree 是 GUI 用户操作面而非 agent 能力，不上游化（agent 侧 `EnterWorktree`
工具面向自身；无 TUI 第二消费方）。L3 `ipc_git.rs` 临时 repo 闭环覆盖。

## 4. 剩余缺口与后续

当前子模块的能力矩阵最近复审至 `c5f2d86`（见文首「最近审计」）；接线不等于全链路运行态验证。
已确认的运行态覆盖与待验证项见 `tests/RUNTIME_COVERAGE.md`；
以下记录此前已处理的项目与仍待决策的缺口。

- 「agent 侧 `memory` / `preference` 工具在桌面不可用」→ **已闭合**（§3.42）：`zhuye-desktop-host` 依赖 `zhuye-exec` 并经 `state/exec_tools.rs` 注册 `memory` / `preference` / `cron` 与 goal-queue 的 `queue` / `goal`；`preference` 的 accept / reject / forget 审批门接了 `services::preference` + Memory 页「偏好」页签（与 CLI 同一份 `preferences.json`）。F19 两半（persona 注入 + 偏好观察/确认）自此在桌面完整生效。
- 「todo 清单只出不进」→ **上游已闭合**（zhuye-agent v1.7 `d621397`：
  `AgentConfig.todos_slot` 共享槽 + `tool_exec` 渲染清单 + `pre_loop`
  注入 `## Current Todo List` 段 —— agent 每轮都能看到自己刚写的清单）。
- 「Goal 状态可观测」→ **上游已闭合 + 桌面端已接线**（见 §4.1）。
- 「`[sandbox].os_level` 语义差」→ §3.19 桌面端闭环；上游 schema 亦已改为
  `Option<bool>`（v1.7），桌面端的原始 TOML 嗅探 workaround 已随之移除。
- 「免 Key 端点（免费模型池）配不出来」→ **上游 + 桌面端均已闭合**
  （上游 `122fc3e0`：`CredentialConfig.api_key` 改 `#[serde(default)]`，
  显式配了 `base_url` 就注册 provider；桌面端 `zhuye_list_provider_models` /
  `zhuye_test_provider_chat` 接受空 key，plan 编辑器允许留空并标注
  「免 Key」）。
- 「团队只能看不能改」→ §3.22；「allowlist 三命令无消费方」→ §3.23 改写
  （不再接桌面端私有机制，而是把「始终允许」写进核心权限层）；
  「shell 会话列表」→ §2 归为**有意不接线**（桌面端本地诊断命令，
  界面用自己的会话状态更准）。

### 4.1 Goal 状态可观测（上游已闭合,桌面端已接线）

上游 v1.7 补了 `GoalController::snapshot() -> Option<GoalState>` 与
`AgentThread::goal_snapshot()` 读口。桌面端接线：

- **命令**：`zhuye_goal_snapshot`（`commands/agent.rs`）—— 直读线程
  快照，未进入目标模式（或 rebind 丢控制器）返回 `null`。
- **IPC**：`src/utils/commands/goal.ts` 的 `zhuye_goal_snapshot()`，
  `GoalSnapshotPayload` 镜像 `GoalState`（snake_case 出线）。
- **消费**：store 的 `syncGoalSnapshot`（会话 hydrate 后与 goal turn
  收尾拉取）校准 `goalActive` 投影 —— 此前投影在会话切换 / rebind 后
  与真实状态脱节，现在以快照为准；Composer goal 徽标 tooltip 展示
  轮次 / token / 状态（`composer.goalBadgeDetail`）。
- **覆盖**：L3 `src-tauri/tests/ipc_goal.rs`（stub provider 配置下断言
  挂载 / 覆盖 / 退出全周期的快照形态）+ `ipc_agent_ops.rs`
  （无 provider 时不产生幽灵目标的快照断言）。

### 4.2 核心文件工具的路径竞态防护（上游已闭合，桌面端已接入 submodule）

`f755d73d` 已把「先检查、后按路径读写」改为固定文件/目录句柄，并校验任务列表 ID：

| 位置 | 现状 |
|---|---|
| `zhuye-tools/src/sandbox.rs` | `read` / LSP 文档同步固定只读句柄，写入固定父目录并用私有暂存目录 |
| `builtins/read.rs` | 同一句柄完成二进制嗅探、大小上限和内容读取 |
| `builtins/{write,edit,plan_write,notebook_edit}.rs` | 独占创建临时文件、句柄级替换、保留 mode / owner / ACL / xattr |
| `builtins/image_view.rs` | 固定只读句柄上检查大小并读取 |
| `zhuye-lsp/src/{tool.rs,document.rs}` | 路径解析拒绝外部/悬空符号链接，文档从固定句柄读取 |

覆盖由上游 crate 单测和 mock LSP server 集成测试提供；桌面侧工作区文件命令
仍保留自己的固定父目录实现并有 L3 用例覆盖。

> 上游文档漂移已订正（`3a1bab4b`，含于 `e4560bc`）：`zhuye-task/src/lib.rs`
> 的 TodoWrite 清单通道描述与 `todo_write.rs` 模块注释均已与实现对齐。

---

## 5. 维护约定

- 基座升级（`git submodule update --remote`）后**重新跑一遍本审计**：
  新的 `Op` / `EventMsg` 变体、新的 crate 公开 API 都要在此登记。
- 协议不变量（根 `AGENTS.md`）：`EventMsg` 全部变体 → GPUI reducer 穷尽匹配，
  并与 `tests/contracts/events.json` 保持三方奇偶；`Op` 变体的桌面接线见 §1
  首行。核对脚本 `tests/static/{op,event}-parity.mjs`，线格式见
  `docs/protocol-bridge.md`。
- 装配类升级以 `zhuye-session` 为对照：headless / 库门面新增的装配项（配额
  `load_state`、compact 主前缀槽、telemetry 这类）须同步进桌面
  `state/session_deps.rs` 与 `thread_factory.rs`，对照结论记入本审计。
- 线程构造期新读取的配置段须登记到 `state/reload.rs` 的
  `thread_snapshot_changed`，否则改配置要等下次切会话才生效。
- 表中状态由「命令是否存在」+「前端是否有消费面」两项共同决定 ——
  有命令但无 UI 视为 🟡（半接线），不是 ✅。
- 本文档头部的「最近审计」锚行是静态门禁依赖（`tests/static/run.sh`
  比对 submodule sha），升级后必须同步更新该行。

---

## 历史审计记录

各轮 submodule 升级的审计流水（最新在上）：

- **上一轮 `5fd69a0`**（develop tip，跟踪分支 main→develop；v1.x 可靠性与治理能力批次 feat/zcode-gap-v1x：流锚点恢复 / Prompt Snapshot / 输入守恒 / cache warming / 结果预算 / tool-defer 等，`EventMsg` 54→59 + `MAX_STEER_INPUT_BYTES`，Op 零变化；桌面接线见 §3.41。其上一轮 `467607c`：CI 门禁修复批次 —— 子代理父上下文交接回归修复 + 测试适配 + clippy 1.100 机械改写 + 清理 12 个零引用 workspace 依赖。）

- **上一轮 `29aa9ad`**（ZhuYe main tip，`ce57058` 回归测试之上：上游 CI functional 套件（test_A8b_plan审批_工具路径全链路）证伪「非 Plan 模式调 ExitPlanMode」守卫 —— 该路径是被测试钉住的合法工作流，且 plan 审批走独立 PlanApprovalGate 永远人工弹窗、不经 approval policy 自动批准，守卫回退（历史保留注释）；另修 main 上预存 CI 红项：single_turn.rs 的 redundant clone 与 COVERAGE.md 计数过期。桌面配套：workspaces/tests.rs fmt、视觉基线重生成（WorkspacesView 新增移除按钮/已移除分区）。其上一轮 `ce57058` 补齐组合穷举回归测试，见 §3.32。）
- **上一轮 `199a3d3`**（rollout 首行修复：首条 UserInput 之前的 `PermissionModeChanged` / `PlanRequest` 等记录在 SessionMeta 未落盘时不再持久化（初始模式改由会话头落地时补记），`parse_first_session_meta` 在前 8 条非空行内扫描 SessionMeta 恢复存量坏文件 —— 修复「先切权限模式再发首条消息的会话被索引丢弃、workspace 归属丢失」。GUI 侧配套：`plan_draft_updated` 消费、Inspector 计划 tab 正文渲染、工作区移除不再被 incidental 切换复活（详见 §3.32）。）
- **上一轮 `893faa9`**（System 消息折叠修复：`ChatRequest::fold_system_messages` 把内联 `System`（压缩摘要 / PreCompact hook 注入 / resume 回放 summary）折叠进 `system` 块，消除严格 OpenAI 兼容网关的 `INVALID_REQUEST`（"System message must be at the beginning."），并修掉 Anthropic 静默丢弃内联 System 导致的内容丢失。本次仅在请求构造层修复，**产品命令、事件、配置与 SDK 公开面零变更，桌面无适配**。）
- **上一轮 `1239806`**（F01 注入防护强化：`[prompt_guard]` 由 opt-in 转**默认开启**，工具输出 Block/Review 裁决 + 外部工具定义注册期扫描（Block 拒绝注册）+ SHA-256 指纹上报；新增 `Op::QueryGuardStats` / `EventMsg::GuardStats`（additive，GUI 已接设置开关 + 工具行注入徽标），及 F24 Windows 沙箱 FFI 等 develop 线全部修复。）
- **注意**：bug-fix 分支原先指向的 `a32b62b`（流式不压缩 / 思考阶段断开重试 / 流式错误必定收尾 / 思考强度按端点能力自动适配）**未推送至 ZhuYe 上游**，本仓库暂以 `7196d3c5`（develop，含审批策略分离 `auto_approve`·`full_access` 变体 + CI 债修复）兜底。当前状态：①审批策略三档已全量支持，按用户偏好原样发送（上游 `fix/desktop-runtime-modes` 已合入）；②思考强度能力走上游静态能力表（与引擎 wire 前钳制同源）——「运行时已验证结论」层（effort_cache）仍待上游合入后叠加。
- **上一轮 `390a88a`**(F01 注入防护强化)之前为 `72d7d97`：TaskOutput block=true 只认非空内容，消除 Windows 上 writer create→write 窗口读到空串的竞态；发布批次 v0.1.14 同步。
- **上一轮 `e3da2540 → 58cebeb6`** 为两项 Windows 平台行为修复：safe_write 原子改名改走 NT 层 `NtSetInformationFile`（Win32 封装层整体拒绝非 NULL RootDirectory，code 87 的真根因；并按 Windows「不能替换仍有打开句柄的文件」约束在改名前释放旧目标句柄）；pipeline shell 节点用例按平台断言（Windows 无沙箱后端，fail-closed 拒绝是可达语义）。
- **上一轮 `0cca4c6a → e3da2540`** 为 safe_write 原子改名切到 FileRenameInformationEx：非 Ex 类拒绝非 NULL RootDirectory（code 87），write/edit/plan_write 落盘与 GUI 文件保存在 Windows 上恒红的根因；plan_write 绝对路径改按分量判定（Windows `is_absolute()` 对无盘符根路径漏网）。均为能力内部实现，产品命令、事件、配置与 SDK 公开面零变更，桌面无适配。
- **上一轮 `8e72bc4c → 0cca4c6a`** 为 Windows 文件锁句柄口径补漏：zhuye-telemetry 的 `activity.lock` 与 zhuye-audit 的 FileSink 公共 open 路径此前仍以纯 append 句柄加锁，`LockFileEx` 在 Windows 上直接 ACCESS_DENIED（code 5）——即上一轮 `1c09f6a4 → c728da8e`（zhuye-task 等三处）同一根因的剩余两处。均为能力内部实现，产品命令、事件、配置与 SDK 公开面零变更，桌面无适配。
- **上一轮 `c728da8e → 8e72bc4c`** 为三项 Windows 平台行为修复：zhuye-git 命令超时用 Job Object 整树终止（孙进程不再逃逸，与 Unix 进程组对等）、zhuye-lsp / zhuye-mcp / zhuye-shell 的 stdio 子进程 `env_clear` 后透传运行时候选变量（缺 SystemRoot 会让 node.exe 等 CRT 程序在输出前即崩溃）、zhuye-shell 会话 kill 整树终止（GUI 终端 kill 按钮在 Windows 上自此清场）。均为能力内部实现，产品命令、事件、配置与 SDK 公开面零变更，桌面无适配。上一轮 `1c09f6a4 → c728da8e` 为修正 Windows 文件锁句柄权限（`LockFileEx` 要求可读句柄），产品命令、事件、配置与 SDK 公开面零变更，桌面无适配。
- **上一轮完整审计覆盖 `f4bb7057 → 57907d5b` 全部 538 个文件**，按协议、运行时、工具、LLM/配置、编排、插件/导入、CLI/SDK 七个能力族逐项对照桌面命令与前端消费面（详见 §3.30）。命令面由静态门禁验证 189 个注册命令全部有前端消费面；事件面由三方奇偶门禁验证 50 个 `EventMsg` 变体；提交面由 Rust/TS/样本奇偶验证 26 个 `Op` 变体；运行态证据按域登记在 `tests/RUNTIME_COVERAGE.md`。
- **历史审计记录**：`d063a5f`（0.1.8 + 路径安全批次）复核过协议面、数据目录口径与核心文件工具；`e4560bc` / `c0377609` 批次闭合了 Goal 快照、todo 回灌、`os_level` schema、免 Key 端点、清单回灌、工具参数整包形态和审批门取消令牌观察。

### 3.40 挂起交互查询面 + 事件可靠性 + 上下文构成（v1.12 三支柱）

引擎 gate 真相上收（`AgentThread::pending_interactions()` + `zhuye_bind_session`
返回 `pending_gates` + `interaction_resolved` 了结广播 + rollout 审计）、
`Event.seq` 会话扇出序号（前端缺口检测 + `zhuye_event_gap` 合成通知双保险 →
重放收敛）、`context_composition` 六类估算分解（工作台容量卡构成条形）。
上游四提交 bcc75dc9…fe87e8e9，桌面接线与线格式见 `docs/protocol-bridge.md`
§1/§2/§3.2/§3.4，roadmap 见 `docs/plans/protocol-upstream.md`。

### 3.41 v1.x 可靠性与治理批次接线（submodule 跟随 develop，`467607c` → `5fd69a08`）

跟踪分支自本轮起 main→develop（`.gitmodules` branch 同步改写，后续
`git submodule update --remote` 拉 develop tip）。上游 feat/zcode-gap-v1x
合入（9 提交）：流锚点恢复 / Prompt Snapshot / 输入守恒 ledger /
rapid-refill 熔断 / 空结果防护 / cache warming 调度器 / 工具结果预算 /
tool-defer 按需加载 / stop_turn 级联 / strict schema 折叠 / cache TTL
透传。协议面 `EventMsg` 54→59（`cache_warming` + `stream_recovery` 四
变体，诊断事件无对应 Op）+ `MAX_STEER_INPUT_BYTES` 常量；Op 零变化；
`RolloutRecord` +3 变体（桌面 export 不 exhaustive match，零适配）；
config `[cache_warming]` / `[tool_results]` 均 serde(default) 增量。

桌面接线（additive 最小面）：TS 协议镜像 +5 事件 + 契约样本 +5（三方
奇偶 59=59=59）；reducer `stream_recovery_started` 发「正在自动恢复」
toast（半成品输出被 `agent_message_reset` 清空后的显性反馈），其余四
事件显式 no-op 保穷尽（契约测试白名单登记）。保温 / 恢复审计事件的
独立消费面（usage 面板保温收益对照、恢复明细 feed）与 `[cache_warming]`
/ `[tool_results]` 配置 UI 留待后续，见线格式 `docs/protocol-bridge.md`
§3.14。

子代理续派复用 `call_<role>` 的 `session_id` 参数；消息活动标识续派，子会话历史可在侧栏查看。任务预算等引擎治理参数经高级 TOML 配置，预算快照暂未提供独立界面。

### 3.42 `zhuye-session` 装配单源接线（submodule `dd46857` → `611b20c`）

上游把 headless 与库门面的会话装配收敛为 `zhuye_session` 单一事实源后，桌面 `construct_thread` 这第三套手工装配有了权威对照物。逐项比对 `apply_zhuye_config`（28 项 `ZhuyeConfig → AgentConfig` 治理映射）与 `bootstrap_m4` / hooks / coordinator / observability：治理映射逐项同源，无漂移；装配层查出 **7 处缺口**。随后以 exec `headless.rs` 主流程为线索逐项核对宿主侧引导（M4 / M5 / M6 / LSP / hooks / 后台任务），再查出 **7 处滞后**与 **1 处能力缺位**（exec 专属工具整体未接）。16 处本批全部闭合。

**必须适配**：根 `Cargo.toml` 与宿主机清单补 `zhuye-session` 继承键（上游 `zhuye` / `zhuye-exec` 经 `workspace = true` 继承，缺键则整个 workspace 无法解析）；门面 crate `zhuye` 自此不再被桌面依赖（根清单保留该键以维持奇偶）。会话级依赖装配收拢到 `state/session_deps.rs`。

| 缺口 | 现象 | 闭合 |
|---|---|---|
| 配额窗口不恢复 | 引擎每次 `record_usage` 后把窗口状态写到 `~/.zhuye/quota-state.json`，但桌面从不 `load_state` —— 重启或任何触发 tracker 重建的配置保存都把已用额度清零，已耗尽的 coding plan「复活」 | `install_quota_tracker` 建 tracker 后 `load_state`（headless / 门面同款） |
| `[sanitize]` 是死开关 | 线程恒用 `Sanitizer::with_defaults()`：设置页「输出敏感信息脱敏」写盘不进运行时，且未配置时显示「关」而实际在跑默认规则 | 改用 `zhuye_session::build_sanitizer`（`enabled` / `marker` / `disable_default_patterns` / `extra_patterns` / `pii` 随配置生效）；设置页默认显示对齐运行时（未表态即开启） |
| coordinator 只接一半 | `bootstrap_m4` 把 `Coordinator` 段注入 system prompt，但工厂从不进 coordinator 模式 —— worker 在共享目录裸跑、scratchpad 笔记工具不存在 | `zhuye_session::apply_coordinator_from_config`（worktree 隔离 / footer / `WriteNote`·`ReadNotes`）+ 团队 spec 经 `sync_team_specs` 在宿主运行时补入 |
| 压缩摘要不复用主前缀缓存 | 门面 `build_default_m4` 不传 compact 主前缀槽，摘要请求恒走无缓存前缀（比 headless 更贵更慢） | 直连 `zhuye_session::bootstrap_m4`：主前缀槽同时交给摘要器与线程（`with_compact_main_prefix_slot`）；配置取线程构造时的内存快照，摘要器接会话 telemetry sink |
| 子代理调用不落 model-io | 工厂未 `set_telemetry`，子会话的模型调用不进 Traces | `bootstrap_subagents` 后注入会话 sink |
| explorer 提示词焊死 | 启动时 `resolve("")` 取默认层文案写进 spec，换模型后角色提示词不跟随（上游 v1.13 已改） | `system_prompt` 留空，由工厂在 spawn 时按子代理实际模型解析 |
| 热重载漏段 | 手抄字段比对漏掉 `[model]` / `[context_windows]`（改窗口覆盖要等下次切会话）；`[sanitize]` / `[compact]` / `[prompts]` / `[subagent_models]` / `[[subagents]]` / `[coordinator]` / `[web_search]` / `[permissions]` / `[telemetry]` 变更不重绑；填 web_search key 后工具不注册（要重启） | 差异判定改用上游 `ZhuyeConfig::diff`：接入栈 = `affects_model_registry` + `routing`；构造期快照的段登记进 `thread_snapshot_changed`；`[web_search]` 变更差量同步工具门 |
| MCP elicitation 回执不合约 | 面板无视 `McpElicitationKind`，只给一个自由文本框并固定回 `{"value": 文本}` —— 服务端请求的字段只要不叫 `value` 就收不到输入；URL 引导模式没有打开链接的入口 | `ui/conversation/takeover_elicitation.rs` 按 schema 逐字段渲染并组装回执（`content` = `{字段名: 值}`），必填缺失 / 数值非法分型提示；URL 模式提供打开链接 / 完成 / 拒绝 |
| elicitation 无 TTL 兜底 | 桌面转发器只处理「无订阅者立即 cancel」，无人应答的请求一直挂在 MCP 连接上直到重绑会话（exec 有 300 秒死线） | `McpLifecycleDeps` 带 `elicitation_ttl`（默认 300 秒，`ZHUYE_MCP_ELICITATION_TTL_SECS` 可覆盖），到期按 `cancel` 了结；回执经真实 `AgentThread` 提交环路路由回 waiter 的同表不变量由测试锁定 |
| tool-defer 对 MCP 工具不生效 | MCP 工具被注册成 `ToolSource::Runtime`：`deferred_tool_names()` 恒空、`deferred_call` 不展开，设置页的「tool-defer」开关实际只注册了一个用不上的入口；MCP 工具返回的内容也不被标为外部来源 | `McpTools::register` 改用 `ToolSource::Mcp`（与 exec bootstrap 同款） |
| LSP / 会话笔记工具绕过权限 floor | 两工具走旧的 `register_with_source`：不套外部来源的 `Prompt` 下限（自报 `Auto` 即静默执行），定义也不进 prompt_guard 扫描面 | 改用 `register_runtime_tool`（exec 注册路径同款） |
| MCP 工具注册与清单变更互踩 | 启动任务各按启动快照注册工具：与 `ToolsChanged` 对账并发时会把刚下线的工具复活；`McpServerStarted` 事件也可能先于注册到达前端 | 注册收拢到 lifecycle 转发器的串行循环：`Started` / `ToolsChanged` 均按 manager 最新快照对账，且先于事件发出 |
| 后台记忆整理从不运行 | 「定期整理」是宿主侧运维特性（核心只提供 `Consolidator` 幂等纯函数），桌面没有对应任务 —— MEMORY.md 的同名条目与空条目永不合并 | `state/memory_consolidation.rs`：agent 生命周期一个任务，按前台工作区每 300 秒整理 Project + User 两个 scope（`ZHUYE_MEMORY_CONSOLIDATE_SECS` 可覆盖，sqlite 后端不整理） |
| 动态模型下上下文窗口不生效 | 覆盖表只在 `build_registry` 里按静态 spec 灌入：`model = "free"` 解析出真实 id 后 `[model].context_window` 仍键在占位串上，活跃模型查不到窗口 | 安装与热重载在模型解析后经 `sync_context_window_overrides` 按最终模型重灌（exec `bootstrap_common` 同款） |
| exec 专属工具不可用 | `memory` / `preference` / `cron` 与 goal-queue 插件的模型侧 `queue` / `goal` 定义在 `zhuye-exec`，桌面此前不依赖该 crate —— 模型无法固化记忆发现、观察用户偏好（审批门在用户侧，桌面连 accept 入口都没有）、管理 cron 调度或使用队列 / 目标工具入口 | `zhuye-desktop-host` 依赖 `zhuye-exec`，`state/exec_tools.rs` 按其 headless 注册口径接线：`memory` / `preference` 随会话装配注册（Runtime 来源权限 floor）、`cron` 绑 agent 级调度器（Builtin）、goal-queue 的 `queue` / `goal` 按插件门接线（队列 driver 句柄存 agent，同会话幂等、换会话重接、停用撤除）；偏好审批门补 `services::preference` + Memory 页「偏好」页签（接受 / 拒绝 / 忘记，与 CLI 同一份 `preferences.json` 跨进程锁共享） |

**收敛**：配额 tracker 构建与厂商 provider 映射删除桌面镜像实现，改用上游 `ZhuyeConfig::build_quota_tracker` / `QuotaSource::build_provider`（新增 `QuotaSource` 变体时上游编译期穷尽匹配强制落位，桌面零适配）。权限层（规则集不完整时 fail-closed 的解析器）、提示注入守卫（实例复用保累计统计）与 web_search key 判定（空白 key 拒绝）是桌面有意的加强，对照后保留。

**经装配单源自动获得**：`[active] tools` / `disallowed_tools` 对主 agent 定义的裁切、压缩摘要器使用真实 routing policy（旧门面写死默认策略）、兼容旧版 `~/.zhuye/prompts.md`、`ZHUYE_MEMORY_CONSOLIDATION` 记忆固化接入 compactor。

**核对后保留的既定取舍**：goal-queue 的队列 driver tick 兜底间隔沿用 exec 的 2 秒口径；tiktoken 精确分词是 `zhuye-compact` 的编译期可选特性（`tokenizer`），上游 exec 默认同样不开启，桌面维持默认。

回归用例：`state/reload/wiring_tests.rs`（差分口径 / 窗口覆盖重绑 / web_search 工具门 / 脱敏重绑）、`state/session_deps.rs`（coordinator 开关）、`state/quota/mod.rs`（配额窗口恢复）。

### 3.43 架构深化批接线：队列驱动器事件化 + 会话水合单源（submodule `611b20c` → `7157b5d`）

上游 `b369d1fd` 把会话装配进一步单源化到 `zhuye-session`：`extensions.rs` 提供五个装配入口、exec 专属五工具下沉 `zhuye-session::tools`（`zhuye-exec` 仅重导出）、`queue_driver::start_queue_driver` 取代跨层 `GoalProbe` + 150ms 轮询、`zhuye-core` 新增 `SessionLedger` 会话启动水合单源。以 exec headless 主流程为对照逐项核对后：

| 缺口 | 现象 | 闭合 |
|---|---|---|
| GoalProbe API 移除导致编译失败 | 上游删除 `GoalProbe` / `GoalProbeSnapshot` / `with_goal_probe`：桌面 `queue_scheduler` 的探针闭包 + `scheduler.start(2)` 轮询 driver 不复存在；纯存储调度路径遇 goal 任务诚实拒绝（`runtime goal driver required`），沿用旧接线的 goal 任务会空转失败 | `state/exec_tools.rs` 切 `zhuye_session::start_queue_driver`（事件驱动：`TurnComplete` 到达即读回合内已结清的 `AgentConfig.goal` 控制器槽；校验报错立即结清失败不再盲推续跑）；桌面保留动态插件门封装（启停用 / 换会话撤除重接为桌面特有，上游单源仅覆盖启用路径） |
| memory/preference 注册双实现 | 桌面手拼 `MemoryTool::with_editor(...).with_session(...)` 与上游 `register_session_m4_tools` 逐字等价但已分叉（rollout 绑定语义、来源与 floor 逻辑重复维护） | 改调 `zhuye_session::register_session_m4_tools` 单源（桌面恒绑会话 rollout 审计） |
| 恢复会话重复重放 + 恢复态不全 | bind 已 `records_to_preload` 一次，引擎首轮 `SessionLedger::open` 再全量重放 JSONL；prompt 快照 / 污点源 / 动态清单 / 提示词选择四类恢复态桌面从未接入（headless 经 `ResumeBundle` 全量恢复）；未决工具经闭包注入，后台暖线程 promote 分支会漏 | `bind.rs` 改 `SessionLedger::hydrate_from_records` 单源一次水合，经 `rebind_session_with` 在线程就位后（新建与 promote 两分支）`apply_hydrated_to_config` + 写 `pre_hydrated` 槽 —— 引擎首轮直接复用投影不再重放；同会话短路不注入（引擎已消费的未决记录不复活） |

**核对后保留的桌面特有取舍**：cron 维持 agent 级单例生命周期（跨 rebind 保留 jobs、rebind 只换 sender 重启 driver；上游 `wire_cron_scheduler` 是 per-thread 语义，桌面语义有意不同）；hook（PlanModeGate / read_before_edit / 环境注入 / recall）与 activity 审计（`ActivityLog` + UI Inbox 原地换新）均为上游单源的超集；MCP 维持桌面等价对账实现（`with_runtime_sync` 的 manager 内串行对账桌面已以「注册收拢 Started 分支」达成，工具指纹失配天然使 prompt cache 失效，`on_tools_synced` 的代数 bump 在线程级重建架构下非必需）；ledger / prompt_cache / reminder / approval authorizer / result_budget / loop-guard 均引擎内自动生效，无需宿主接线；`unsettled_inputs` 仅 headless 启动统计，无功能面。

回归用例：`state/session_coordinator/rebind_tests.rs`（水合注入 / 短路不复活）、`state/exec_tools.rs`（goal-queue 插件门接线与换会话重接）、`services/sessions/bind.rs`（恢复域）。

### 3.44 `.git` 写保护与 `FullAccess` 细粒度联动（submodule `7157b5d` → `7756839`）

在 `ApprovalPolicy::FullAccess` 下，桌面此前仅放行 `[sandbox].allow_network = true`，OS 沙箱与工具路径保护仍无条件锁死已有仓库的 `.git`，且 `os_level = false` 时 `UntrustedGate` 仍会强制套用 `OsSandbox`，导致用户授予「完全访问」后模型执行 `git add`/`git commit` 等写入仍反复报 `Operation not permitted`。

| 维度 | 处理 |
|---|---|
| 引擎配置与沙箱 | `[sandbox].protect_git: Option<bool>`（`None` 自动 / `true` 始终锁定 / `false` 允许工作区 `.git`）；`OsSandbox::with_allow_git_write` 仅解除 Seatbelt 已有 `.git` 保护而不放宽系统目录、`.agents`/`.aws`/`.zhuye` 与敏感凭据读拒绝 |
| 每轮决策与门控透传 | `turn_runner::resolve_allow_git_write` 按 `protect_git` 与 `ApprovalPolicy` 计算 `allow_git_write`，并在 `ToolContext` / `ToolEventForwarder` / `BackgroundBashSandbox` 与 `UntrustedGate::ForceSandbox` 强制沙箱分支全程透传，同时扩展 `classify_writable_path_with_git` |
| 宿主机与 GPUI 前端 | `thread_factory` 注入 `.with_sandbox_protect_git`，`reload` 热重载 `[sandbox]` 时重建线程同步生效；`services/connect/sandbox.rs` 暴露 `protect_git` / `untrusted_gate_enforced` / `untrusted_gate_status` 与 `set_sandbox_protect_git`；`SandboxPageView` 诚实展示模型命令门控启用状态与三态 `.git` 切换，`sections_agent` 行为页同步三态开关；工具返回 `.git` 沙箱拒绝错误时 reducer 触发 `sandbox.gitBlockedHint` Toast 指引切换「完全访问」或放行 `.git` 写入 |

回归用例：`zhuye-sandbox` `seatbelt_allows_existing_git_when_allow_git_write_enabled_while_keeping_other_protections`、`zhuye-tools` `untrusted_force_sandbox_preserves_allow_git_write`、`zhuye-core` `full_access_unlocks_existing_git_repo_writes_while_keeping_sandbox`、`zhuye-desktop-host` `hot_reload_updates_sandbox_protect_git` & `sandbox::tests::*`、`zhuye-gpui` `sandbox_page_toggles_protect_git_and_updates_status` & `tool_call_end_protected_git_error_emits_actionable_toast`。

### 3.45 子代理审批/沙箱/压缩继承与审批来源可观测（submodule `7756839` → `6933840`）

针对「完全访问（`FullAccess`）模式下派发子代理仍弹 bash 审批、子代理超过 10k token 触发 `compact_rapid_refill` 中止，以及前台无法识别子代理启动与审批归属」三类缺陷：

| 维度 | 处理 |
|---|---|
| 每回合策略继承 | `NodeContext` → `ToolEventForwarder` → `ToolContext` 透传 `approval_policy` 与 `sandbox_policy`，`CallSubAgentTool` 经 `SpawnThreadOverrides`（`spawn_with_overrides` / `follow_up_with_overrides`）写入子会话首条 `Op::UserInput.thread_settings`；`subagent_scope = true` 越界写硬拒与保护目录边界保持锁定 |
| 上下文压缩器继承 | `InheritablePolicy` 新增 `compactor: Option<Arc<Compactor>>`；`zhuye_core::config::subagent_m4_deps` 优先复用父会话 `Compactor`，缺失时使用 `TriggerPolicy::WindowRatio(0.85)` 兜底（保留 `default_m4_deps` 的 10k 测试契约不变） |
| 协议与主动状态广播 | `ApprovalRequestEvent` 新增可选 `source_role` / `source_session_id`（双 SDK `protocol.py` / `protocol.ts` 同步）；`CallSubAgentTool` 在转发审批请求时补齐来源角色与子会话 ID（保留内层嵌套来源），在 spawn 与终态退出（含取消/异常）时主动发送 `EventMsg::SubagentStatus`，`activeWorkers` 改按运行中子代理数量报告 |
| GPUI 前端闭合 | `PendingApproval` 与 `takeovers.rs` 展示「来自子代理: {source}」徽章（消费 `ZhuyeTheme` 令牌）；`activity.rs` 将 `TurnItem::SubagentTool` 折入活动步骤（`role · tool_name`）取代静默丢弃；`chat_view.rs` 移除失效 `sub_pop_open` 死状态并使底栏「子代理 (N)」按钮打开工作区胶囊「子代理」分节；`AgentStore::complete_session_bind` 在已绑定运行线程时自动刷新一次 `query_subagents` |

回归用例：`zhuye-core` `inheritable_policy_propagates_parent_compactor`、`zhuye-subagent` `full_access_parent_propagates_to_subagent_and_keeps_path_escape` / `auto_parent_prompts_unknown_bash_and_annotates_subagent_source` / `subagent_inherits_parent_compactor_and_survives_over_10k_tokens` / `progress_cb_annotates_and_preserves_nested_approval_source` / `dispatch_async_emits_subagent_status_and_reports_active_workers`、`zhuye-gpui` `subagent_tool_items_group_into_activity_steps` & `subagent_approval_source_and_dock_button_open_capsule`。

### 3.46 同步子代理超时分级、Rollout 中止对账与直连 `/goal` 自动续跑（submodule `6933840` → `c5615f8`）

针对长耗时同步子代理运行至 120s 被外层队列强杀、Rollout 轮转丢失 `parent_session_id` 及中止回合在前端与历史回放误显示为「已完成」，以及桌面直连 `/goal` 模式因空模型名校验静默失败且缺少独立续跑循环导致停在方案不执行的缺陷：

| 维度 | 处理 |
|---|---|
| 工具分级超时与轮转父级保留 | `zhuye-tools` `Tool::execution_timeout` + `ToolExecutionQueue::resolve_effective_timeout` 放行声明工具扩时（保留收紧 `ctx.timeout` 上限），`CallSubAgentTool` `sync` 档设 `SYNC_SUBAGENT_TIMEOUT = 900s`（引导 `async`）；`zhuye-rollout` `CachedSessionMeta` 跨 256 KiB 分片轮转保持 `parent_session_id` |
| `/goal` 校验修复与自主续跑 | `GoalVerifier::verify_with_model` 透传剥离组前缀后的模型名；`submission_loop` 实现独立 `/goal` 自动续跑队列与 `MAX_STANDALONE_GOAL_TURNS = 16` 安全帽（校验出错发射 `GOAL_VERIFY_FAILED`，不静默吞错；`Op::Interrupt` 清理并隔离 `__queue_goal_driver__`）；`pre_loop` 在 M4 与轻量化分支统一注入 `## Goal Mode Active` |
| GPUI 四态徽章与重放对账 | `primitives::subagent_state_badge` 统一 `Running` / `Completed` / `Cancelled` / `Failed` 语义映射（替代 3 处 `common.done` 二分）；`replay` + `replay_reconcile` 消费 `InputDisposition`（`aborted`/`discarded`/`failed`）与 `ToolExecution` / 未闭合工具调用置为 `Error`；`message_rows::render_aborted_turn_notice` 为 `TurnRunStatus::Aborted` 渲染只读警示条 |
| GPUI 目标状态同步 | `AgentStore::ingest_foreground_batch` 在 `TurnComplete` / `TurnAborted` / `GOAL_VERIFY_FAILED` / `GOAL_TURN_CAP` 后核对 `agent.goal_snapshot()` 并按需清零 `goal_active`，`reducer::background` 为 `goal-cont-*` 续跑回合追加顶部系统说明 |

回归用例：`zhuye-tools` `tool_execution_timeout_extends_default_but_respects_tight_caller_cap`、`zhuye-subagent` `call_subagent_tool_sync_uses_900s_timeout_while_async_uses_none`、`zhuye-rollout` `rotation_preserves_parent_session_id_in_new_active_file`、`zhuye-goal` `verify_with_model_forwards_model_name_into_chat_request`、`zhuye-core` `standalone_goal_mode_passes_nonempty_model_and_auto_continues_until_met` / `standalone_goal_verify_error_emits_error_event_without_looping`、`zhuye-gpui` `replay_marks_aborted_turn_unclosed_tools_and_unknown_phase_as_error` / `replay_records_failed_input_disposition_and_error_tool_result` / `subagent_badges_goal_sync_and_aborted_turn_notice_behave_consistently`。

### 3.47 Goal 预算无上限与有效用量计费、无进度熔断及终止显式错误（submodule `c5615f8` → `e3974ed`）

针对实测会话 `e98c3a44` 中开启 `/goal` 后首轮在 31 次迭代内因 `nudge` / `model_call` 误催 `FINAL ANSWER:`、且 `turn_runner` 将高达 127.9 万 raw `total_tokens`（92.9% 为 `cached_tokens` 重读）喂入 `zhuye-goal` 隐式 `DEFAULT_TOKEN_BUDGET = 500_000` 并静默清空 `goal` 退出的缺陷：

| 维度 | 处理 |
|---|---|
| `token_budget = None` 无上限与有效计费 | `zhuye-goal` `GoalState::from_enter` 仅在显式传 `Some(budget)` 时设预算，`None` 保持无 token 上限；`zhuye-core` `goal_effective_tokens` 先归一化未折叠分段再按 `(input - cached) + output` 计费；`on_turn_end_with_signals` 确保 `met` 优先于预算上限 |
| 无进度熔断与停机显式错误 | `zhuye-goal` 新增 `GoalStopReason` 与连续 3 轮无工具 `unmet` 熔断（`NO_PROGRESS_THRESHOLD = 3`）；`turn_runner` 在 `TurnComplete` 前按终态分别发射 `GOAL_BUDGET_EXCEEDED` / `GOAL_BLOCKED` / `GOAL_NO_PROGRESS`（附带剩余项与累计有效用量），并修正 telemetry `"goal_turn"` 字段口径 |
| 单回合触顶引导与 `[goal].max_turns` | `pre_loop` / `nudge`（`runtime.nudge-final-goal`）/ `model_call` 在 Goal 活跃态触顶时引导输出进展与剩余工作检查点而非 `FINAL ANSWER:`；`AgentConfig::goal_max_turns` 接入 `[goal].max_turns`，`zhuye-session`、`thread_factory` 与 `reload.rs` 支持首建快照与就地热更新（不强制重绑会话） |
| GPUI 状态刷新 | `AgentStore::ingest_foreground_batch` 将 `GOAL_BUDGET_EXCEEDED` / `GOAL_BLOCKED` / `GOAL_NO_PROGRESS` 纳入 `goal_snapshot()` 校验触发点，及时清零 `goal_active` 并保留错误消息卡片 |

回归用例：`zhuye-goal` `unbounded_goal_survives_large_usage_and_met_beats_budget_cap` / `no_progress_breaker_trips_only_after_three_toolless_unmet_turns`、`zhuye-core` `agent_config_goal_max_turns_filters_zero_and_shares_via_clone` / `goal_effective_tokens_excludes_cached_reads_and_repairs_legacy_unfolded` / `standalone_goal_unbounded_survives_million_cached_tokens_and_completes` / `standalone_goal_explicit_budget_counts_effective_tokens_and_emits_error` / `standalone_goal_no_progress_breaker_emits_error_after_three_toolless_unmet_turns` / `standalone_goal_max_iterations_avoids_final_answer_and_respects_goal_max_turns`、`zhuye-desktop-host` `hot_reload_updates_goal_max_turns_in_place_without_rebind`、`zhuye-gpui` `workspace_capsule_supports_section_collapse_fold_all_and_hide_button`。

### 3.48 会话级审批策略固定与 Goal / 后台自动续跑权限继承（submodule `e3974ed` → `2ab9ff2`）

针对实测会话 `9afe42c1` 在「完全访问（`FullAccess`）」下首轮正常运行 32 步后，自动进入 `/goal` Turn 2（`goal-cont-*`）却因内部构造 `ThreadSettingsOverrides::default()` 且后端未固定会话审批策略，导致 Turn 2 退回 `Auto` 并弹出权限批准请求的缺陷：

| 维度 | 处理 |
|---|---|
| 会话级固定权限槽 | `zhuye-core` `AgentConfig` 新增 `approval_policy: Arc<RwLock<Option<ApprovalPolicy>>>`（默认 `None`，随 `Clone` 共享），在 `turn_runner` 缺省时自动回退至会话固定策略与 `sandbox_default`（同时完整透传到 `NodeContext` 供子代理与 `.git` 写保护判断） |
| 自动续跑/唤醒继承 | `submission_loop::LoopState` 保存最近外部根回合 `last_turn_settings`；`goal-cont-*` 与 `bg-wake-*` 通过 `effective_continuation_settings` 优先读取实时固定策略并兜底沿用 `last_turn_settings`（消除 `Default` 丢权限与过时快照覆盖） |
| 桌面宿主每会话缓存与重绑恢复 | `MinimalAgentInner` 新增 per-session `pinned_approval_policies` / `pending_unbound_approval_policy` 缓存，由 `state/permissions.rs` 与 `services::agent::set_approval_policy` / `prepare_and_submit_turn` 写入；`thread_factory` 注入 `with_approval_policy` 与 `with_sandbox_default`，热重载强制重绑时自动带回固定权限 |
| GPUI 零竞态同步 | `session_effects::apply_permission_selection`、`agent_store_ops::sync_new_session_policies`（覆盖新建与切回历史会话）及 `worktree_submit` 同步固定已持久化 `ApprovalPolicy` 到宿主机与后端线程 |

回归用例：`zhuye-core` `agent_config_approval_policy_defaults_none_and_shares_via_clone`、`pinned_approval_policy_applies_to_default_turns_and_switches_live`、`goal_continuation_inherits_turn1_full_access_without_prompt`、`goal_continuation_prefers_live_pinned_policy_over_turn1_settings`、`idle_auto_wake_inherits_turn_approval_policy`、`zhuye-desktop-host` `prepare_and_submit_turn_single_bind_with_full_access_and_goal_preserves_goal`、`hot_reload_forced_rebind_preserves_pinned_approval_policy`、`zhuye-gpui` `complete_session_bind_syncs_saved_full_access_policy_into_host`。

### 3.49 Goal 自主续跑隐藏封装与智能滚动跟随/回底浮钮（submodule `2ab9ff2` → `fda396d`）

针对 `/goal` 自动续跑时内部提示泄漏为用户气泡（如会话 `a9d8f0d4`），以及 `/goal` 执行期间用户向上查看被强制拉回底部、缺少一键回底按钮的问题：

| 维度 | 处理 |
|---|---|
| 引擎隐式续跑封装 | `zhuye-core` `handle_user_input` 为 `SteeringPriority::Attachment` 挂载项补齐 `reminder::wrap_inline` 包裹且在 `goal-cont-*` 已含 `[goal continuation]` 时省略冗余中文唤醒文案；`build_goal_continuation_submission` 与 `zhuye-session` `queue_driver` 均包裹 `<system-reminder>` |
| 历史兼容与回放一致 | `zhuye-desktop-host::domain::session_title` 新增共享判定过滤新旧格式 `/goal` 续跑文本；`zhuye-gpui::stores::replay` 过滤后仅保留居中小号 `TurnItem::SystemNote`，不再产生伪用户气泡及误触发标题/编辑 |
| 智能滚动与一键回底 | `MessageScrollFollower` 消除微幅上滑死区与贴底吸回陷阱、追踪偏移基线防滚动条上拖失效与内容增高误断开、并禁止 `goal-cont-*` / `bg-wake-*` 抢夺滚动；`MessageListView` 在离开底部时于输入框上方渲染「回到底部」胶囊浮钮（`chat-scroll-to-bottom`）点击一键置底 |

回归用例：`zhuye-core` `standalone_goal_mode_passes_nonempty_model_and_auto_continues_until_met`、`zhuye-desktop-host` `filters_legacy_and_wrapped_goal_continuation_from_titles`、`zhuye-gpui` `replay_hides_goal_continuation_user_bubbles_for_wrapped_and_legacy_records`、`micro_trackpad_scroll_up_and_scrollbar_drag_stay_disengaged`、`streaming_growth_keeps_following_while_goal_cont_turn_does_not_steal_scroll`、`scroll_to_bottom_button_tracks_scroll_position_and_ignores_goal_continuation`。

### 3.50 单凭据 5xx/超时重试保护、失败诊断落盘与后台幽灵续跑抑制（submodule `fda396d` → `e48db9a`）

针对实测会话 `c77e74bb`（单凭据且无路由 fallback）中流式 `SSE_PARSE_ERROR` 重试至第 9 次后因单一 `5xx`/超时触发凭据冷却即提前 `ALL_CREDENTIALS_EXHAUSTED`、300s 读空闲超时直接打满 300s 重试预算、`InputDisposition.reason` 丢失具体错误与 `tried` 详情，以及失败后 25ms 内被已完成后台任务自动唤醒导致 `0ms` 二次失败的问题：

| 维度 | 处理 |
|---|---|
| 读空闲与总重试预算对齐 | `zhuye-llm` `providers/mod.rs` 新增 `DEFAULT_STREAM_READ_TIMEOUT = 120s`（覆盖 `anthropic`/`openai`/`google`/`responses`，建连仍封顶 `10s`）；`zhuye-core` `model_call` 将 `RETRY_TOTAL_BUDGET` 调整为 `1200s`，保证 `max_attempts = 10` 在极端超时下仍有充足预算跑完 |
| 单凭据 `5xx`/`Overloaded` 保护 | `retry.rs` 新增 `isolated_server_retry_base_ms` 与共享 `build_cooldown_reason`；`stream.rs` 将 `CooldownAndFailover` / `QuotaExhausted` 判定上移 `model_call/mod.rs`，当处于单凭据且无备用模型时遇到 `5xx` 或 `Overloaded` 不再首次冷却唯一凭据，而是按指数退避就地重试至用尽 `max_attempts`（`429 RateLimited` / `Auth` / `QuotaExhausted` 原冷却切池契约保持不变） |
| 失败诊断信息与 rollout 留存 | `model_call::record_failed_model_call` 输出包含 `tried` 链路的结构化 `tracing::warn!` 并持久化进 telemetry `model-io`；`turn_runner` 在 `.take()` 清空 `deferred_error` 前构造 `error:{code}:{message} [tried: ...]` 写入 `RolloutRecord::InputDisposition.reason`（兼容桌面重放 `replay_reconcile` 解析格式） |
| 失败后后台自唤醒抑制 | `submission_loop::SessionShared` 新增 `suppress_auto_bg_wake` 开关：当回合以凭据/重试/限流/鉴权耗尽失败收尾时开启抑制，阻断空闲后台任务完成立即触发 `bg-wake-*`；待用户主动发起下一轮 `Op::UserInput` 或正常完结后再解除抑制并如常携带挂起后台输出 |

回归用例：`zhuye-core` `isolated_server_retry_base_ms_matches_5xx_and_overloaded`、`single_cred_mixed_server_errors_burn_all_10_attempts_and_log_tried`、`single_cred_recovers_on_10th_attempt_after_9_timeouts`、`single_cred_rate_limited_still_cools_down_immediately`、`failed_turn_suppresses_auto_bg_wake_until_next_user_input`。

### 3.51 装配面审计补全：父子审批共享、侧通道安全继承、插件子代理装配与 ask_user_question 热重载（submodule `e48db9a` → `e790f44`）

submodule 前移到上游 `main` 五笔（`e48db9a8..e790f44c`，CI/profile/clippy/测试性变更，协议面零变化）之际的全量装配面审计（以上游 `headless.rs bootstrap_session` / `zhuye-session` 单源 / `zhuye/src/builder.rs` 为对照）发现 3 个真缺口 + 2 个轻缺口 —— 均为此前装配漂移残留，本轮全部闭合：

| # | 缺口 | 桌面闭合 |
|---|---|---|
| 1 | 父子代理 `ApprovalContext` 未共享 —— 子代理的 ToolApproval / AskUserQuestion / AskUser / HookApproval 回执提交到主线程后按 request_id 查父线程等待表查不到即静默丢弃（「审批弹窗能显示、裁决到不了子代理」） | `state/thread_factory.rs` 在 `bootstrap_subagents` 后以 `factory.approval_context()` 覆盖主线程 `cfg.approval_context`（headless `approval_context: Some(factory.approval_context())` 同款），MCP elicitation 等待表仍指向 agent 生命周期唯一实例 |
| 2 | 侧通道线程工厂自建缺上游 6 项继承 —— `approvals` 关（不装审批门）、`permission_resolver` / `yolo_classifier` / `yolo_threshold` 未继承（deny 规则失效）、sanitizer `None`（`[sanitize]` 脱敏不生效）、routing policy / telemetry / compact 主前缀槽未接，且共享主工具注册表（污染风险） | 侧通道装配抽到 `state/session_deps.rs::build_side_channel_driver` 单源，与上游 `zhuye_session::build_side_channel_factory` 同口径逐项继承；工具注册表改逐 spawn 独立复制（上游不变量「防止侧通道污染主工具集」）；桌面超集（sandbox 含 GUI 附加目录 / prompt_guard / InheritedPlanGate）保持 |
| 3 | `SubAgentFactory::set_cancel` 未接 —— 工厂持独立取消令牌，`Op::Shutdown` / 停止不级联取消在飞子代理 | `state/thread_factory.rs` 以 `cfg.cancel` 覆盖工厂令牌（headless `factory.set_cancel(cancel.clone())` 同款），child_token 挂到会话令牌之下 |
| 4 | `[ask_user_question].max_questions` 不在任何热重载词表（工具注册期定型，仅 install 跑一次）—— 改配置要重启才生效 | `state/reload.rs` 对 `ConfigSection::AskUserQuestion` 差异调用 `install.rs::resync_builtin_tools_on_config_reload` 重注册内置工具面（共享 registry 按名查找，无需重绑会话） |
| 5 | 插件 agents 能力的工厂是最小件（只挂 registry + skills）—— 声明 agents 的插件 spawn 时无父配置（角色提示词退化 embedded 库）、无 coordinator、子会话无 rollout 血缘、不进运行注册表（`Op::Interrupt { child_id }` 取消不到）、模型调用不落 model-io | `state/plugins/mount.rs` 补全 `set_parent_config` / `set_rollout_base`（父会话有 recorder 时）/ `set_runtime_registry` / `set_telemetry` / `apply_coordinator_from_config`（上游 `configure_plugin_subagents` 同口径） |

已知限制（待上游 API）：插件工厂的 `ApprovalContext` 仍是独立默认实例 —— 上游库门面与主会话共用同一工厂而桌面插件工厂是分立件，`SubAgentFactory` 无 `set_approval_context` setter；待上游补 setter 后把主线程审批表注入插件工厂（已在代码注释登记）。观察项：上游 `on_tools_synced → bump_cache_generation` 未镜像，正确性无损（引擎每轮按 `tools_fingerprint` 自动失效），仅多一次前缀重算。有意分叉保持：`McpServers` / `LspServers` 段外部改动不打扰会话（GUI 内编辑经 services 起停）。

回归验证：`cargo check --workspace --all-targets`、`cargo clippy -p zhuye-desktop-host -p zhuye-gpui --all-targets`、`cargo test -p zhuye-desktop-host`（含 perf budget）、`cargo test -p zhuye-gpui --features test-support`（170 用例）、manifest / op / event 三方奇偶全绿。

### 3.52 上游 crate 级能力覆盖审计（submodule `038b4e4`）

前移 submodule 后按「上游 47 个 workspace crate 逐一可性」做加严审计:桌面根清单已镜像全部 47 个继承键(清单奇偶要求),其中 **33 个被 desktop crate 直接依赖**,余 14 个未直依赖 —— 逐个核实其能力在桌面是否可用:

| crate | 判定 | 依据 |
|---|---|---|
| `zhuye-bm25` | ✅ 间接生效 | `zhuye-tools` 再导出 `bm25::{rank_lines, tokenize}`;桌面 `services/search.rs` 直接调用 + GPUI 搜索 BM25/Text 切换(§3.16 已登记) |
| `zhuye-compact` | ✅ 间接生效 | `zhuye-core` / `zhuye-session` 内装配 `Compactor`;桌面经 `bootstrap_m4` 的 `toml_trigger_tokens` + `compact_prefix_slot` 接入,压缩全在引擎内跑(§3.42 已登记) |
| `zhuye-recovery` | ✅ 间接生效 | `zhuye-session` 装配 `ActiveFileRecovery` + `SubagentRegistry::shared()`;桌面 `services/runtime_status.rs::recovery_state()` 读子代理注册表快照(§3.15 已登记) |
| `zhuye-wasm` | ✅ 间接生效 | `zhuye-plugin` 的 `wasm` 默认 feature 开启 → WASM hook/tool 随插件加载;桌面 `zhuye-plugin` 未关 feature(§3.13 已登记) |
| `zhuye-fs` | ✅ 引擎侧生效 + 桌面分叉 | 引擎侧经 `zhuye-config` / `zhuye-rollout` / `zhuye-tools` 传递生效;桌面自有状态文件走 `persistence.rs` 的 `write_atomic` / `SymlinkPolicy` 自实现(多出三态策略),属**有意的桌面加强**,非缺口 |
| `zhuye-git` | ✅ 部分间接 + 桌面自有实现 | checkpoint/rewind 经 `zhuye-tools::checkpoint` 再导出间接生效(桌面 `Op::Rewind` 可用);分支/PR 探测与 assistant 指令解析桌面走 `services/git/` 自跑 `git` / `gh` CLI(12 个操作,含 worktree / PR / commit),功能面覆盖 |
| `zhuye-git-tools` | ✅ 可安装即用 | 上游零 crate 依赖、以 `plugins/git-tools` 插件形态存在(需构建 `zhuye-git-tools-server` 二进制);桌面 `bootstrap_plugins_v2` 加载 `~/.zhuye/plugins` 磁盘插件表且有 `install_plugin` / `uninstall_plugin` 管理面 → 装上即生效,非缺口 |
| `zhuye-computer-use` | ✅ 桌面自有实现 | 上游零消费的插件形态抽象(`real` feature 默认关);桌面 `domain/media.rs` + `media_backend.rs` 自实现(`xcap` / `enigo`)+ GPUI 媒体页 —— §1 能力总览表本轮补行 |
| `zhuye-secrets` | ⛔ 上游尚未启用 | AES-256-GCM 加密密钥存储,但上游**仅** `zhuye-cli` 的 `secrets set/get/list/delete` 命令依赖,config schema 无 secret 引用机制(无 `$secret` / env 展开)→ 引擎无法消费加密存储,桌面亦无自动生效面。非桌面接线缺口(原 §3.27 那行「随引擎自动生效」登记失准,本轮修正) |
| `zhuye-audit` | ✅ 已接入 | 通过 `zhuye_session::open_session_audit_log` 写入不可绕过的权限/审批/沙箱审计日志（§3.54） |
| `zhuye-eval` | ⛔ 有意不接 | 独立 crate(断言库 + LLM judge + 批量 runner),上游仅自带 `bin/zhuye-eval-score` 自用;原登记写的是 `zhuye-core::eval`(另一 crate),本轮补正 |
| `zhuye-cli` / `zhuye-py` | ⛔ 有意不接 | 顶层 CLI router / PyO3 绑定,无 GUI 类比(§2 已登记) |

**结论**:上游 47 个 crate 中,桌面可直接使用的功能面已全覆盖;未直依赖的 14 个中 8 个经由桌面已依赖的核心 crate 间接生效或已有桌面等价实现,4 个属**上游尚未启用的独立能力库**(引擎侧无消费路径,接线无从谈起),2 个无 GUI 类比。**无新增真缺口**;本轮修正 3 处登记失准(secrets/audit 自动生效口径、`zhuye-eval` 登记对象、§1 缺 Media 行)。

观察项(非缺口,留待上游):①桌面权限裁决(allow/ask/deny + 理由)无不可绕过的审计留痕 —— `zhuye-audit` 上游尚未接线,待上游启用后接入;②桌面凭据明文落 `~/.zhuye/config.toml` —— `zhuye-secrets` 的加密存储在 config 侧无引用机制,需上游先补「config → SecretStore」读取路径（**观察项 ② 已在 §3.53 通过 `secret://<key>` + `build_client_auth` 闭合**）。

### 3.53 网页登录授权、SecretStore 密库引用与多模型提供商聚合（submodule `0106fa4` → `f2ef87b`）

针对模型提供商在配置与登录阶段存在的两大断层——（1）同一品牌（如智谱国内/海外、MiniMax、阶跃星辰、百度/火山/阿里等）此前拆成大量平铺卡片导致列表臃肿；（2）缺乏网页 OAuth / Device Flow 授权入口，`zhuye-secrets` 仅服务 CLI 命令而未打通 `[[model_group.credentials]]` 运行时消费链路（即 §3.52 `zhuye-secrets` ⛔ 项与观察项 ②）：

| 维度 | 处理 |
|---|---|
| 密库、线协议与配置装配（`zhuye-agent`） | `zhuye-secrets` 新增 `OAuthSecretPayload` / `OAuthSecretKind`（ChatGPT / Copilot / MiniMax Code / Xiaomi MiMo / Cursor / GenericOAuth）、`secret://<key>` URI 与 `lock_filename_for`；`zhuye-llm` 引入 `CredentialAuthResolver` trait、`AuthRequestProfile`（6 种线协议适配）、`send_with_auth_retry`（遇 401 单次强刷重放）、纯 Rust `CursorClient`（Connect + Protobuf）与智谱团队 / MiniMax / StepFun 套餐配额查询；`zhuye-config` 的 `CredentialConfig` 增 `auth_mode` / `extra_headers` 并允许 `api_key` 写 `secret://<key>`，由 `build_client_auth` + 5 类 OAuth 解析器（双检锁 + `fs2` 并发续期）与 `endpoint = "cursor"` 建池接管运行期认证 |
| 桌面宿主授权与探测（`crates/zhuye-desktop-host`） | `services::models` 将 presets 聚合为 18 个品牌家族（`presets_families_data` / `presets_resolve` 支持国内/海外站区与方案切换，新增 `Cursor` 与 `ApiFormat::CursorConnect`）；新增 `services::auth` 统一状态机（智谱 BigModel/Z.ai、StepFun、MiniMax Code、Xiaomi MiMo、Cursor、ChatGPT、GitHub Copilot、OpenRouter 浏览器与 Device Flow 授权，保留直连 HTTPS CLI 回调、单次 401/400 快败与 `secret://` 安全提交）；`auth_probe` / `auth_probe_special` 统一组凭据模型拉取（含 MiniMax Mavis `401/403` 匿名回退）、连通性测试与配额探测 |
| GPUI 原生界面闭环（`crates/zhuye-gpui`） | 设置页「添加供应商」收敛为两栏 9 行品牌聚合卡；详情页提供国内/海外与方案分段切换、`网页登录授权` 弹窗（显示目标域名与无痕切号提示）、`多账号凭据池`（优先切换、团队/OAuth 徽章、独立配额查询、移除）及右侧详情统一垂直滚动容器 `grp-detail-scroll`；「添加模型」弹窗改经 `list_group_models` 按模型组凭据拉取模型清单 |

结论：§3.52 登记的 `zhuye-secrets`「⛔ 上游尚未启用」与观察项 ②「config 侧无 secret 引用机制」已通过 `desktop-patches`（`0106fa4d..f2ef87b8`）在引擎与桌面双端正式闭合（待合回上游 `ZhuYe` 仓库）。

回归核验：子模块 `cargo clippy --workspace --all-targets` 零告警；`INSTA_WORKSPACE_ROOT="$PWD" cargo test -p secrets -p llm -p config` 全部通过（含 3 条 `snapshots` 与 doctests）；父仓 `cargo check` / `clippy` / `zhuye-desktop-host` / `frontend` / `static` 全绿。

### 3.54 安全护栏、扩展内置插件与调度/MCP OAuth 全链路接入（submodule `f2ef87b` → `ef1cf7e`）

统一补齐核心安全审计、扩展默认内置插件套件、多凭据策略路由/熔断器、HTTP MCP OAuth PKCE 与 GPUI 原生消费界面：

| 层次 | 关键增量 | 范围说明 |
|---|---|---|
| 上游引擎（`ZhuYe` → `ef1cf7e`） | `ApproveEdited` 参数修订裁决、`[model_discovery].tos_avoid` + `tos_sensitive`、`[sandbox].network_allowlist` + `strict_network`、`zhuye-audit` 审计日志、`HookEventKind::TurnSettled`；11 项扩展内置插件（`privacy-masking` / `deliverables` + `EventMsg::WorkspaceChanges` / `btw` / `arena` / `spill-locator` / `memory-curator` / `skill-curator` / `turn-meter` / `harness-profile` / `code-mode` / `workflow-dag`）、`RoutingStrategy`/`intent_routing`/`CircuitBreaker`、HTTP MCP OAuth PKCE（瞬时回环 `127.0.0.1:0`）；堆装 `AuthorizationOutcome::Blocked(Box<ToolResult>)` 修复工作区 `result_large_err` clippy 告警，`mount_sync_bundled_plugins` 同步对齐默认运行时插件；同步全套模块/配置/插件/工具与 SDK 文档（`ef1cf7e`） | 纯客户端/无头内置能力 |
| 桌面宿主（`zhuye-desktop-host`） | `state/plugins` 委托 `zhuye_session::{default_runtime_plugins, reload_runtime_plugins}` 并接线 `audit_log` / `network_allowlist` / `emit_locator` / `memory_editor` / `prompt_sections` / `traffic_transforms`；`services/plugins` 新增 `bundled_catalog.rs` & `ui_hints.rs`（20 项内置插件、`PluginUiHints`、`list_session_spills`、`ask_btw_side_question`、`run_arena_compare` / `submit_arena_vote`）；新增 `services/mcp_oauth.rs`（RFC 9728/8414 + PKCE + `zhuye-secrets`）；扩展 `skills`（候选隔离晋升/拒绝）、`memory`（`list_memory_stats` 溯源统计）、`sandbox`（`set_sandbox_network_policy`）与 `models`（熔断器诊断复位 + `tos_avoid`/策略编辑） | 不含服务端守护或远端远程控制器接线 |
| 原生前端与契约（`zhuye-gpui` & `tests/contracts`） | `EventMsg::WorkspaceChanges`（64 变体穷尽归约 + `events.json` 奇偶对齐）、审批 JSON 参数内联编辑、`TurnChangesCard` 交付物 `presented` 徽章、`SideChannelPanelView` 3 页签（含 `/btw` 与 `ArenaPanelView`）、`RoutingPanel` 策略/意图分流/熔断复位、`MarketplaceCandidates` 审批流、`Memory` 溯源徽章、`TraceTab::Plugins`、`Inspector` 溢出工件卡片、`Sandbox` 网络白名单与严格模式、`McpOAuth` 登录撤销 UI、`tos_sensitive` 与 `tos_avoid` 设置 | 保持 `RemotePageView` 编译但隐藏状态 |

### 3.55 submodule 升级至 `v0.1.21`（`fa8a6b9`）、Release 官方二进制插件与端侧模型加速下载及全量接线补齐

统一升级 `zhuye-agent` 至 Release `v0.1.21`（`fa8a6b94`），抽取共享镜像加速与断点续传引擎，并补齐此前遗留的插件 MCP、AST、Thinking 类型、权限 `resource_glob` 与 Composer 预填接线：

| 层次 | 关键增量 | 验证与边界 |
|---|---|---|
| 共享加速与下载底座（`domain::download_mirrors` · `services::download`） | 抽离 GitHub Proxy（`gh-proxy.com`/`ghfast.top` 等）与 HuggingFace（`hf-mirror.com`）故障转移策略（`AutoFailover` / `DirectFirst` / `CustomOnly`）、`.part` HTTP Range 断点续传、SHA-256 强制校验与防路径穿越/软链逃逸 `.tar.*`/`.zip` 解压；重构 `runtime_manifest` 与 `cef_download`/`cef_archive` 共用单一事实源 | `download_mirrors` 3/3、`runtime_manifest` 5/5、`browser_backend::cef` 8/8 |
| 官方 Release 插件、GGUF 与加速生态（`services::plugins` · `services::skills_accel`） | 新增 `release_catalog`（5 款官方独立插件 + `SHA256SUMS.txt` + 内置兜底）、`release_installer`（按 triple 或 `-universal` 下载校验、`MarketplaceName::inline()` 落盘并自动启用重载）、`model_downloader`（`LFM2.5-350M-GGUF` 预设、`GGUF` 魔数校验、自动写入 `memory-distill.model_path`、`LFM Open License v1.0` 合规提示）、`marketplace_ops`（`.tar.gz`/`.tgz`/`.zip`/目录导入、`uninstall_plugin` `@inline` 解析修复、`add_marketplace` GitHub tarball 镜像回退、`remove`/`refresh`/`discover`）；新增 `skills_accel` 多路加速 GitHub / `skills.sh` 技能安装 | `marketplace_ops` 与 `skills_accel` 含 `@inline` 安装卸载与本地市场闭环测试全绿 |
| 子模块全量接线补齐（`zhuye-desktop-host` · `zhuye-gpui`） | ① `mcp.rs` + `state/plugins/mount.rs` 新增 `new_plugin_mcp_manager`（`with_runtime_sync` 串行对账 + Elicitation + `McpToolInvoked`）并与 `services/mcp.rs` 合并展示；② `zhuye-desktop-host` 开启 `zhuye-ast/lang-all`（24 种语言）并在设置「行为」页（`sections_ast.rs`）展示；③ `message_rows.rs` 为 `ThinkingDeltaKind::{Summary, Raw}` 渲染徽章；④ `services::permissions` 与 `permissions_page.rs` 暴露 `resource_glob`；⑤ `NavController::open_chat_with_prefill` 贯通 `ComposerView` render 消费 | `cargo test -p zhuye-desktop-host` + `cargo test -p zhuye-gpui --features test-support` 全绿；`RemotePageView` 按 `docs/plans/ssh-remote.md` 维持受控隐藏 |

### 3.56 submodule 升级至 `14b77ac`（插件 `catalog.toml` SSOT 与桌面分发流水线整理）

将 `zhuye-agent` 指针从 `fa8a6b94` 更新至 `origin/main` 最新提交 `14b77ac3`（`ae1f0ce0` + `14b77ac3`），并将上游最新分发方案整理接入 `ZhuYe-Desktop`：

| 层次 | 关键增量 | 验证与契约 |
|---|---|---|
| 上游契约核对（`fa8a6b94..14b77ac3`） | Rust Crates、`Cargo.toml` 87 项依赖与 11 项 clippy lint 继承、协议面（`Op` 29 / `EventMsg` 64）及 `zhuye-session` 装配面**零变化**；上游确立 `plugins/catalog.toml` 为全部 16 项插件元数据唯一事实源，新增 `gen_release_notes.py` 与 `make_latest` 保护 | `manifest-parity.mjs`、`op-parity`、`event-parity` 全绿 |
| 桌面宿主 SSOT 与热修兼容（`services::plugins`） | 新增 `upstream_catalog.rs` 嵌入解析 `zhuye-agent/plugins/catalog.toml` 与预编译插件 `plugin.toml`，驱动 `release_catalog.rs` 与 `bundled_catalog.rs`；`release_catalog.rs` 与 `release_installer.rs` 支持独立热修 `release_tag` 覆写与单包 `<asset>.sha256` 回退校验（保持无校验拒绝安装 Fail-Closed） | `upstream_catalog`、`release_catalog`、`release_installer`（含 `wiremock` 单包 `.sha256` 场景）单测全绿 |
| 桌面 Release 流水线治理（`.github/workflows/` · `scripts/` · `tests/static/`） | 新增 `scripts/gen-desktop-release-notes.py` 生成桌面 `release.yml`（`make_latest: 'true'`）与浏览器扩展 `browser-runtime.yml`（显式补齐 `make_latest: 'false'` 防劫持 `/releases/latest`）的结构化 Fail-Closed 下载矩阵，并加入 `tests/static/release-workflows.test.sh` 静态门禁守护 | `release-workflows.test.sh` 全绿 |

### 3.57 submodule 升级至 `2531a2b`（Windows ARM64 原生支持、插件平台化多架构对齐与下线 32 位 `windows-x86`）

将 `zhuye-agent` 指针从 `14b77ac3` 更新至最新 `origin/main` 提交 `2531a2b7`：

| 层次 | 关键增量 | 验证与契约 |
|---|---|---|
| 上游契约核对（`14b77ac3..2531a2b7`） | Rust Crates、`Cargo.toml` 依赖键（87 键 + 11 clippy allow）及协议面（`Op` 29 / `EventMsg` 64）**零变化**；上游移除 `plugins/catalog.toml` 的 `has_universal` 与 `-universal.tar.gz`、在 4 款插件接入 `aarch64-pc-windows-msvc` 并切换至原生 `windows-11-arm` runner（`zhuye-plugin` 已支持 `bin/<triple>/` + `${PLUGIN_TARGET}` 解析） | `manifest-parity.mjs`、`op-parity`、`event-parity` 全绿 |
| 插件多架构多系统分发（`zhuye-desktop-host` · `zhuye-gpui`） | ① `upstream_catalog` / `release_catalog` / `release_installer` 移除 `has_universal` / `use_universal` 与旧 `v0.1.21` 固定锁死，默认追踪 `latest` 并补入 `aarch64-pc-windows-msvc`，Windows 优先选用 `.zip`，远端 `SHA256SUMS.txt` 拉取成功但缺当前架构时准确标注 `missing_in_release` 不伪造 URL；`download::extract_zip_archive_safely` 增 Windows Git Bash 下 `%SystemRoot%\System32\tar.exe` 回退；② `PluginInfo` 暴露 `bin_targets` 与 `host_bin_compatible` 多架构布局探测；③ GPUI 卡片去掉「通用跨架构包」开关，展示当前宿主目标、支持平台矩阵徽标、归档格式及缺包/不支持区分提示 | `release_catalog_tests`、`release_installer`、`upstream_catalog` 与 `plugins_tests` 全绿 |
| Windows ARM64 原生流水线与去 32 位（`.github/` · `scripts/` · `tests/`） | ① `setup-windows-target` 支持 ARM64 原生宿主自动识别（`arm64` vs `amd64_arm64`、优先 `Llvm\ARM64\bin`、避免交叉追加缺失的 `HostARM64\x64\link.exe`）；② `ci.yml` / `release.yml` / `browser-runtime.yml` 全量迁至 `windows-11-arm` 并启用原生单测、性能基线、L5 `e2e-native` 与 CEF `--self-check`，彻底移除 `windows-x86`（`i686-pc-windows-msvc`）；③ 修复 `package-browser-runtime.sh` 与 `tests/artifact/lib.sh` 在 ARM64 x64 模拟 Bash 下的宿主误判；④ `gen-latest-json.sh` / `gen-desktop-release-notes.py` 收口为 5 大发布平台契约 | `gen-latest-json.test.sh`、`release-workflows.test.sh`、`artifact-windows-pe.test.sh` 全绿 |

### 3.58 submodule 升级至 `cd21df9`（上游 README 与 CI 文档门禁治理、桌面 README 徽章行与 docs-gate 模式对齐）

将 `zhuye-agent` 指针从 `2531a2b7` 更新至最新 `origin/main` 提交 `cd21df9b`（`62ddd352` + `ff706109` + `cd21df9b`）：

| 层次 | 关键增量 | 验证与契约 |
|---|---|---|
| 上游契约核对（`2531a2b7..cd21df9b`） | Rust Crates、`Cargo.toml` 依赖键（87 键 + 11 clippy allow）、协议面（`Op` 29 / `EventMsg` 64）与 `zhuye-session` 装配面**零变化**；上游三笔均为文档 / CI 治理：README 平台矩阵收敛为速查表 + `<details>` 折叠完整矩阵（`62ddd352`）、双语 README 顶部接入居中徽章行（`ff706109`）、docs-only 推送 `paths-ignore` 跳过 ci/release 重型流水线且五项文档门禁拆分常驻 `docs-gate.yml`（`cd21df9b`） | `manifest-parity.mjs`、`op-parity`、`event-parity` 全绿 |
| 桌面 README 徽章行（`README.md` · `README.en.md`） | 两版 README 语言切换区下方接入居中徽章行（flat-square）：CI 状态（GitHub 原生）、license、release 版本、平台 `macOS \| Linux \| Windows`、架构 `x86_64 \| arm64`、MSRV 1.85+（取自根 `Cargo.toml` `rust-version`）、Python ≥ 3.10、gpui-fast、100% Rust、Release 资产总下载、stars；动态徽章端点逐一 curl 验证 200；移除与文字语言切换区重复的语言徽章 | `bash tests/run_all.sh static` 全绿 |
| 桌面 CI 文档门禁拆分（`.github/workflows/`） | 对齐上游 `cd21df9b`：新增常驻 `docs-gate.yml`（每次 push/PR 全量运行 L1 静态审查 —— 能力矩阵一致 / 文档新鲜度 / 契约奇偶 / 门禁自测，不受 paths 过滤，文档漂移在任何提交上即时拦截）；`ci.yml` 对 docs-only 推送（仅 `**.md` 与 `docs/**`）加 `paths-ignore` 并整体迁出 `static-audit` job（`package-and-perf` 双腿 `needs` 同步移除）；`audit.yml` 加同款 `paths-ignore`（docs-only 推送不可能变更 `Cargo.lock`，周一 cron 全量扫描不受影响）；本仓库 `release.yml` / `browser-runtime.yml` 仅 tag 触发，无需过滤；`ci-retry.yml` 按 API 动态取失败 job，无需改动 | `bash tests/run_all.sh static` 全绿；六个 workflow YAML 全量解析校验通过 |

### 3.59 submodule 升级至 `v0.1.23`（`e10ad34`）与浏览器 CEF 扩展动态追踪最新 Release

将 `zhuye-agent` 指针从 `cd21df9b` 更新至最新 `origin/main` Release `v0.1.23`（`e10ad34e`），并修复桌面端 CEF 浏览器扩展安装与发布流水线：

| 层次 | 关键增量 | 验证与契约 |
|---|---|---|
| 上游契约核对（`cd21df9b..e10ad34e`） | Rust Crates、`Cargo.toml` 87 项依赖与 11 项 clippy lint 继承、协议面（`Op` 29 / `EventMsg` 64）与 `zhuye-session` 装配面**零变化**；上游仅包含版本号 bump 至 `0.1.23`、README PyPI 徽章/SDK 文档更新与 `tests/verification/differential.py` 稳定性修复 | `manifest-parity.mjs`、`op-parity`、`event-parity` 全绿 |
| 动态追踪与同步发布（`.github/workflows/` · `domain::browser` · `browser_backend`） | `.github/workflows/release.yml` 新增 `browser-runtime` `workflow_call` 作业，每次推主版 `v*` 自动构建全 5 平台 CEF OSR 扩展并合并附着到同版 `v*` Release（同步刷新 `browser-runtime-latest`，`make_latest: 'false'`；保留 `browser-runtime-v*` / `workflow_dispatch` 热修入口）；`gen-desktop-release-notes.py` 支持 `--browser-assets-dir` 联合矩阵与 Fail-Closed；客户端移除硬编码钉定，按 `browser-runtime-latest` → `v<CARGO_PKG_VERSION>` → Atom / API / HTML（兼容 `v*` 与 `browser-runtime-v*`）优先发现匹配 `IPC_PROTOCOL_VERSION` 的扩展清单 | `runtime_manifest`、`cef_download`、`cef_installer` 与 `release-workflows.test.sh`（4/4 用例）全绿 |
| 打包/加载/校验与 UI 错误提示（`zhuye-browser-host` · `services::download` · `zhuye-gpui`） | 新增 `crates/zhuye-browser-host/build.rs` 为 Linux 注入 `$ORIGIN` rpath，并在 `CefSidecarEngine::connect` 与 `package-browser-runtime.sh --self-check` 注入 `LD_LIBRARY_PATH`；修复 `download::parse_symlink_from_tar_verbose` 截断含空格路径（macOS `Chromium Embedded Framework.framework`）的缺陷；补齐 Windows CI CMake/Ninja `GITHUB_PATH` 传播与可选 DX12 DLL 复制；统一 `is_cef_status_error` 识别「失败/不可达/404」状态并渲染重试横幅 | `download_tests`、`browser::tests` 与 `bash tests/run_all.sh static` 全绿 |

### 3.60 submodule 升级至 `b8b1289`（`zhuye-code-search` 代码索引检索插件全链路接入与 Windows CI 修复）

将 `zhuye-agent` 指针从 `e10ad34e` 更新至 `origin/main` 最新 `b8b12892`（新增 `zhuye-code-search` crate、`plugins/code-search/` 清单及 `plugins/catalog.toml` 的 `[binary_local]` 条目），完成桌面宿主、内置 `--mcp-code-search` stdio 入口与 GPUI 扩展中心卡片全链路接入，并修复 Windows CI 两项阻断故障：

| 层次 | 关键增量 | 验证与契约 |
|---|---|---|
| 上游契约核对（`e10ad34e..b8b12892`） | `Cargo.toml` 87 项依赖与 11 项 clippy allow、协议面（`Op` 29 / `EventMsg` 64）与 `zhuye-session` 装配面零回归；工作区与 `zhuye-desktop-host` 直接依赖新增 `zhuye-code-search`（零重复配置与模式解析逻辑） | `manifest-parity.mjs`、`cargo check --locked --workspace --all-targets` 全绿 |
| 宿主生命周期与内嵌 stdio 代理（`services::plugins::{code_search, code_search_shim}` · `main.rs`） | `upstream_catalog` 新增 `binary_local` 分类；`bundled::validate_plugin_config` 接入 `code-search` 模式与 URL 归一化校验；`code_search` + `code_search_shim` 暴露状态诊断（Remote / Local `coidx` / Degraded）、一键暂存安装、`coidx` 工具链目录绑定热重载，并在 `zhuye-desktop --mcp-code-search` 提供发布包零 Cargo 依赖的 stdio MCP 入口 | `code_search_tests`、`upstream_catalog`、`bundled` 与 `services::plugins`（17/17）全绿 |
| GPUI 扩展中心与 Windows CI 修复（`zhuye-gpui` · `download/tests.rs` · `tests/`） | 扩展中心新增 `code_search_card`（安装/启用、绑定 `coidx`、配置跳转、`/code-search` 预填）与 `marketplace.cs*` 双语词条，`marketplace_ops` 保存插件配置时保留磁盘既有字段；修复 `download::tests` Windows `-D unused-imports`、`tests/lib.sh` MSYS2 DLL 复制及 `e2e-deps.test.sh` `BASH_ENV` 污染 | `plugins_tests`（4/4）、`services::download`（3/3）与 `e2e-deps.test.sh`（9/9）全绿 |

### 3.61 submodule 升级至 `2b723bc`（`v0.1.24` 插件化收拢、`PluginProfile` 与无 `zhuye-` 目录重构）

将 `zhuye-agent` 指针从 `b8b12892` 升级至 `origin/main` 最新 `2b723bc2`（覆盖上游 crate 目录/`[package].name` 去除 `zhuye-` 前缀、`.gitmodules` / `third_party/agent-browser` 移除、三项核心内置插件化与 `PluginProfile::{Standard, Pure}`），全量完成桌面宿主与 GPUI 消费面接入：

| 层次 | 关键增量 | 验证与契约 |
|---|---|---|
| Manifest / 协议 / `zhuye_protocol` 统一（`Cargo.toml` · `tests/contracts/` · `gpui`） | 根 `Cargo.toml` 同步全量 49 个上游 crate 的双键依赖映射（`zhuye-X` 别名 + 裸名继承）并移除嵌套模块引用；协议清单扩为 `Op` 30（`QueryPlugins`）/ `EventMsg` 66（`PluginsConfigured`、`PluginState`）；全工作区与 GPUI 移除 `zhuye-goal` 直依，收敛至 `zhuye_protocol::{GoalState, GoalStatus, GoalVerdict}` | `manifest-parity.mjs`、`op-parity.mjs`、`event-parity.mjs` 与 `contract_tests` |
| 核心行为插件化与作用域热重载（`desktop-host/src/{state,services}`） | 接入 `plan-mode`（`PlanModePlugin`，核心内置工具表收拢为 25 项）、`goal-mode`（`GoalModePlugin` 接管 `goal` 工具/控制器与 `[goal].max_turns` 指纹热重挂，`exec_tools` 仅保留 `goal-queue` `queue` 工具）与 `smart-prompt`（`SmartPromptPlugin` 托管 `ActivePromptPolicySnapshot` 与 `pending_unbound_prompt_selection`，重绑经 `construct_thread_with_prompt` 保留提示词）；全量内置开关与工具门迁至 `*_with_profile`（`lsp` 尊重 `Pure` 白名单），`bundled_catalog` 同步 23 项内置插件（含 `goal-mode.max_turns`） | `desktop-host` 单测、`state::{reload,plugins,exec_tools,install}` 与 `services::plugins` 单元测试 |
| GPUI 预设切换与能力摘要（`gpui/src/{stores,ui}`） | `stores::reducer` 穷尽匹配全部 66 个 `EventMsg` 变体并将 `PluginsConfigured`/`PluginState` 写入 `AgentState::plugin_capabilities`（切换/退出会话与测试重置同步清理）；Marketplace `Plugins` 页新增 `PluginProfileCard`（`Standard` / `Pure` 预设切换与活跃/禁用能力摘要）及双语词条；设置页同步 `bundled_plugin_enabled_with_profile` | `gpui --features test-support`、`plugins_tests` 与 `contract_tests` |
| 自有 Crate 去品牌命名重构（`crates/{browser-ipc,browser-host,desktop-host,gpui}`） | `crates/zhuye-*` 目录及其 Cargo `[package].name` 统一去除 `zhuye-` 前缀，显式保留 `[lib].name = "zhuye_*"`、二进制文件名（`zhuye-desktop`、`zhuye-browser-host`、`zhuye-browser-helper`）与 `zhuye-agent/` 子模块目录不变，并同步根 `Cargo.toml` 成员/依赖映射、CI、构建/发版脚本、门禁与全仓文档 | `cargo metadata`、`cargo check/clippy/fmt`、`tests/verification` 与 `static`/`frontend`/`backend` 全绿 |

### 3.62 submodule 升级至 `b135f56`（上游文档精简与下游迁移脚本移除）

将 `zhuye-agent` 指针从 `2b723bc2` 升级至 `origin/main` 最新 `b135f56b`。上游两笔提交仅涉及文档与脚本清理，协议面（`Op` 30 / `EventMsg` 66）、Crate 与依赖清单均零变化：

| 上游提交 | 内容 | 桌面端影响 |
|---|---|---|
| `787e404b` | 移除 `docs/development`、`docs/guides/{cli,sdk}` 中下游 CLI/Desktop 接线章节与交叉链接 | 无（桌面端文档不引用） |
| `b135f56b` | 删除 `scripts/migrate_downstream_paths.py`、`tests/test_migrate_downstream_paths.py` 与新旧路径对照表 | 无（桌面端已完成去前缀迁移，无引用） |
