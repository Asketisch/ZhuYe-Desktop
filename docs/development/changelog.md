# 更新日志

烛夜 ZhuYe 桌面端的所有重要变更均记录于此。格式遵循 [Keep a Changelog](https://keepachangelog.com/)，版本号遵守[语义化版本](https://semver.org/)。

## 未发布

- **修复 Windows CI 验收把「桥未启用作用域」误判成驱动故障（`crates` · `tests`）**：端到端驱动在桥启动后、回合终态与关闭前都会调用 `__flush_scoped` 排空作用域事件，而该命令只有设置 `ZHUYE_BRIDGE_SCOPED` 的桥才提供；Windows SSH 验收用的是未启用作用域的桥，于是 `ci (windows-x64)` 在「Run Windows OpenSSH acceptance」步骤以 `IpcError: __flush_scoped failed: 作用域事件未启用或已断开` 失败。修法是让桥在 ready 帧自报 `scoped` 能力（`ZHUYE_BRIDGE_SCOPED` 存在即为 true），驱动按该能力决定是否排空：未启用时不再调用屏障，启用时排空语义不变；`tests/live/test_desktop_driver.py` 补 4 条回归用例（回合终态与关闭两处 × 启用/未启用），并用未启用作用域的真实桥复现启动—关闭全链路确认无故障。

- **修复 CI ubuntu 作业因桌面物料清单缺失而红灯（`.github` · `tests`）**：桌面物料清单门禁接入端到端脚本后，CI ubuntu 作业以 `ZHUYE_E2E_AUTO_BUILD=0` 运行，而全新检出的工作区没有 `target/desktop-verification/gateway.json`，网关门禁在物料校验阶段直接失败（`ci (ubuntu)` 第 8 步「桌面物料清单存在」）。修法是在 Debug 构建步骤内追加 `python3 -B tests/verification/desktop_build.py gateway` 登记物料：沿用该步骤同一 `RUSTFLAGS`，cargo 增量命中不重复编译（实测登记耗时约 5 秒），登记出的二进制路径与 CI 导出的 `ZHUYE_DESKTOP_IPC_BIN` / `ZHUYE_REMOTE_HOST_BIN` 完全一致，校验得以通过；门禁在清单缺失且禁用自动构建时补出登记命令提示；`tests/static/desktop-material.test.sh` 增补「清单缺失 + 禁止自动构建」反例自测锁定该路径。

- **缺陷回归登记与可靠性门禁（`tests` · `scripts`）**：新增 `tests/REGRESSIONS.md` / `tests/regressions.json`，每条用户可见缺陷对应测试文件和用例名；静态检查发现登记用例不存在即失败。使用清单与缺陷登记分开。`tests/verification/reliability.json` 补上 `state/**`、`domain/**`、`desktop_ipc_bridge` 与 `tests/live/**`。本地预检打印可靠性选择器输出。网关套件把每个场景的墙钟耗时写入 `desktop-e2e-timing.log`。`tests/COVERAGE.md` 改为引用使用清单，不再用场景数量代替覆盖结论。
- **网关端到端回归场景（`tests`）**：新增 8 个网关场景，覆盖在途热切换、小窗口超限收口、空闲计划批准与未命中审批报错、同工作区计划隔离、断流中止终态、强杀后挂起交互恢复、Traces 分片轮转、插件 MCP 工具名规整，以及密钥回写、自定义 `ZHUYE_HOME`、非法配置、非 Git/未跟踪文件和工作区切换/移除。`cross_process_restart` 改为断言重启后的上下文进入下一轮请求体。
- **切会话不再取消后台计划审批（`desktop-host`）**：会话退居后台时停放其插件运行时，不再把仍存活的线程当成 `SessionEnd` 卸载。切回后未决计划审批仍在，空闲批准可以继续执行。
- **同版跨端比对发现桌面侧交互记录重复落盘（`tests` · `desktop-host` · `zhuye-agent`）**：同版比对把同一脚本任务分别交给上游 `serve` 与桌面桥独立判定，J02（先读后写再读回）与 J09（跨进程续聊）两端一致通过；J03（审批拒绝）在两端各自判定均通过后仍报分歧，首处分歧定位到回放记录：桌面侧同一 `request_id` 各落了两条 `interaction_request` 与 `interaction_resolution`，服务端各一条。已定位到持久化路径差异：`abilities/tools/src/approval/gate.rs` 的 `register_pending` / `resolve_pending` 同时走 `save_pending_interaction` / `mark_interaction_resolved` 与显式 `rec.record(...)` 两条写入路径，桌面侧两条都落进同一会话 JSONL 而服务端只有一条；归属（宿主 recorder 接线与引擎自带写入器并存，或上游写入器重复）尚未做最小复现确认，修复须按 `SUBMODULE.md` 走上游流程或落在宿主侧。本轮按「不放松断言换通过」处理，保留为 J03 的真实分歧并在报告里给出首处分歧位置。
- **跨引擎与桌面端端到端回归体系（`tests` · `desktop-host` · `gpui`）**：新增 `tests/verification/` 行为清单与适配器体系——`agent_coverage.json` 按 20 组旅程（J01..J18 用户旅程 + J19/J20 两条贯穿任务）× 分支 × 层登记桌面场景、上游场景、Rust 测试与带到期日的缺口，`check_agent_coverage.py` 离线核对清单与源码事实（必需断言用 AST 从场景抽取，缺基线、错配或漏登记即报错）；`agent_upstream.py` 锁定版引擎接入（functional 583 例、CLI 网关 87 例、gitlink 升级差分 5 用例 + 跨版本续聊均实跑通过，物料按 SHA 复用稳定导出副本，构建期间源码变化即阻断）；`agent_parity.py` 同版跨端比对（`serve` 与桌面桥各自独立判定后再比较归一化投影）；`select_reliability.py` 按变更路径选择任务（含重命名、删除与 gitlink 变化），`runner.py` 解析真实用例计数而非只信退出码。桌面端补齐 P0 旅程场景与两条贯穿任务（计划→压缩→重启复查、挂起审批→模型热切→断流→中断续做），场景注册表合并两套清单后为 15 组 66 场景（自有旅程场景 43 个，另有 `regressions` / `usage` 两组 23 个场景按清单 `delegated` 整组委派给 `tests/regressions.json` / `tests/agent_usage.json`，校验器核对委派场景确被对应清单登记、不得重复归属，回执门禁忽略委派场景回执）；回执门禁要求同版本、同批次且清单必需断言齐全才允许 PASS，缺口层不再被误当场景名；委派场景回执按并行清单裁决（`agent_usage.json` 断言优先，`regressions.json` 仅登记用例时校验业务断言形态），远端按旧宽松驱动编写的非成功回合与 `wait_turn_end` 调用已改为显式 `expected` / `sub_id`，非法配置 `ready=false` 启动不再误记桥故障。宿主侧把每轮事件消费抽为生产函数 `forward_turn_stream` 并补 4 条真实通道关闭回归（已收尾 / 未启动 / 无轮次标识 / 观测模式）。桌面物料清单 `desktop_build.py` 接入端到端门禁：源码身份或二进制摘要与清单不符一律拒绝，`--no-build` 只跳过构建不跳过校验。原生窗口交互驱动、带泵 GPUI 的贯穿任务覆盖与真模型质量评估仍按缺口登记，未接入 CI。
- **桌面侧严格假网关与桥测试驱动（`tests` · `desktop-host`）**：网关轨改用 `tests/live/desktop_gateway.py` 的 `DesktopScriptedGateway` 子类，默认校验工具名、工具调用/结果配对、非空内容块与放宽后的角色交替；场景显式声明 `gateway_window` 时再校验请求上下文规模。非法请求回 400，场景结束前断言违规日志为空。压缩场景的引擎小窗口只用于触发 compact，不自动变成假网关硬拒绝阈值。子类同时提供分块慢速流、挂起闸门、首包前/文本/工具参数/思考断连、重试耗尽与按会话隔离脚本。无头桥新增仅测试驱动命令 `zhuye_prepare_and_submit_turn`、`zhuye_switch_active_group`、`zhuye_resume_goal`，生产界面调用不变。

## 0.1.9 — 2026-12-31

- **修复 main 分支 CI 红灯：父仓 fmt / 品牌名卫生 / 依赖漏洞与上游子模块三项门禁（`crates` · `.cargo` · `zhuye-agent` · `tests`）**：父仓按 `cargo fmt` 重新格式化自有 crate（`desktop-host` / `gpui` 共 9 个文件，纯排版），把热切换注释中的第三方 agent 产品名改为中性表述以通过品牌名卫生门禁；`Cargo.lock` 升级 `zbus` 5.19.0 → 5.19.2、`zvariant` 5.15.1 → 5.15.2（修复 RUSTSEC-2026-0740 / 0741），移除对应豁免；`eventsource-stream` 0.2.3 的首部 UTF-8 BOM 切片 panic（RUSTSEC-2026-0733，上游尚无修复版本）在子模块 `llm` provider 内以 `strip_sse_bom` 于送入 SSE 解析器前剥离 BOM（含跨 chunk 边界）修复，父仓审计仅保留带理由的豁免条目。
- **消费上游 `zhuye-agent` v0.1.37 并同步能力矩阵审计锚点（`zhuye-agent` · `docs`）**：上游在 `d9ccb34` 基础上完成四处版本号 0.1.36 → 0.1.37 同步与 `Cargo.lock` 刷新，并发布 `v0.1.37`（CLI + Python/TS SDK 统一版本）；父仓 submodule 指针前移 `d9ccb34d` → `da6ffc4e`，`docs/architecture/capabilities.md` 与 `capabilities.en.md` 的「最近审计」锚点同步为 `da6ffc4`（协议面仍保持 `Op` 46 / `EventMsg` 76、上游 42 crate、`[workspace.dependencies]` 89 键）。
- **修复父仓 clippy 门禁：热切换参数收敛 + 去掉 Copy 类型上的多余克隆（`desktop-host` · `docs`）**：fmt 红灯清除后父仓 `cargo clippy --all-targets`（清单级 `clippy::all = "deny"`）暴露出此前被 preflight 挡在后面的 4 处存量拒绝项——`sync_background_model_hot_switch` 的 8 个平铺参数触发 `too_many_arguments`（8/7），以及子模块把 `TriggerPolicy` 改为 `Copy` 后父仓两处多余 `.clone()` 触发 `clone_on_copy`。修法：热切换参数收敛为 `session_coordinator::BackgroundHotSwitchParams` 结构体（不以 `#[allow]` 掩盖），`TriggerPolicy` 改为按值传递；行为等价，热切换语义与前台 / 后台同步路径不变。
- **同步上游 `zhuye-agent` 修复 CI 红灯（`zhuye-agent` · `tests`）**：子模块 `cargo fmt --all` 与 `cargo clippy --workspace --all-targets -- -D warnings` 全绿（telemetry 分片排序改用 `sort_by_key(Reverse)`）；功能测试 `G1`（plan 与 goal 正交）此前在 `goal-cont-*` 首轮 `turn_complete`（仍 `has_pending_continuation=true`）即发 probe，与自动续跑竞速导致断言误判，改为等待续跑收敛（`has_pending_continuation=false`）后再发 probe，且只校验本轮新增消息而非整段会话历史；plan 快照落盘路径随上游会话隔离目录 `.zhuye/plan/sessions/<session_id>/` 同步更新三处功能用例断言。

- **模型供应商预设不再预置默认模型，并按平台 × 协议联动 Base URL 与 API 格式下拉（`desktop-host` · `gpui`）**：清空全部预设的 `default_models`，新建供应商后由用户手动添加或从端点拉取模型；新增「平台 × 协议」端点矩阵（`presets_data_formats.rs` 与智谱 / 全球预设分片），为 GLM Coding Plan / 标准 API、Z.ai、Kimi、MiniMax、DeepSeek、阿里云百炼、Xiaomi MiMo、腾讯 TokenHub、火山方舟、StepFun、OpenAI、xAI、OpenRouter 补齐 Anthropic / Responses / Chat 端点变体，切换 API 格式时自动联动官方 Base URL；「API 格式」下拉经 `supported_formats_for` 按所选平台实际提供的协议过滤（如 GLM 不列 Gemini / Ollama / Cursor），自定义代理 URL 或自定义供应商时放开全量；切换国内 / 海外区域时保持当前协议（`pick_variant_for_region`）。

- **发版脚本补无 `gh` CLI 时的人工核验入口（`scripts`）**：`--skip-remote-check` 分支新增 `print_manual_gate_checklist`，打印本仓与上游 `ci` / `docs-gate` 的工作流页面地址，便于无 `gh` 环境下自行核验远端绿灯再打 tag。
(无)

## 0.1.8 — 2026-12-30

- **修复两段式发版脚本阶段一静默中止（`scripts` · `tests`）**：`scripts/create_tag.sh` 的 `bump_promote_and_refresh_lock` 把「锁文件已被刷新」检查写成函数末尾的 `&&` 链；锁文件一旦真的产生 diff（`cargo check` 刷新成功），`git diff --quiet` 返回 1，函数即以 1 退出，`set -e` 下 `--prepare` 无任何提示直接中止。改为 `if git diff --quiet` 判定（diff 为空才报错），并在 `tests/test_release_gate.py` 补回归用例（真实函数 + 临时仓库 + cargo 桩）。
- **修复 `global-hotkey` 升级后全局热键编译失败（`gpui` · `crates/gpui/src/os/tray.rs`）**：dependabot 将 `global-hotkey` 升到 0.11（内含 `keyboard-types` 0.8）后，规范已废弃的 `Modifiers::SUPER` 在仓库 `warnings = "deny"` 下直接编译失败，导致 `main` 分支 `ci (macos)` 的 `cargo clippy --locked` 红灯；全局热键（Cmd+Shift+Space）改用 `Modifiers::META`，与 `global-hotkey` 自带的 `CMD_OR_CTRL` 口径一致。
- **同步上游 `zhuye-agent` 至 `v0.1.36`（`d9c94cbb`）（`zhuye-agent` · `docs`）**：父仓 submodule 指针由 `4eaa0688` 前移至上游 `zhuye v0.1.36`（`d9c94cbb`，已随该 tag 发布 GitHub Release、PyPI 与 npm），含 MCP 工具名规整补丁 `aa4bbdc7`、上游功能测试流式 delta 聚合断言修复 `9df17178` 与上游 CI 超时上限修复 `79f21560`（13 个 job 全部补 `timeout-minutes`，示例冒烟自带超时，避免死循环独占 runner）；协议面保持 `Op` 46 / `EventMsg` 76 不变，能力矩阵审计锚点同步为 `d9c94cb`。
- **修复切换 MiniMax 等严格 Anthropic 兼容端点后插件 MCP 工具导致持续 400（`zhuye-agent` · `desktop-host`）**：`zhuye-agent` 子模块新增 `desktop-patches` 补丁 `aa4bbdc7`（已合入上游 `main`，随上游 `zhuye v0.1.36` 发布），在 `mcp` 客户端命名源头新增 `mcp_tool_full_name` / `mcp_tool_prefix` / `mcp_server_key` / `sanitize_tool_segment`，将插件作用域 `plugin:<id>:<server>` 等 server 名与工具名统一规整为 `^[A-Za-z0-9_-]{1,64}$`（非法字符如 `:`/`@` 替换为 `_`，超长截断并追加 `_<8位SHA-256>` 避免碰撞，合法短名逐字节不变），同步 `manager` 注册/刷新/反注册共用前缀与文档/测试；修复 `remote-connect@inline` 等插件 MCP 工具在 `minimax/DeepSeek-Flash` 端点触发 `invalid params, 400 (2013)` 的问题。`mcp` 单测 93 项、集成测试 10 项与 `desktop-host` 单测 672 项通过。

## 0.1.7 — 2026-12-30

- **同步上游 `zhuye-agent` 紧急补丁并强化未完成回合告警与无上限策略（`zhuye-agent` · `desktop-host` · `gpui`）**：升级 `zhuye-agent` 子模块至 `v0.1.35`（合入 `desktop-patches`：修复 `read_before_edit` 写后刷新 `mtime` 支持同文件连续编辑、Plan 批准重置阶段迭代与抓取计数、非 `web_fetch` 批次抑制同域名提醒、`nudge-final` 提前收口诚实上报 `MaxIterations`、`max_iterations = 0` 主代理默认无上限 / 子代理兜底 32）；支持单回合迭代上限热更新及设置页快捷档位；非 `Success` 终态输出双语系统提示与告警 Toast，并从 `InputDisposition("promoted")` 恢复未完成终态。
- **修复远程 Web 折叠排版、支持远端实时会话发现附着并解耦插件版本（`remote-ipc` · `remote-host` · `desktop-host` · `gpui` · `scripts`）**：远程 Web 将连续思考与工具步骤收拢为默认折叠的活动组，剥离 `<system-reminder>` 泄漏，修复中文主机名闪烁与 Toast 样式，实时 `turn_complete` 与回放 `input_disposition(promoted)` 透出未完成回合提示；新增 `/v1/live-sessions` 与 `/v1/sessions/{sid}/snapshot` 接口，桌面侧栏并发拉取并自动附着正在进行的 Tailscale 远端会话；`remote-connect` 扩展解耦桌面主版本独立维护 SemVer（`0.1.7`）。

## 0.1.6 — 2026-12-29

- **Rust 单文件上限调整为 800 行（`tests` · `docs`）**：`tests/static/analyze.mjs`（`MAX_LINES = 800`）、`line-count.node.mjs` 边界测试及 54 份规范文档（`AGENTS.md` / `crates/**/AGENTS.md` / `tests/`）统一更新为 800 行预算。
- **P0 止血、安全与状态一致性加固（`gpui` · `desktop-host` · `browser-host`）**：
  - 终端/浏览器消费按键后 `stop_propagation()` 防止 `Esc` 冒泡误中断回合，根视图增加授权弹窗保护；接入 `compact_density` 至 `ThemeState::set_prefs`、`message_list` 与 `sidebar_row`，切换外观时清除社区主题锁定并新增恢复内置暖石墨动作。
  - 修复 `browser-host` `download_dir` 锁中毒对共享 `temp_dir()` `chmod 0o700`、`cef_ipc` 改用规范化路径并移出锁外投递帧、`EngineFault` 清理死句柄并透传故障文案、`cef_engine` 关闭改走 `spawn_blocking`。
  - 补全 `config/redact` 对 `web_search.proxy`、`notifications.webhook_url` 与 `plugins.marketplaces.<name>.{url,headers}` 的脱敏/还原及重复 query 键按序匹配；`desktop-permissions.json` 与 `gpui-prefs.json` 损坏时先备份 `.corrupt.<ts>`；`plugin_disk_lock` 改为 fail-closed；`shell_sessions` 补 Windows `CREATE_NO_WINDOW`。
  - 后台会话、重同步 `resync_gen`、5 类交互回执失败回滚 + Toast、`failover_verdict` 收紧 `unauthorized`、`editor_store` 逆序撤销 + 上限 128 + `pending_gen` 竞态校验、`browser_store` 按标签隔离帧、`event_gap` 重绑归零、事件归约与回放补齐 `ApprovalKind::Plan`/`PendingInteractions`/`SessionTitleUpdated`/`SessionForked`/`SteerQueued`/`HookStarted/Finished` 与 `Compaction.tokens_saved`。
- **性能去阻塞、终端 CJK IME 与插件加固（`gpui` · `desktop-host`）**：
  - `TerminalView` 新增 `widgets/terminal/ime.rs` 实现 `EntityInputHandler` 与光标 cell 候选框跟随（并修复 `TerminalView` 与兄弟点位 `BrowserCanvasView` 中 `window.handle_input` 误在 `prepaint` 阶段调用导致的 `gpui-fast` 断言 panic）；`CommandPaletteView` 增加过滤结果缓存与 `ScrollHandle`；`message_items.rs` 改进 `hash_str_edge` 并预建 `turn_id -> deliverables` 索引消除 O(T×C) 全扫；`complete_tool` 清空流缓冲；`i18n/overlay` 增加 `AtomicBool` 快路径并补 Windows `GetUserPreferredUILanguages`。
  - `external_engine` / `skills_accel` / `services::memory` 移入 `spawn_blocking`；`git/local_at`、`shell_env`（进程组 `SIGKILL` + 512 KiB 缓冲上限）、`services::pty`（上限 16 + 错误路径回收子进程）、`services::search`（空查询短路 + 深度/文件上限）、`sessions/search`（有界行读 + 覆盖 `.N.jsonl` 分片）、`sessions/titles`（拒随软链 + 超时）与 `session_replay::session_files_map`（消除 O(N×M) 扫盘）。
  - `host_http` 请求体上限 1 MiB 与 RFC2544/5737/`6to4`/`Teredo` SSRF 拦截；`wasm_engine` `COMPONENT_CACHE` 升级真 LRU；`mcp_oauth` 复用 `http_client::read_bounded_bytes`；`hosted_pool` 上限 32 隔离流并跳过新会话全树回放、`supervisor_loop` 反向 RPC 30s 超时。
- **`remote-host` 双栈与限流加固并保持与 `ZhuYe-Plugins` 同步（`remote-host` · `docs`）**：Linux 优先双栈监听 `[::]:4732`（归一化 IPv4 映射地址，支持 Tailscale IPv6 ULA），`POST /mobile/api/auth` 增加按 IP 60s 内最多 5 次失败的滑动窗口限流（429 + `Retry-After: 60`）；保持 `plugins/remote-connect/plugin.toml` 与桌面主版本严格联动；同步更新 `docs/architecture/capabilities{,.en}.md`（审计锚点 `507ee71`）、`docs/plans/{protocol-upstream,remote-daemon}{,.en}.md` 及 `ZhuYe-Plugins`（依赖升级至 `507ee71b`）。
- **上游同步、交互隔离与 CI/发版流水线收敛（`zhuye-agent` · `gpui` · `desktop-host` · `scripts` · `.github/workflows`）**：同步 `zhuye-agent` 子模块至 `4e75bbad`（适配 `M4BootstrapOptions.isolate_skills`）；修复跨回合消息队列抢跑并补齐 Goal 恢复与播放按钮；隔离子代理进度至专属面板避免污染主对话统计；修复 `WorkspacePicker` 异步刷新竞态；新增 Windows 打包编译环境一键安装脚本；收敛 `ci.yml`（16→5 单机槽位）与 `release.yml`（合并 `macos-dual`、`e2e-gateway` 并入 `gate`），并在上游 release tag 尚未发布（HTTP 404）时回退从已检出 `zhuye-agent` 子模块构建 `zhuye.exe`。

## 0.1.5 — 2026-12-25

- **全量审查安全与并发缺陷修复并升级 `zhuye-agent` 至 `v0.1.33`（`cf32c7a`）（`desktop-host` · `gpui` · `browser-host` · `browser-ipc` · `plugin-api` · `remote-host` · `remote-ipc` · `tests`）**：升级 `zhuye-agent` 子模块至 `v0.1.33`（含 JSON 引号 `"token"` 脱敏、MCP/WASM/egress/shell/hooks/pipeline/subagent 等安全可靠性修复）并同步更新 `docs/architecture/capabilities{,.en}.md`；与 `ZhuYe-Plugins` 严格同步 `remote-host` / `remote-ipc`（修复 `known_hosts` 校验、`bootstrap` SHA-256 fail-closed、UTF-8 切片 panic、PTY 尺寸钳制与 `ssh` 工具路径解析）；修复 `desktop-host` 归档字节上限、WASM 插件熔断与权限落盘竞态、HTTP SSRF 固定与有界读取、配置 URL 凭据脱敏、`hosted_pty`/`shell_sessions`/`autopilot`（叠加 30 分钟超时与无损 `Lagged` 权威回查）等缺陷；修复 `gpui` `diff_hunks`/`parse_hex_color` panic、重同步死锁、`save_raw_toml` 吞错、`TokenState::display_cost()`、后台纯 delta 节流、浏览器帧释放、`thinking_loader_spinner` 调试选择器等缺陷；更新 `tests/live/desktop_e2e_scenarios/sc_ext.py` 在保持 token 脱敏红线前提下校验 `note` 字段与服务端原文 `RAW_DIGEST`。
- **统一跨模型组 Failover 判决口径：证据分级 + 严格按 `fallbacks` 顺序选组（`gpui`）**：合并 `main` 与 `develop` 两条分支对同一决策器的两套收紧后，统一为单一控制器 `stores/failover.rs` + `stores/failover_verdict.rs`（取代 develop 侧 `stores/policy_failover.rs`，合并后删除）。三个触发源按证据强度依次评估 —— ① `Routing(GroupDrained)`（引擎配额轮询证实整组额度耗尽，且经 `MinimalAgent::group_cooldown_reasons` 复核真实冷却原因，纯 429 / 529 临时冷却不切组）；② `QuotaExhausted`（事件声明耗尽且经 `MinimalAgent::drained_group_ids` 复核整组凭据均处活跃冷却）；③ `Error`（按 `details.tried[].outcome` 与上游 `zhuye_llm::classify_exhaustion` 三分判决，硬耗尽与上游不可用切组、临时冷却不切组，判决记忆 1h / 10min / 3min）。切组目标改为严格按 `[routing.main].fallbacks` 声明顺序取第一个可用组（跳过未声明、已禁用、整组耗尽、近期切组失败、仍在失效记忆期内、无凭据或无可用模型的组），**不再按配置顺序盲选**；未声明 fallback 或无可用组时提示「无可用备用组」而不切组。**行为变更**：`SpecFallback`（请求期同回合内已完成的 spec 切换）不再持久化 `[active].group`，只展示临时回退提示；60s 防抖窗口改为仅在切组落盘成功后开启，落盘失败只短暂拉黑目标组；`switch_active_group` 返回「配置已落盘但运行时重载失败」时按成功处理，只告警不回退提示失败。`failover_tests.rs` 与 `failover_verdict_tests.rs` 覆盖触发源收口、fallback 顺序与跳过规则、防抖与飞行锁、失效记忆过期与三分判决边界。
- **新增 Linux ARM64（`ubuntu-24.04-arm`）正式发布构建与 6 平台发布矩阵（`.github/` · `scripts/` · `tests/` · `docs/`）**：`.github/workflows/release.yml` 新增 `linux-arm64 (aarch64)` 构建腿（基于 `ubuntu-24.04-arm` 原生产出内置 CEF 158 `linuxarm64` OSR 的 `.deb` 与 `.AppImage` 并完成 L4 产物审计，不额外占用 `ci.yml` PR 耗时与缓存配额）；`.github/actions/setup-linux-gpui` 源守卫兼容 `ports.ubuntu.com`；`scripts/gen-latest-json.sh` 与 `scripts/gen-desktop-release-notes.py` 扩展为 6 平台 Fail-Closed 清单与下载矩阵（含 `linux-arm64` 与 `linux-aarch64` 兼容别名），并同步更新 `verify_all.sh` 干跑、`gen-latest-json.test.sh`、`release-workflows.test.sh`、`package-compression.test.sh` 及文档索引。

- **修复自动 Failover 把临时限流当额度耗尽、把会话切到失效模型组后无法恢复（`gpui` · `desktop-host`）**：`PlanFailoverController` 此前对一切 `ALL_CREDENTIALS_EXHAUSTED` 都按耗尽词表命中处理并持久化切换 `[active].group`。单凭据模型组一次 429 即被上游冷却 60s 并以 `ALL_CREDENTIALS_EXHAUSTED [tried: rate_limited]` 收尾，随后的恢复目标请求因凭据仍在冷却被 `(0 tried)` 拒绝 —— 两步都不是额度耗尽，却触发切组；目标又是按配置顺序取第一个带 API key 的组，未做任何可用性验证，一旦落到上游宕机的组，后续 `502` / `MAX_ATTEMPTS` 不匹配耗尽词表，再也切不回来（线上表现：会话持续报错，`~/.zhuye/config.toml` 的 `[active].group` 被改写）。决策器拆至 `stores/failover.rs` 并改为按 `details.tried[].outcome` 与上游 `zhuye_llm::classify_exhaustion` 三分判决：硬耗尽（`quota_exhausted` / `auth` / 4xx 与 `INVALID_REQUEST` 计费文案）照旧立即切组并记忆 1 小时；上游不可用（`provider_5xx` / `network` / `MAX_ATTEMPTS` / `RETRY_BUDGET_EXHAUSTED` / `NETWORK_ERROR` / `provider error: 5xx`，即便 5xx 带计费词）切组并记忆 10 分钟；临时冷却（`rate_limited` / `overloaded`，记忆 3 分钟，且不覆盖未过期 `Hard`）与请求级 / `GOAL_*` 失败不切组。单次 `AUTH_FAILED` / HTTP `401` 精确排除（不再误伤 `request 40123` 等数字串）；`(0 tried)` 只复用未过期旧判决且不刷新时间戳；`GroupDrained` 优先采信 `MinimalAgent::group_cooldown_reasons` 返回的真实活跃冷却原因，`SpecFallback` 尊重瞬态记忆，未显式设置 `[active].group` 时回退解析实际组 id；切组候选跳过仍在记忆期内的失效组（且 `SpecFallback` 目标须为已声明组），全部候选失效则原地不动。`failover_tests.rs` 覆盖事故复现与全部边界分支。
- **加固配置热重载：持锁期间的插件就绪等待、挂载锁与重载门禁加上限（`desktop-host` · `gpui`）**：`hot_reload_provider_stack` 全程在调用方的配置写锁与会话切换锁之下执行，而重绑前后对 `wait_for_plugins` 的等待、`plugins_changed` 分支的 `plugin_mount_lock` 以及 `reload_plugins_v2_with_scope` 的 `reload_gate` 写锁此前均无上限。插件挂载或钩子一旦卡死，两把外层锁随之被一直持有：之后所有配置事务阻塞在写锁上，`Op::SetEffort` / `Op::SetPermissionMode` 阻塞在会话切换锁上 —— 界面既不报错也不生效，`config.toml` 不再更新。现统一经 `reload/plugin_wait.rs` 与 `reload_plugins_v2_with_scope_bounded` 等待（`PLUGIN_READY_TIMEOUT` = 30s，超时只放弃等待、不取消挂载）：重绑前超时仅告警并按未挂载处理提示词 / 目标快照；挂载锁 / 门禁超时写入 `pending_plugin_reload_error` 以便下次重试并继续后续模型栈重建；重绑后超时与 `pending_*` 合并写入 `degraded_reason`，当前线程最终挂载完成后自动清理超时文案。`reload_goal_mode_plugin` 同样改为带上限等待；`agent_effects.rs` 在 `switch_active_group` 已落盘但重载超时时仍发出模型配置变更通知以刷新 UI。`picker_popups.rs` 思考强度切换失败不再吞掉 `Err`，改为 Error Toast。`hot_reload_provider_stack` 改为返回类型擦除的 boxed future，避免 `config_tx::commit_locked` 调用链 `Send` 推导触发 `E0275`。
- **修复并行安装 / 卸载官方插件时偶发「状态文件 IO 失败」（`desktop-host`）**：`services/plugins/release_installer.rs` 安装成功后记录归档 SHA-256 存证的那次 `PluginManager::save` 未持 `plugin_disk_lock`，而上游原子落盘共用固定的 `installed_plugins.json.tmp`：与另一路持锁的安装 / 卸载并发时会把对方正在落盘的临时文件改名带走，对方在 `rename` 处报 `状态文件 IO 失败 … No such file or directory`。单测共用进程级隔离 `$ZHUYE_HOME`，表现为 `release_installer` 用例偶发失败（本机全量 4 轮复现 2 次）。现补持磁盘锁（叶子锁，不改变既有锁序）。
- **升级 `serde` 1.0.228 → 1.0.230（`Cargo.lock`）**：随 Dependabot 将 `serde`、`serde_core`、`serde_derive` 由 `1.0.228` 升级至 `1.0.230`（`serde_derive` 依赖 `syn` `2.0.118 → 3.0.10`）。
- **重构远程控制中心 Bento 布局并同步索引与双语键（`gpui`）**：拆分 `remote_overview.rs`（KPI 概览条、扩展门控卡与带标签字段原语）和 `remote_ssh_form.rs`（双行带标签 SSH 表单与主机行），所有文件保持 ≤ 500 行；优化 `remote_page`、`remote_mobile_card`、`remote_daemon`、`remote_local_cli`、`remote_tailscale_mesh`、`remote_tailscale_peer`、`remote_history`、`mirror_accel_bar` 与 `remote_connect_card` Sidecar 徽章样式（均遵循 `ZhuyeTheme` 令牌）；补齐 `remote.ssh.fieldSshBin` 双语词条替换硬编码标签，并同步 `crates/gpui/src/ui/AGENTS.md`。
- **模块化重构远程 Web 端并修复 IPC 测试端口冲突（`remote-host`）**：将单体 `style.css` 拆分为 `tokens` / `layout` / `markdown` / `views.css`，JS 拆分为 `app` / `app_workspace` / `chat_items` / `highlight` / `icons` / `markdown` / `modals` / `terminal.js`（保持零 `innerHTML` 与严格 CSP）；新增桌面常驻侧栏与顶栏分段导航、暗 / 亮 / 跟随系统主题切换、流式 Markdown 渲染、零依赖语法高亮、VT/ANSI 终端仿真及站内弹窗，并更新 `web.rs` 静态资源路由表与 `icon.svg` / `manifest.webmanifest` 中性深色配色；修复 `terminal.js` CSI 终结字节匹配（`[@-~]`）、`app_workspace.js` 空白 `git status` 防护并移除未使用 `isEditing` 状态；`ipc_client.rs` 测试改用临时空闲端口避免与本机 `4732` 端口冲突，扩展 `server/tests.rs` 覆盖 12 项拆分静态资源路由及无 `<style>` / 旧 `style.css` 断言。

## 0.1.4 — 2026-12-21

- **升级 `zhuye-agent` 子模块至 `v0.1.29`（`a4fee05`）并完成桌面端完整接线（`zhuye-agent` · `desktop-host` · `gpui` · `tests/contracts` · `docs`）**：
  - `PluginUiSlot` 新增 5 类受控插槽（`sidebar_panel` / `status_bar` / `command_palette` / `tool_result_card` / `settings_panel`），`services::plugins::ui_hints::plugin_ui_slot_key` 穷尽映射 8 类插槽；`PluginUiStore` 统一缓存并在 `event_pump` 中于插件变更时自动刷新，实时渲染至侧栏、底栏、命令面板、工具结果卡与设置左栏。
  - 新增 `services::plugins::wasm_policy`（`PluginWasmPolicySnapshot` 校验/归一化与持久化热重载）与扩展中心默认折叠卡片 `extensions/plugin_wasm_card.rs`，支持配置 `@0.3.0` WASM 签名模式、Ed25519 公钥、HTTP 白名单、超时/响应上限及 KV 持久化配额。
  - 新增 `services::plugins::control_plane` 对齐上游 7 个 serve-local 控制面 `Op`（直连 `PluginRuntime` 与实例级 `inline_commands`，规避核心循环忽略分支，支持 `LoadedCommand::inline` 热重挂保留），同步 `tests/contracts/ops.json`（`Op` 39 → 46）与 `capabilities(.en).md` / `protocol-bridge(.en).md`。
  - 修复 `state/plugins/tests.rs` `LoadedCommand.inline_body` 字面量构造，并随上游获得 `plan_mode` 重复审批竞态与跨恢复方向误判修复。
- **修复发版准备与 e2e 终态轮询问题（`scripts` · `tests/live`）**：`create_tag.sh` 在 `--prepare` 与 `--one-shot` 提交时补齐暂存 `plugins/remote-connect/plugin.toml`，避免与根版本同步后遗留脏工作区；`tests/live/desktop_e2e_scenarios/sc_schedule.py` 兼容 `AutopilotRunStatus` 的 `camelCase`（`inProgress`）状态值，并收紧终态断言为 `status == "success"`。
- **修复 `c7cdb4a0` 在 GitHub Actions 上的 `ci` / `docs-gate` 失败与潜在 `clippy` 报错（`remote-ipc` · `remote-host` · `desktop-host` · `gpui` · `plugins/` · `docs`）**：
  - `plugins/remote-connect/plugin.toml` 版本恢复为 `0.1.3`；`docs/AGENTS.md` 补登 `docs/plugins/desktop-api(.en).md`；`remote_mobile_card.rs` 改用 `theme::tokens::{QR_INK_HEX, QR_BG_HEX}`；`session_coordinator/mod.rs` 将两个后台查询迁至 `background.rs`。
  - 完成 6 个自有 crate `cargo fmt`，并将格式化后超 500 行的 `qr.rs`、`server/mod.rs`、`sdui_renderer.rs` 分别拆至 `qr_layout.rs`、`server/http.rs` 与 `sdui_controls.rs`。
  - 清除 `event_bus.rs`（4 处 `clippy::question_mark`）、`host_dispatch.rs`（`clippy::manual_flatten`）与 `sdui_controls.rs`（`SelectNodeProps` 消除 `clippy::too_many_arguments`）共 6 处 clippy 错误。

## 0.1.3 — 2026-12-19

- **修复 release 演练网关 `install_local` 场景 60s 超时（`.github/workflows/release.yml`）**：release.yml 的 e2e-gateway job 与 ci.yml 不同——不下载 `e2e-bins` artifact 也不导出 `ZHUYE_REMOTE_HOST_BIN`，`remote_ssh_and_status_server` 场景的 `zhuye_remote_connect_install_local` 找不到现成二进制后退化到 `cargo build --release -p remote-host`（数分钟），远超场景 60s IPC 等待必超时（该场景为 v0.1.2 后新落，本次演练首次踩中）。对齐 ci.yml 口径：job 内 debug 构建（`cargo build --locked -p remote-host --bin zhuye-remote-host`）并导出 `ZHUYE_REMOTE_HOST_BIN`，`discover_prebuilt_remote_bin` 立即命中，安装走秒级拷贝。
- **修复 `create_tag.sh` bump 漏同步 remote-connect 插件版本（`scripts`）**：`bump_promote_and_refresh_lock` 此前只 bump 根 `Cargo.toml` 与 CHANGELOG，漏掉 `plugins/remote-connect/plugin.toml`（契约要求其同步匹配根版本，`tests/static` 工作区版本一致性门禁强制校验），导致 `--prepare` 在静态门禁必红、发版流程中断；现于 bump 内同步改写插件版本并做存在性断言。
- **修复 Windows 打包腿 Python 中文输出触发 `UnicodeEncodeError`（`scripts` · `tests/performance.py`）**：`package audit & perf (windows-*)` 首次执行（此前被 clippy 失败连锁 skip）即在 `Build fast native bundles` 步骤崩掉——`fetch-builtin-plugins.sh` 内嵌 Python 在空清单分支打印中文提示，Windows runner（en-US）的 Python stdout/stderr 默认 cp1252 编码，`print` 抛 `UnicodeEncodeError` 且被 `set -e` 放大为整包构建失败；Ubuntu/macOS 为 UTF-8 locale 故无感。为 `fetch-builtin-plugins.sh` 主 Python、`build.sh` 离线 CEF 校验片段（失败分支中文 `SystemExit`）与 `tests/performance.py` 统一加 `sys.stdout/stderr.reconfigure(encoding="utf-8")` 自愈（`PYTHONIOENCODING=cp1252` 本地复现验证修复）。

- **修复 Windows `cargo clippy` 在 `shell_sessions` 上的 unix 专属使用告警（`desktop-host`）**：`a580d275` 将会话池自宿主进 `desktop-host` 后，`tests.rs` 无条件导入的 `super::ShellSession` 在 Windows 上仅被 `#[cfg(unix)]` 测试引用（`unused_imports`），`mod.rs` 的 `with_max_sessions` / `shutdown` 亦仅被 `#[cfg(unix)]` 会话池测试调用，而本模块是 `pub(crate)`、`pub` 方法对 Windows 不可达（`dead_code`）；`warnings = "deny"` 使两个 Windows 目标在 `cargo clippy --locked --all-targets` 失败。三处全部改为 `#[cfg(unix)]`（方法用 `#[cfg(all(test, unix))]`）门控；Ubuntu/macOS 编译面不变。
- **预防性补齐 `windows-sys` `Win32_Security` feature（`desktop-host`）**：`shell_sessions` 的 Job Object 整树终止调用 `CreateJobObjectW`，该符号自 `windows-sys` 0.59 起被 `Win32_Security` 门控；当前 `Cargo.lock` 里 `mio` / `miow` 已为全图统一启用该 feature（显式声明后本 crate 不再隐式依赖他包的 feature 传播，锁文件变动不再影响 Windows 编译）。
- **修复无头 e2e 网关在裸检出下找不到 `plugin-demo`（`tests/live` · `tests/static`）**：上游 `c3972f9` 将样例插件从 `zhuye-agent/plugins/` 收进 submodule 的 `tests/fixtures/plugins/`，桌面 `_resolve_repo_plugin_dir` 仍只认旧路径与同级 `../ZhuYe-Plugins`。本机因存在兄弟插件仓而通过，CI 裸检出在 `skills_and_plugins` 场景抛 `FileNotFoundError` 并被 `GATE_STRICT=1` 判红。解析顺序改为覆盖目录、上游夹具、兄弟插件仓，并新增 `e2e-plugin-fixture.test.sh`（在屏蔽兄弟仓的布局下断言夹具路径）。
- **升级 `wasmtime` 36.0.24 → 36.0.25 清除 `cargo audit` 漏洞（`Cargo.toml` · `Cargo.lock`）**：RustSec 于 2026-12-17 发布 Wasmtime 安全公告 RUSTSEC-2026-0691（async fiber 上的嵌套 Wasm 入口获得新栈上限，guest 可致宿主 abort）与 RUSTSEC-2026-0693（他线程 GC 漏扫 Wasm 栈根致 GC 堆损坏与宿主 panic），锁定的 `wasmtime 36.0.24` 同时命中两条、main push 的 `audit` 工作流转红；根清单将 `wasmtime` / `wasmtime-wasi` 锁定前移至 `=36.0.25`，`Cargo.lock` 连带升级 `wasmtime-*` / `pulley-*` 至 36.0.25 与 `cranelift-*` 至 0.123.25（共 33 个 crate，无新增或移除包、无依赖边变化），`cargo audit` 漏洞清零；上游 `zhuye-agent/Cargo.toml` 仍为 `=36.0.24`，上游同步后恢复「同名同版本镜像」。
- **GitHub Actions `actions/cache` v4 → v6（`.github/workflows`）**：随 Dependabot #26 把四处 CEF SDK 二进制缓存步骤（`ci.yml` ×3、`release.yml` ×1）升级到 v6；v5 起运行于 Node 24（要求 runner ≥ 2.327.1），v6.0.0 迁移到 ESM，`path` / `key` 输入不变。
- **升级 `tray-icon` 0.24.1 → 0.28.0 并适配 muda 0.22 事件处理器签名（`gpui`）**：随 Dependabot #25 升级 macOS 托盘依赖（连带 `muda` 0.19.3 → 0.22.2，新增 `keyboard-types` 0.8.3 并与 `global-hotkey` 仍用的 0.7.0 并存）；muda 0.22.0 起 `MenuEvent::set_event_handler` 接收 `Option<MenuEventHandler>`（`Arc<dyn Fn(MenuEvent) + Send + Sync>`），`os/tray.rs` 的菜单事件闭包改由 `Arc::new` 包裹；`tray-icon` 仍保持 `default-features = false`。
- **同步 `zhuye-agent` 子模块至上游 `main`（`c3972f9`）并接入 `notes-recall` 门控（`zhuye-agent` · `desktop-host` · `gpui` · `docs`）**：随上游 `ZhuYe` 合入 `feat/migrate-plugins-to-zhuye-plugins`（独立插件 crate 与 `plugins/` 迁出至 `ZhuYe-Plugins`，工作区收口为 42 crate，新增 `notes-recall` 门控插件使内置条目增至 24 项）前移子模块指针；桌面端提取共享 `construct::register_context_hooks` 受 `notes-recall` 门控控制 `CrossSessionRecallHook` 并在 `reload::thread_snapshot_changed` 同步触发重绑，更新 `bundled_catalog` 中文说明、单测与能力矩阵审计。
- **外置插件仓 `ZhuYe-Plugins` 解耦与构建期内置插件分发管线（`Cargo.toml` · `desktop-host` · `gpui` · `plugins/` · `scripts/` · `tests/` · `docs/`）**：
  1. **剥离编译期外置插件依赖与自宿主领域实现**：从 workspace 移除 `zhuye-{kms,shell,browser,code-search,computer-use,git-tools}` 路径依赖与全部 `zhuye-agent/plugins/` `include_str!`；将桌面运行时直接消费的能力自宿主于 `desktop-host`（`domain/kms/` + `shell_sessions/` + `browser_backend/chrome.rs`），移除 `zhuye-desktop --mcp-code-search`、`cargo build zhuye-code-search` 及 `code-search` 桌面专属模块与定制卡 `CodeSearchCard`（全由官方市场通用下载与 `[user_config.*]` 表单承载）。
  2. **按插件安装与启用状态动态显隐桌面 UI**：新增 `services::plugins::visibility`（`is_plugin_active` / `list_active_plugin_names`）与 `ShellUiStore.active_plugins` / `ShellActions::sync_active_plugins` 同步链路；Settings 导航（`kms` / `remote`）与 CommandPalette（`nav.remote`）仅在对应插件已安装且启用时显示入口并在停用/卸载后实时收回。
  3. **动态官方插件目录（`Asketisch/ZhuYe-Plugins`）**：`upstream_catalog` / `release_catalog` / `release_checksums` / `release_installer` 改为运行时从 `catalog` Release 拉取并校验 `plugins-index.json`（过滤 `hosts` 含 `"desktop"` 且排除已有专属卡片的 `remote-connect`，原子缓存至 `$ZHUYE_HOME/cache/plugin-catalog/plugins-index.json` 并保留纯静态策展兜底）；`parse_plugin_asset_name` 通用解析动态新插件资产包。
  4. **构建期内置插件声明、安全拉取与首次启动幂等预装**：新增 `plugins/builtin-plugins.toml`（默认 `plugins = []`）与 `scripts/fetch-builtin-plugins.sh`（支持 `--plugins=` / `--target=` / `--base-url=` / `--offline` / SHA-256 强制核验与 Zip-Slip/软链防护），并在 `scripts/build.sh` 与 `scripts/stage-cef-bundle.sh`（泛化 `emit_tree_wix_fragments`）接入 macOS（含 Mach-O 预签与 `--universal` 双架构合并）、Linux（`.deb`/`.AppImage` `usr/share/zhuye-desktop/plugins/`）及 Windows（Inno `{app}\plugins\` 与 WiX `BuiltinPluginsComponents`）；新增 `services::plugins::builtin_seed` 于首次启动做一次性幂等种子安装（追踪 `bundled-seeded.json`，绝不覆盖用户升级、停用或卸载）。
- **将 SSH 与 Tailscale 远程协同解耦为可选扩展插件 `remote-connect` 并修复 5 项跨机 Tailscale 连通问题（`remote-ipc` · `remote-host` · `desktop-host` · `gpui` · `plugins/remote-connect` · `scripts` · `tests` · `.github/workflows`）**：
  1. **洁净安装零内置监听与按需扩展**：将全部 Tailscale（CLI 拓扑解析 / `whois` / P2P Client+HTTP+WS Server `0.0.0.0:4732` / `/status`）与 SSH（主机管理 / `ZHUYE_ASKPASS_SELF` 退役旧独立 `zhuye-ssh-askpass` / `known_hosts` / Bootstrap / `[[model_group]]` 同步 / `--resume`）从 `desktop-host` 剥离至独立 workspace crate `crates/remote-ipc` 与 `crates/remote-host`（`zhuye-remote-host[.exe]`）；宿主机经 `remote_ext/`（懒启停监督循环 + 进程内单测桩）桥接通信；默认未安装扩展时零监听端口、零启动探测，并在 Sidebar 与 WorkspacePicker 隐藏远程入口。
  2. **扩展商店卡片、`gh-proxy.com` 加速安装与本地构建安装**：新增 `plugins/remote-connect/`（`plugin.toml` / `.mcp.json` / `commands/` / `skills/`）、`services::plugins::remote_connect`（`gh-proxy.com` 加速下载 Release 平台包 + `SHA256SUMS.txt` 校验 + 本地构建产物安装/卸载/启停）及 Extension Center `RemoteConnectCard`；同步更新 `scripts/package-remote-plugin.sh`、`.github/workflows/{ci,release}.yml`、`desktop_ipc_bridge`（`zhuye_remote_connect_{status,install_local}`）与 Gate 场景脚本。
  3. **5 项 Tailscale 实战连通与稳定性修复**：多策略探测系统 `tailscale` CLI（macOS `Tailscale.app` / Linux / Windows 回退）、同设备 CLI + P2P Server 自发现与多候选 IP 探测（含实例级 `SidecarStateInner` P2P 端口状态隔离避免单测双实例互踩）、手动远端 IP 录入持久化（`manual_peers`）、以及侧栏/弹窗工作区切换异步竞态修复。
- **同步 `zhuye-agent` 子模块至上游 `main`（`190fef4`）并收敛 `desktop-patches` 遗留问题（`zhuye-agent` · `docs`）**：将 `zhuye-agent` 从临时 `desktop-patches` 分支切回并推进到 `ZhuYe` `main`（`190fef4`），合入无损轮转过期测试/文档修正、损坏轮转分片恢复容错、`protect_git=true`/`subagent_scope=true` 下的 `FullAccess` 沙箱边界收口、`collect_full_access_env` 前后台单源以及 Goal 恢复与 `has_active_turns` 测试补齐，并同步更新 `capabilities`、`protocol-upstream` 与删支归零。
- **CI 自动触发收敛为仅 main push + v* tag（`.github/workflows` · `scripts`）**：`ci.yml` / `audit.yml` / `docs-gate.yml` 的 `push` 触发收敛为 `[main]`，删除 `pull_request` 触发（含 dependabot PR，合入 main 后由 push 兜底检查）与定时任务（ci 每日 UTC 19:17 打包/perf/缓存保鲜 cron、audit 每周一漏洞扫描 cron），其余分支 push / PR 零 Actions 资源消耗；dev 缓存 `save-if` 同步收敛为仅 main push 写入、`package-and-perf-*` 门控去掉 schedule 项，正式发版仍由 `release.yml` 的 `v*` tag push 触发；`workflow_dispatch` 保留（不受分支过滤影响），`audit.yml` 补 `name: audit`；`scripts/ci_dispatch.sh` 默认预演集扩为 `ci` + `docs-gate` + `audit` 三件套（`--with-release` 仍可选发版演练），`scripts/workflow.sh` 菜单 [3] 文案同步。
- **修复 macOS 仅装 Command Line Tools 时 CEF 编译报 `'atomic' file not found`（`scripts/`）**：AppleClang 在 Darwin 上只把「开发者目录」下的 `usr/include/c++/v1` 当作 C++ 标准库头搜索路径且不回退 SDK 内的副本，历史 Command Line Tools 反复升级/安装会把该目录覆盖成只含个位数残片的空壳（目录仍在 → clang 认为已定位标准库而不回退），致所有 C++ 目标找不到 `<atomic>` / `<map>` / `<cassert>` / `<type_traits>`，编译 CEF wrapper 首当其冲（与 CEF SDK 本身无关）；`build.sh` 新增工具链自愈 —— 平台识别后以标准头探针实测编译器能否解析标准库头，失败则在开发者目录与 `xcrun --show-sdk-path` 指向的 SDK 内定位完整 libc++ 头目录（以候选目录复探一次防假绿）并经 `CPLUS_INCLUDE_PATH` 注入，覆盖 cargo → cmake → ninja → c++ 全链路，**无需安装完整 Xcode**；两者皆不可用时 Fail-Closed 报错并给出重装 CLT / 手动设置 `CPLUS_INCLUDE_PATH` 的处置指引。

## 0.1.2 — 2026-12-17

- **修复发版门禁与上游语义对齐（`desktop-host` · `tests`）**：`deliverables` 差分预览的 `Option::map_or_default`（Rust 1.98 API）改写为 `map_or` 以兼容工作区 MSRV 1.89，修复 `cargo clippy --all-targets` 的 `incompatible_msrv` 阻断；`sc_plan` 两个 gateway 场景断言从弃用档 `accept_edits` 改为默认档 `auto`（上游 `plan_mode` 已将 AcceptEdits 并入 Auto，`zhuye_plan_approval(auto_mode)` 批准后权限流为 `plan→auto`），修复 submodule 前移后 `plan_dev_commit` / `plan_revise` 的 e2e-gateway 误报。
- **修复 Windows 打包黑窗、缺失 SVG 图标与顶部窗口控制按钮（`desktop-host` · `gpui`）**：`zhuye-desktop` / `zhuye-browser-host` / `zhuye-ssh-askpass` 三个二进制在非 debug 构建启用 `windows_subsystem = "windows"`，`CefSidecarEngine::connect` 注入 `CREATE_NO_WINDOW` 避免打包版弹出控制台黑窗；`app::run` 注册 `gpui_kit::assets::AllAssets` 全量图标集，补齐 `list-chevrons-up-down` / `download` / `message-circle-plus` 等缺失图标，并仅在 macOS 配置左侧 `traffic_light_position`；新增 `window_controls` 模块在 Windows 与 Linux CSD 标题栏右上角贴边渲染最小化 / 最大化(还原) / 关闭按钮（区分于 macOS 左侧红绿灯），同步观察窗口边界状态与原生双击缩放，并补充单测。
- **Windows 后台子进程统一注入 `CREATE_NO_WINDOW` 消除闪窗（`desktop-host`）**：新增 `win_process` 模块统一提供 std / tokio 无窗子进程标记，收敛 `state::remote::transport` 与 `domain::tailscale`、`cef_engine` 中的重复/跨层引用；为启动期及运行时的 git / gh / tar / unzip / cargo / node / npm / playwright-cli 调用补齐无窗标记，worktree 判脏由只读子模块 `zhuye_tools::worktree_dirty` 改走本地带无窗标记的 `run_git`，消除 GUI 启动瞬间闪出多个终端窗口的问题。
- **每轮 TurnSettled 交付插件子进程注入 `CREATE_NO_WINDOW`（`desktop-host`）**：新增 `DesktopDeliverablesPlugin` / `DeliverablesTurnHook`，在宿主侧 `run_git_bounded` 注入无窗标记；`build_runtime_plugins` 于 `#[cfg(windows)]` 下替换只读子模块默认的 deliverables 插件槽位，消除每轮对话结束后的终端闪窗，并补充 `desktop_deliverables_plugin_emits_workspace_changes_on_turn_settled` 单元测试。

## 0.1.1 — 2026-12-16

- **Windows CEF 路径识别与发版脚本空数组兼容（`scripts/`）**：`stage-cef-bundle.sh` 对 GitHub Actions 在 Git Bash 中传入的原生 Windows 形态 `CEF_PATH` 先行 `cygpath -u` 归一化，并优先于构建目录里不完整的 `libcef.dll` 定位显式 SDK（旧演练 run 49574972981 的 Windows 打包因此误判 SDK 缺失 `libEGL.dll`）；`create_tag.sh` 的 flags 数组改用 `${arr[@]+...}` 安全展开，修复 macOS 系统 bash 3.2 + `set -u` 下空数组必崩（`STATUS_FLAGS[@]: unbound variable`）。
- **CEF 运行时定位先核完整性且按 158 minimal 真实布局（`scripts/stage-cef-bundle.sh`）**：新增 `cef_runtime_dir_complete`，`find_target_cef_dir` 在选中任何候选目录前按装配硬校验清单逐项核验且要求非空，残缺目录一律跳过、无完整 SDK 时整体未命中并 Fail-Closed；同时纠正装配清单与完整性判据：CEF 158 minimal 发行包（`download-cef` 解压后 `Release/`+`Resources/` 扁平化、`Resources/` 改名为 `locales/`）根本不存在 `libEGL`/`libGLESv2`（ANGLE 自 132 起静态链接进 `libcef.dll`）——旧清单系老版 standard 包布局，CI run 49601421130 误报缺 `libEGL.dll`、49620781046 误报未找到运行时目录均源于此。此后假 SDK 按真实布局造形并新增残缺目录未命中断言。

- **发布门禁不再被 GitHub runner 预装的 Microsoft apt 源打断（`.github/actions/setup-linux-gpui`）**：`ubuntu-24.04` 镜像自带的 `packages.microsoft.com` 会间歇返回 403，apt 将其报成 “no longer signed” 并使 `apt-get update` 以 100 退出（[run 49570460836](https://github.com/Asketisch/ZhuYe-Desktop/actions/runs/49570460836)）。安装 GPUI 系统库前先移除只含该源的列表，官方镜像瞬时失败时最多再试 3 次。

- **SSH 远端 `zhuye` 缺失时自动安装与建连阶段可视化（`desktop-host` · `gpui` · `docs`）**：
  1. **建连阶段实时推送与自动补装**：`state/remote/connect_flow.rs` 与 `bootstrap_relay.rs` 落地 `RemoteConnectStage`（`Connecting` / `InstallingCli` / `InstalledCli` / `SyncingConfig` / `StartingServe`），建连或 `--resume` 遇到远端 `zhuye` 缺失（`not found` / exit 127）时自动触发安装并重试；`browse_remote_dirs` 顺带探测远端 `zhuye` 状态与 OS/架构，弹窗在打开前即提示将自动安装。
  2. **`gh-proxy.com` 加速安装与桌面端中继兜底**：`bootstrap.rs` 改为优先经 `gh-proxy.com` 拉取 `SHA256SUMS.txt` 校验资产（兼容 Linux `.tar.gz` 与 macOS `.dmg` 的 `hdiutil attach` 无头提取），远端无出站网络或缺 `curl`/`wget` 时由桌面端经 `gh-proxy.com` 下载校验后经 SSH `stdin` 推送安装；`transport::REMOTE_PATH_PRELUDE` 确保 `~/.local/bin` 在 `sh -lc` 下始终可解析。

- **窗口-会话严格绑定与统一作用域事件流（`desktop-host` · `gpui`）**：
  1. **单一 FIFO 作用域事件事实源**：`SessionCoordinator` 新增 `scoped_tx`（`ScopedSessionEvent { session_id, event }`，容量 4096）与宿主机全球广播句柄 `GlobalEventTx`（同步镜像到兼容旧通道 `session_tx`/`background_tx`），前/后台线程事件与远端事件统一经 `emit_scoped_thread_event` / `emit_scoped_remote_event` 投递并始终携带来源 `sid`，保障跨会话降级与新建目录切换时的严格因果序。
  2. **前端按窗口绑定会话严格分流**：新增 `crates/gpui/src/stores/agent/agent_ingest.rs` 的 `WindowSessionBinding` 与 `ingest_scoped_batch`——当前窗口只消费归属其绑定会话（或宿主级全局/允许的未绑定控制事件）的载荷，其余会话的流式增量与生命周期事件一律转后台会话库，杜绝切目录/回首页时旧会话内容污染新窗口；`HostRuntime` 新增 `spawn_transition` FIFO 串行调度器，防止快速连续切换工作区/会话在异步池乱序互踩。

- **内置 CEF 安装包瘦身**：macOS DMG 使用 ULMO 并保留完整语言资源，Linux 与 Windows 提高安装包压缩率，发布构建比较原始与优化后体积。离线构建校验本地 CEF SDK，产物门禁直接验证本地网页渲染与 CDP。

- **前移 `zhuye-agent` 至 `1f081e4`（含 `v0.1.26` 与共享 Docker 底座）（`docs` · `AGENTS.md`）**：submodule 自 `cac2495` 前移至 `1f081e4`（协议 `Op` 30 / `EventMsg` 66、49 个工作区 crate 清单、外部依赖与 `zhuye-session`/`zhuye-config` 装配面零变化，上游仅含 `v0.1.26` 版本号、`zhuye-shell` 单测轮询修复、两段式发版门禁及共享 `docker/` 容器底座；跨平台脚本已由 `7c6bf59` 接入），同步更新能力矩阵审计锚行与根 `AGENTS.md` 上游 `docker/` 索引。

- **前移 `zhuye-agent` 至 `v0.1.25`（`cac2495`）并对齐工作区依赖与 MSRV 1.89（`Cargo.toml` · `desktop-host` · `gpui` · `browser-host`）**：submodule 自 `59e33c5` 前移至 `cac2495`（包含依赖栈裁剪、`zhuye-goal` Windows `%ComSpec%` 校验回退、`zhuye-core` `check_stop` 收尾前 steering 收割竞态修复及 `zhuye-shell` Windows 编译修复，协议 `Op` 30 / `EventMsg` 66 不变）；根清单补齐 `opentelemetry-http`、将 `opentelemetry-otlp` 切至无默认 `http-proto`/`trace` 特性、升级 `reqwest` 0.13 / `thiserror` 2 / MSRV `1.89` 并移除冗余 `once_cell` 与 `schemars`；`desktop-host` 迁移 `reqwest::Url` → `url::Url` 与 `LazyLock`，并适配 `gpui`/`browser-host` `as_chunks` / `as_chunks_mut` Clippy 规则。

- **修复 `smart-prompt` 控制指令报错并细化扩展中心内置插件运行态提示（`desktop-host` · `gpui`）**：
  1. **占位线程与异步挂载竞态修复（`services/prompts_unbound.rs` · `state/submit.rs`）**：未建绑占位线程不再把 `Op::PromptCommand` 直接投给无插件的 placeholder，而是在宿主侧基于 `pending_unbound_prompt_selection` 与 `prompts` 配置事务完成 `List`/`Switch`/`Select`/`SaveDefault`（仅当 config 实际禁用 `smart-prompt` 时才报告 `plugin_disabled`）；同时在 `submit_op_with_wait` 为 `PromptCommand`、`EnterPlanMode`、`ExitPlanMode`、`PlanApproval`、`SetPermissionMode` 与 `CyclePermissionMode` 增加 `wait_for_plugins_until_rebind`，消除 `bind_session` 后立即切换/查询与异步 `spawn_mount` 之间的竞态。
  2. **扩展中心「已启用但未激活」原因可视化（`services/plugins/bundled.rs` · `gpui/ui/knowledge/plugins_tab.rs`）**：`BundledPluginInfo` 新增 `inactive_reason`（区分 `needs_quota` 缺配额字段凭据、`needs_api_key` 缺 API Key、`awaiting_session` 会话绑定后按需激活、`standby` 门控待命），扩展中心对「已启用但未运行期挂载」条目展示明确中文状态胶囊与悬浮 tooltip（停用态仍显示「未激活」）。

- **前移 `zhuye-agent` 至 `59e33c5` 并适配 MCP/插件/配置接线（`zhuye-agent` · `desktop-host`）**：submodule 自 `bb11837` 前移至 `59e33c5`（上游包含 `41fb600`..`59e33c5` 运行期/MCP/插件修复及 `smart-prompt` 挂载前缀缓存修复，协议变体计数 `Op` 30 / `EventMsg` 66 不变）；`mcp.rs` 适配 `McpLifecycleEvent::{ResourcesChanged, Disconnected}`（意外断开自动清理 handle/残留工具并上报 `McpServerFailed(will_retry=false)`）与 `always_load` 同步；`state/plugins` 与 `reload.rs` 对齐 `reload_runtime_plugins(..., sanitize_changed)` 及 `GoalModePlugin` 验证模型/超时热同步；`install.rs`/`thread_factory.rs` 同步接入 `[ask_user_question].max_options`/`default_timeout_secs` 与 `[token_budget].per_turn_input_tokens`，`reload/tests.rs` 适配 `AgentConfig.policy` 读写锁。

- **桌面端全平台默认内置 CEF OSR 与流畅度升级（`browser-host` · `desktop-host` · `gpui` · `scripts` · `tests` · `.github/workflows`）**：
  1. **内置打包体系与历史下载方案退场**：`scripts/build.sh` 与新增 `scripts/stage-cef-bundle.sh` 在 macOS（`ZhuYe.app/Contents/Frameworks/ZhuyeBrowserHost.app` + 5 个 `Helper*.app` + `Chromium Embedded Framework.framework` + `Contents/Resources/runtime-meta.json`，支持 `--universal` 双架构 `lipo` 与 `--sync-app`）、Linux（`.deb` / `.AppImage` 收录 `usr/bin/zhuye-browser-host` 与 `usr/bin/cef/`）及 Windows（Inno Setup `setup` 与 WiX v3/v4 `msi` `CefComponents`）全平台默认内置 `--features cef-osr` 与 CEF 158 运行时；移除历史在线下载器与离线导入/独立扩展发布流水线（`cef_download` / `cef_installer` / `cef_archive` / `runtime_release`、`package-browser-runtime.sh`、`gen-browser-runtime-manifest.sh`、`.github/workflows/browser-runtime.yml`）及对应 UI 按钮，`browser_runtime_card` 收敛为只读内置就绪态展示；未打包 `cargo run` 开发构型未命中本地 CEF 构建目录时自动平滑回退本机 Chrome CDP；同步加固 `tests/artifact/run.sh`（覆盖 `.app` / `.dmg` / `.deb` / `.AppImage` / `-setup.exe` / `.msi` 内置 CEF 载荷、`codesign --verify --deep --strict` 与 `--self-check`）与 `tests/static/release-workflows.test.sh`。
  2. **零拷贝流畅度与无阻输入重构**：`browser-host`（`macOS` `'420f'` `IOSurface` Metal 计算着色器零拷贝转换 + Mach Bootstrap IPC + 120Hz 事件驱动泵 + 亚像素滚轮累计）、`gpui`（`dyn_texture` `DynamicFrameSlot` 独立纹理更新与 `input_queue` 连续移动/滚轮增量合批）与 `ExternalCdp` 非阻塞流式输入派发全面落地。

- **面向全球及中国大陆用户的 `gh-proxy.com` 全链路加速方案（`desktop-host` · `gpui`）**：
  1. **SSH 远端 bootstrap 修复与协议分层过滤（`download_mirrors` · `remote/bootstrap`）**：`domain::download_mirrors` 显式识别 `api.github.com` / `releases.atom` / `/releases` 等需全协议中转的链接，自动跳过仅放行下载文件的镜像（如 `ghfast.top` 返回 403）并首选 `gh-proxy.com` + GitHub 直连回退；`bootstrap.rs` 将顺序修正为首选 `gh-proxy.com` → 直连（下载归档保留 `ghfast.top` 末级备份），补齐 `releases.atom` / `/releases/latest` 重定向 / GitHub API 三路 tag 探测、`tar -tzf` HTML 拦截与 `DownloadAccelerationOptions` 策略联动。
  2. **补全应用更新检测、CEF API 发现、插件市场发现与 HTML 毒化防护（`services/{maintenance,download,leaderboards,skills}` · `marketplace_discover` · `cef_download`）**：`maintenance::check_update` 优先经 `gh-proxy.com` 访问 GitHub Release API 并自动回退直连与无匿名限流的 `latest.json`；`cef_download::discover_runtime_tags` 的 API 回退与新增的 `marketplace_discover::discover_plugin_marketplaces`（仅匿名公开请求走代理，私有 `ZHUYE_GITHUB_TOKEN` 绝不经过代理）统一经 `gh-proxy.com` 加速；`services::download` 为无校验二进制归档增加 `text/html` 与 `<!doctype` / `<html` 响应头/魔数拦截以确保无缝 failover，并支持 `ZHUYE_GITHUB_PROXY` 与进程级 `global_accel_options`；`leaderboards` / `skills` / `cef_installer` 全部联动消费全局加速策略。
  3. **全局镜像偏好持久化与跨视图同步（`gpui`）**：`PreferencesStore` 新增 `downloadAccel` 字段并在启动与切换时自动同步至 `desktop-host`；`MarketplacePageView` 与 Settings「更新」卡片共享双向联动（「自动镜像故障转移（gh-proxy.com 全球加速）」↔「直连优先」），补齐 `preferences_tests`、`mirror_prefs_tests` 与后端 `wiremock` 故障转移回归测试。

- **SSH 远程开发 v2 全链路补全与跨平台加固（`desktop-host` · `gpui` · `scripts` · `tests` · `.github/workflows`）**：
  1. **全量本地模型组与凭据自动同步（`remote/config_sync`）**：SSH 建连 / 恢复默认同步全部本地 `[[model_group]]`、`[active]`、`[context_windows]`、`[routing]` 与 `[model_discovery]` 至远端 `~/.zhuye/config.toml`（首次备份 `config.toml.bak` 并保留远端 MCP/沙箱/插件/Hook 配置段），同时通过 `zhuye secrets set` stdin 将引用到的 `secret://` 凭据转加密写入远端密钥库。
  2. **首次 `known_hosts` 公钥核验弹窗与防误传口令（`remote/known_hosts` · `known_hosts_dialog`）**：注入 `SSH_ASKPASS` 前强制预检 `ssh-keygen -F` + `ssh-keyscan` + `ssh-keygen -lf -`；未知主机在 UI 弹出指纹确认框并原子写入后无感续跑，密钥变更冲突直接告警阻断且隐藏信任按钮，传输层显式透传 `-o StrictHostKeyChecking=yes -o UserKnownHostsFile=<path>`。
  3. **`zhuye serve --resume` 断线保持、远端历史与一键重连（`remote/{sessions,pump}` · `chat_remote` · `remote_history`）**：SSH 意外 EOF 不再清理句柄回落本地，保留断线会话并派发 `TurnAborted` + `Error(remote_ssh_disconnected)`；支持读取远端 `$ZHUYE_HOME/sessions/**/*.jsonl` 历史并与断开态均以 `--resume <sid>` 一键恢复重连。
  4. **远端工作区与 Git/Worktree 异步双模代理（`remote/workspace_proxy` · `services/{files,search,git}/*_async`）**：经带路径边界约束的 POSIX SSH 与 `< 100` 字节 ControlMaster Socket 透明代理目录浏览、文件读写、内容检索与 Git 状态/Diff/日志/暂存/提交/分支/Worktree（打开远端 Worktree 切换远端会话 `cwd`），并同步完成 `FilesPageView`（显式停用本地 LSP 提示）、`GitPageView`、`Dock`、`Inspector`、Top Capsule 及 Composer `@`/分支全量异步化。
  5. **Windows -> Linux 跨平台与打包 CI 验收闭环（`zhuye-ssh-askpass` · `build.sh` · `ci.yml`）**：新增独立 Rust 控制台辅助程序 `zhuye-ssh-askpass` 与 `zhuye-desktop` 便携自调用兜底（彻底修复 Win32-OpenSSH `.cmd` 与特殊字符截断），全线子进程注入 `CREATE_NO_WINDOW` 与 OpenSSH / Git Bash 自动发现；`build.sh` 与 `tests/artifact/run.sh` 在 Windows `setup`/`msi` 随包打包并核验 `zhuye-ssh-askpass.exe`；新增跨平台 UI/桥接回归（`remote_page_tests`、`remote_resume_tests`、`sc_obs_remote.py`）、`tests/live/windows_ssh_acceptance.py` 及 GitHub Actions `ssh-windows-e2e`（安装上游 GitHub Release 后驱动真实 `sshd` + `ssh.exe` 全链路），并已在 `macOS -> Linux`（`aarch64` 实机 / `zhuye 0.1.24`）实机通过全套验收。

- **开放 SSH 远程接入并完成实机全链路验收（`desktop-host` · `gpui`）**：
  1. **SSH 密码认证与密库托管（`desktop-host` `state/remote` · `services/connect/remote`）**：主机条目录入非明文标记 `has_password`，可选密码经 `zhuye-secrets` AES-256-GCM 持久化并随主机删除清理；新增 `askpass.rs` 管理临时 `AskpassGuard`（`SSH_ASKPASS_REQUIRE=force`、`DISPLAY=zhuye-ssh:0`、`0o700` 脚本仅从仅驻留内存环境变量读取，避免命令行或磁盘泄漏），无密码仍保持 `BatchMode=yes`。
  2. **OpenSSH 引号封装、多行握手与镜像引导修复**：修复 `ssh` 远端登录 shell `sh -lc` 参数未整体引号封装导致拼接成空 `exec` 的故障；`read_handshake_session_id` 改为循环吸收非 JSON 横幅与 `PluginsConfigured` 等先导事件直至 `SessionConfigured`，并在提前 EOF 时收集 `stderr` 上报准确诊断；`bootstrap.rs` 改为基于 `releases.atom` 镜像故障转移（`ghfast.top` → `gh-proxy.com` → 直连）拉取安装包并内置 `curl`/`wget` 限速超时保护。
  3. **设置/命令面板开放与实机验收（`gpui`）**：Settings `Agent -> 远程接入`（`nav.remote`）与命令面板 ⌘K 正式开放 `RemotePageView`，新增掩码密码输入、已存密码徽标与一键「打开对话（`Open Chat`）」设前台并切入聊天；已在 `macOS -> Linux`（`aarch64-unknown-linux-gnu`）实机走通密码建连、零配置探测、一键安装 `zhuye 0.1.24`、会话握手与流式响应收发闭环（新增异步 `askpass` 握手单测与 `remote_page_tests` 回归）。

- **全仓审查与端到端补齐（`gpui` · `desktop-host` · `browser-{ipc,host}` · `tests` · `scripts` · `.github/workflows`）**：
  1. **原生 UI 与菜单/快捷键/路由补全（`crates/gpui`）**：补齐 `GoalsPageView`、`AboutDialog` 应用关于弹窗与菜单 `About` / `CycleModel` / `CycleReasoning` 动作闭环，Settings 行为页与命令面板开放 `Sandbox` 与 `Traces` 直达入口；新增 `reducer/diagnostics.rs`（工具执行不确定与诊断改为结构化 `PendingToast::key` + `PendingSystemNote` 双语渲染，词典扩容至 3,265 条），清理 `goals_page` / `remote_daemon` / `remote_ssh` / 更新卡片硬编码中文与错误启发式（改为结构化 `has_error` 标志），并在「更新」卡片补充可点击外部 Release 跳转；修复键盘 Shift+Tab 与编辑器光标移动。
  2. **宿主热重载、跨 OS 与更新机制收敛（`crates/desktop-host`）**：`reload.rs` 新增 `[token_budget]` / `[cache_warming]` 前后台同步、`McpServers` / `LspServers` 增量热重载及空闲暖后台清理；`session_deps::build_side_channel_driver` 对齐上游 `zhuye_session::apply_zhuye_config`；`os::updater` 收敛至 `services::maintenance`（新增 HTTPS/loopback 与完整 SemVer 2.0.0 预发布/构建元数据排序）；修复 `pty.rs` 退出句柄清理、`turn_prep`/`mcp_oauth`/`skills`/`external_engine`/`actuator` 错误传播与告警、`shell_env` / `playwright_cli` 跨 Windows/Linux/macOS 主目录与 PATH 探测、以及 `MinimalAgent::new_empty_isolated()` 纯内存 `ActivityLog` 测试隔离。
  3. **Browser Sidecar IPC / SHM 与 IME 加固（`crates/browser-ipc` · `crates/browser-host`）**：`ShmTripleBufferWriter`/`cef_ipc` 新增超过 4K 帧的 `.g{N}.shm` 动态代际扩容与重开，过滤 Sidecar 内部 CDP 请求 ID；打通 `ImeBoundsChanged` 从 CEF/Sidecar → `desktop-host` → `BrowserCanvasView` 输入法选区坐标链。
  4. **门禁、脚本与 CI 加固（`tests/` · `scripts/` · `.github/workflows/`）**：`analyze.mjs` 将全工作区 4 个自有 crate（含 `submit_tests.rs` 拆分）纳入严格 ≤ 500 行棘轮与 i18n 生产字面量键存在性校验；`doc-hygiene.mjs` 纳入 `tests/*.md` 并全量重写测试文档为纯 Rust GPUI 口径；修复 `tests/artifact/run.sh` 临时目录清理；`build.sh --with-cef` 支持跨 macOS / Linux / Windows (`setup`/`msi`) 收录 `zhuye-browser-host` 与按需 `--features cef-osr`；`ci.yml` 将 `browser-ipc` 与 `browser-host` 纳入全量 `fmt`/`clippy`/`--doc`/单测矩阵。

- **升级 `zhuye-agent` 至 `bb11837` 并清除 `cargo audit` 漏洞（`zhuye-agent` · `Cargo.lock`）**：submodule 自 `355ecef` 前移至 `bb11837`（协议面 `Op` 30 / `EventMsg` 66、workspace 清单 49 键与 `zhuye-session` 装配面零变化），上游落地 Windows AppContainer 属性列表接线（修复 Windows clippy 与 e2e 预构建拒编）、`ConfigWatcher::spawn_with_overlay` / `ConfigOverlay` 热重载保留 CLI 覆盖层（桌面无 CLI 覆盖参数，无需接入）、WASM 与 bash 工具安全加固及平台分叉测试修复；根 `Cargo.lock` 将 `cookie 0.18.2 → 0.18.3`，修复 `browser-host` → `cef` → `download-cef` 依赖链上的 RUSTSEC-2026-0594（`cargo audit` 漏洞清零），能力矩阵审计锚行同步刷新至新 sha。

- **全栈纯 Rust 性能与并发安全极致加固（`crates/{gpui,desktop-host,browser-ipc,browser-host}` · `zhuye-agent` `355ecef`）**：
  1. **原生 GPUI 与构建调优（`crates/gpui` · `crates/browser-host` · `Cargo.toml`）**：启用 `MiMalloc` 作为 `zhuye-desktop` 与 `zhuye-browser-host` 全局分配器，开启 `[profile.release]` 全程序 `lto = "fat"` 并裁剪 `reqwest` 默认 `native-tls` 特性与工作区冗余依赖；`build.rs` 编译期生成按字典序排序的静态 `i18n` 二分查找表（3,254 条词条加载从毫秒级降至微秒级）；移除多处多余状态/帧克隆与无界任务，实现终端 `tokio` 通道与 OS 托盘事件驱动 0Hz 空转、Emblem 后台光栅化与自动休眠、独立 `BrowserLivePreviewView` 隔离 60Hz 帧重绘、`CachedTurnData` 按回合哈希缓存分组与文件变更、Markdown 单遍分段快路与 `TextViewStyle` 缓存、250ms 防抖异步草稿落盘及后台剪贴板图片转码。
  2. **宿主服务与零拷贝 IPC（`crates/desktop-host` · `crates/browser-ipc`）**：新增 `http_client` 进程级共享 `reqwest::Client` 连接池；下载流改用 `128 KiB` `BufWriter` 并首程内联单遍 `SHA-256`；新增 `ShmTripleBufferReader::read_into_if_newer` 支持调用方复用帧缓冲；修复受控浏览器并发启动竞态（`launch_lock` 双检锁）、`create_tab` 锁内 `.await` 及远程重绑权限标签错误；会话标题扫描引入 `(mtime, len)` LRU 缓存、全文搜索迁入 `spawn_blocking` 原始子串预筛；`git_status` 合并为单次 `git status --porcelain=v1 --branch -z`，MCP 资源/Prompt 拉取改为并发 `join_all`，PTY 关闭异步回收子进程；同步修复沙箱、FFI 内存安全、WASM 与传输层 P0 隐患。
  3. **核心引擎加速（`zhuye-agent` `355ecef`）**：`sanitize` / `pii` / `prompt_guard` / `permissions::command_semantics` 全面切换 `LazyLock` / `RegexSet` 单遍预筛（跳过无命中扫描与重复正则编译）；`WasmHook` / `WasmTool` 缓存共享 `Linker` 与 `InstancePre` 预链接实例；`ast::LanguageGrid::parse` 复用线程本地 C `Parser`；`rollout` 引入增量 FNV-1a 指纹与缓存 `.tool-journal` 写入器；SQLite `memory` 全链路切至 `prepare_cached`、一次性批量查询活跃标题与 `(mtime, size)` 投影跳过；`deliverables` 单次合批 `git diff`；修复 `turn_runner` 跨 `.await` `tracing` span 错位与 OAuth `flock` 阻塞/内存零化。

- **正式文档体系重组与文档卫生静态门禁（`docs/` · `tests/static/`）**：参考上游 [zhuye-agent/docs/AGENTS.md](../../zhuye-agent/docs/AGENTS.md) 将 `docs/` 重组为 `architecture/`、`guides/`、`development/` 与 `plans/` 四组共 13 主题（全部除单语 `changelog.md` 外均保持 `.md` / `.en.md` 双语同步），删除已退役 Tauri/React/竞品对比/`docs/gui/`/静态站点等历史过期文件，全面重写现状、协议、能力与规划文档，并同步更新根 `AGENTS.md`、`README(.en).md`、`SUBMODULE.md`、`crates/**/AGENTS.md`、`scripts/` 与 `tests/` 引用；新增 `tests/static/doc-hygiene.mjs` 与 `doc-hygiene.test.sh` 接入 L1 静态门禁，常驻校验相对链接、`docs/AGENTS.md` 目录覆盖、英文版互链规范与过期措辞。

- **工作区 Crate 目录与包名去品牌化（`crates/zhuye-*` → 功能名）**：将 `crates/zhuye-{browser-ipc,browser-host,desktop-host,gpui}` 目录及其 Cargo `[package].name` 统一调整为 `crates/{browser-ipc,browser-host,desktop-host,gpui}`（包名 `browser-ipc` / `browser-host` / `desktop-host` / `gpui`），同时显式固定 `[lib].name = "zhuye_*"`、二进制文件名（`zhuye-desktop`、`zhuye-browser-host`、`zhuye-browser-helper`）与 `zhuye-agent/` 子模块路径不变，并全量同步 CI、打包/发版脚本、门禁测试与文档索引。

- **对齐 `zhuye-agent` 上游 `main`（`2b723bc`，含 `v0.1.24` 插件化与内核目录重构）**：
  - **Manifest 与目录对齐**：同步根 `Cargo.toml` 全量 49 个上游 crate 的双键依赖映射（目录与 `[package].name` 去除 `zhuye-` 前缀，保留 `zhuye_*` lib 别名；移除已废弃 `.gitmodules` / `third_party/agent-browser`）；更新静态奇偶与目录引用脚本（`tests/static/{manifest-parity.test.sh,event-parity.mjs,op-parity*.mjs}`）及 `code_search` 源码探针路径。
  - **协议契约升级（`Op` 29→30，`EventMsg` 64→66）**：契约清单 `tests/contracts/{ops,events}.json` 与 GPUI 穷尽归约器 `stores::reducer` 接入 `Op::QueryPlugins` 与 `EventMsg::{PluginsConfigured, PluginState}`（写入 `AgentState::plugin_capabilities` 并在切换会话/重置时同步）；全工作区 `GoalState` / `GoalStatus` / `GoalVerdict` 收敛至 `zhuye_protocol`，移除 `crates/zhuye-gpui/Cargo.toml` 的 `zhuye-goal` 直依。
  - **核心行为内置插件化（20→23 项）与 `PluginProfile`**：接入 `plan-mode`（`PlanModePlugin`，核心内置工具表同步调整为 25 项）、`goal-mode`（`GoalModePlugin` 承载 `goal` 工具与控制器并支持 `[goal].max_turns` 指纹热重挂，`exec_tools` 仅保留 `goal-queue` `queue` 工具）、`smart-prompt`（`SmartPromptPlugin` 托管激活策略快照，`prompts` 服务经 `active_prompt_policy` 对齐并在未绑定态使用 `pending_unbound_prompt_selection`，重绑经 `construct_thread_with_prompt` 保留提示词选择）；全量开关/工具门切至 `*_with_profile`（`Standard` / `Pure`，`lsp` 服务尊重 `Pure` 白名单）。
  - **原生 UI**：Marketplace `Plugins` 页新增 `PluginProfileCard`（`Standard` / `Pure` 预设切换与实时 `PluginsConfigured` 活跃/禁用能力摘要），`bundled_catalog` 与设置页同步展示 23 项内置插件（含 `goal-mode.max_turns`）。

- **Windows 发布与 e2e harness 适配新版 runner 镜像（`.github/` · `tests/`）**：
  1. **`windows-11-arm` 镜像缺 WiX**：`setup-windows-target` 新增 `wix` 输入，未检测到 WiX v3（`candle`/`light`）时经 `dotnet tool` 安装固定版本 WiX v5 CLI（`DOTNET_ROLL_FORWARD=Major`），`release.yml` 与 `ci.yml` 打包矩阵启用，修复 `windows-arm64` `.msi` 打包失败。
  2. **Git for Windows 2.56.1.windows.2（MSYS2 运行时 Cygwin 3.6）下隔离 PATH 失效**：`tests/lib.sh` `copy_posix_tools_bin` 在 Windows 改为生成以绝对路径 `exec` 原程序的转发脚本，不再复制 MSYS `.exe` 与 DLL 到临时目录，修复 `e2e-deps` 9/9 用例在新镜像上全部失败。

## 0.1.0 — 2026-12-11

- **升级 `zhuye-agent` 至 `b8b12892`（新增 `zhuye-code-search` 插件全链路接入）并修复 Windows CI 阻断项**：
  1. **代码索引检索插件全链路（`zhuye-agent` · `crates/zhuye-desktop-host` · `crates/zhuye-gpui`）**：引入上游 `zhuye-code-search` crate 与 `plugins/code-search/`（`kind = "binary-local"`）清单；新增 `services::plugins::{code_search, code_search_shim}` 与 `--mcp-code-search` 内置 stdio CLI 回退入口，支持无 Cargo 发布安装包一键安装启用、`coidx` 工具链目录绑定、`[plugins.config.code-search]` (`mode` / `base_url` / `bin_dir`) 校验、磁盘配置保留与 Remote HTTP / Local / Degraded 模式实时诊断；扩展中心新增 `code_search_card` 卡片与双语词条（`marketplace.cs*`）。
  2. **Windows CI Clippy 与 MSYS2 隔离路径修复（`crates/zhuye-desktop-host` · `tests/`）**：将 `services::download::tests` 中的 `extract_tar_archive_safely` 导入收拢至 `#[cfg(unix)]` 测试内部，消除 Windows 目标 `-D unused-imports` 失败；加固 `tests/lib.sh` `copy_posix_tools_bin` 在 MSYS2/Cygwin 下优先从 `/usr/bin`/`/bin` 复制完整 `.exe` 及运行库 DLL（规避 `Git/bin/bash.exe` 包装器缺失 `libwinpthread-1.dll`），并在 `tests/static/e2e-deps.test.sh` 清空 `BASH_ENV` 完成 9/9 用例修复。

- **升级 `zhuye-agent` 至 Release `v0.1.23`（`e10ad34e`）并打通浏览器 CEF 扩展随主版本同步发布与动态追踪**：
  1. **随主发布 `v*` 自动构建与合并分发（`.github/workflows/` · `scripts/`）**：`browser-runtime.yml` 暴露 `workflow_call` 接口，`release.yml` 在推主版 tag `v*` 时并发构建全 5 平台 `zhuye-browser-host`（`--features cef-osr`）并合并附着于同版 `v*` GitHub Release（`gen-desktop-release-notes.py --mode desktop --browser-assets-dir` 联合 Fail-Closed 下载矩阵），同步刷新轻量滚动清单 `browser-runtime-latest`（固定 `make_latest: 'false'`，保留 `browser-runtime-v*` 与 `workflow_dispatch` 作应急热修）。
  2. **动态追踪最新兼容扩展包**：移除 `browser-runtime-v0.1.0` 硬编码，新增 `domain::browser::runtime_release` 与 `cef_download::resolve_latest_manifest_with_discovery`，按 `browser-runtime-latest` → 同版 `v<CARGO_PKG_VERSION>` → `releases.atom`/API/`/releases`（统一解析主版 `v*` 与 `browser-runtime-v*`）选择兼容 `IPC_PROTOCOL_VERSION` 的最新扩展（兼容 `gh-proxy.com`、`ghfast.top` 及自定义镜像）。
  3. **Sidecar 编译/加载、Profile 锁隔离与错误态 UI**：补齐 `cef 158` 跨平台（Linux/macOS/Windows x64 & ARM64）`--features cef-osr` 编译通过与全平台 `--self-check` 验证；新增 `crates/zhuye-browser-host/build.rs` 为 Linux 注入 `$ORIGIN` rpath 并于 `CefSidecarEngine::connect` 与 `package-browser-runtime.sh --self-check` 注入 `LD_LIBRARY_PATH`；将 CEF OSR 用户数据目录从 Chrome 的 `$ZHUYE_HOME/browser-profile` 独立至 `$ZHUYE_HOME/cef-profile`、按运行引擎路由 `DevToolsActivePort` 并在 Sidecar 启用 `--noerrdialogs`/`--no-first-run` 与端口覆写刷新，根除与本机 headless Chrome 共用 Profile 锁引发的弹窗；修复 `services::download::parse_symlink_from_tar_verbose` 截断含空格路径的问题，补齐 Windows CMake/Ninja/DX12 DLL 打包及 GPUI 错误状态识别。

- **对齐上游 `zhuye-agent` (`2531a2b`) —— 原生 Windows on ARM64、插件平台化多架构分发并下线 32 位 `windows-x86`**：
  1. **原生 Windows ARM64 全链路（`.github/` · `scripts/` · `tests/`）**：将 `ci.yml`、`release.yml` 与 `browser-runtime.yml` 的 `windows-arm64` / `windowsarm64` 迁至原生 `windows-11-arm` runner，开启原生单测、L5 `e2e-native`、性能基线与 CEF `--self-check`；修复 `.github/actions/setup-windows-target`、`package-browser-runtime.sh`、`scripts/build.sh` 与 `tests/artifact/lib.sh` 在 ARM64 宿主下的 MSVC/LLVM 与 x64 模拟 Git Bash 识别问题；从工作流、`latest.json` 校验与发布矩阵中移除 32 位 `windows-x86`（`i686-pc-windows-msvc`），全面收敛至 5 大发布平台（`darwin-arm64` / `darwin-x86_64` / `linux-x86_64` / `windows-x86_64` / `windows-arm64`）。
  2. **插件多架构与多系统分发对齐（`crates/zhuye-desktop-host` & `crates/zhuye-gpui`）**：补入 `aarch64-pc-windows-msvc` 官方预编插件支持，移除已废弃的 `-universal` 包开关与旧版 `v0.1.21` 硬编码兜底，默认追踪上游 `latest` Release 并以远端 `SHA256SUMS.txt` 实态判定资产可用性；Windows 优先下载 `.zip` 并在解包链路支持 `System32\tar.exe` 回退；`PluginInfo` 新增 `bin/<triple>/` 多架构目录布局与宿主兼容性探测；GPUI 扩展中心插件卡片展示当前目标 triple、各插件多平台矩阵与已装架构徽标。

- **升级 `zhuye-agent` 至 Release `v0.1.21`（`fa8a6b9`）、官方二进制插件/GGUF 多路加速下载及全量接线补齐**：
  1. **共享镜像加速与断点续传底座**：抽离 GitHub Proxy / HuggingFace 镜像故障转移与模式控制（`AutoFailover` / `DirectFirst` / `CustomOnly`）至 `domain::download_mirrors`，并将 HTTP Range `.part` 断点续传、SHA-256 强制校验与防 Zip-Slip 安全解包收拢至 `services::download`，供 CEF 运行时、官方插件、端侧 GGUF、`Marketplace` 与 `skills.sh` 共用。
  2. **官方 Release 插件与端侧模型下载器（`crates/zhuye-desktop-host` & `crates/zhuye-gpui`）**：扩展中心新增官方 5 款独立二进制插件（`kms` / `shell` / `git-tools` / `computer-use` / `memory-distill`）在线加速下载、SHA-256 校验及 `@inline` 自动启用重载；集成 `memory-distill` 配套 `LiquidAI/LFM2.5-350M-GGUF` 预设下载与配置自动绑定；支持 `.tar.gz`/`.tgz`/`.zip`/目录插件导入及 Marketplace 增删、刷新与 GitHub Topic 发现；修复 `uninstall_plugin` 无法解析 `@inline` 插件 ID 的缺陷，并扩展 `skills_accel` 多路加速下载安装。
  3. **子模块全量接线补齐**：启用 `zhuye-ast/lang-all` 24 语言网格并于设置「行为」页展示；打通插件自带 MCP 服务器的 `McpConnectionManager::with_runtime_sync` 生命周期与 `services::mcp` 统一展示；`Permissions` 规则表与表单暴露 `resource_glob`；对话推理块渲染 `ThinkingDeltaKind::{Summary, Raw}` 徽章；贯通 `NavController::open_chat_with_prefill` 与输入框预填消费。

- **上游提醒注入与脱敏标记修复（`zhuye-agent` 子模块 `c5f2d86`）**：插件动态提醒改为请求级尾部 `<system-reminder>`（不再写入持久历史），前缀缓存锚点跳过临时提醒尾注；`privacy-masking` 按精确字面量 / `scheme://marker` / `[marker:type]` 识别 `[sanitize].marker`，短标记不再被子串误放行。协议面（`Op` 29 / `EventMsg` 64）与桌面装配零变化，经 `zhuye-session::default_runtime_plugins` 自动生效。
- **Windows CI 链接器**：Git Bash 会把 `/usr/bin/link.exe` 排到 MSVC `link.exe` 之前，原生 e2e 与打包在 bash 步骤里链接失败（短命令直接走错链接器，超长命令行的 UTF-16 响应文件也会被 coreutils `link` 拒绝）。`setup-windows-target` 在后续 bash 步骤把对应架构的 MSVC `link.exe` 目录前置。

- **核心安全护栏、扩展内置插件、调度熔断与 HTTP MCP OAuth PKCE 全链路接入**：
  1. **上游引擎收敛与内置插件扩展（`zhuye-agent` 子模块前移至 `ef1cf7e`）**：完成协议与审批参数修订（`ReviewDecision::ApproveEdited`）、免费池条款过滤（`[model_discovery].tos_avoid` + `tos_sensitive`）、出站网络域名白名单（`[sandbox].network_allowlist` + `strict_network`）与 `zhuye-audit` 审计日志；新增 11 项默认内置插件（`privacy-masking`、`deliverables` + `EventMsg::WorkspaceChanges`、`btw`、`arena`、`spill-locator`、`memory-curator` 溯源/命中统计、`skill-curator` 候选隔离晋升流、`turn-meter`、`harness-profile`、`code-mode`、`workflow-dag`）、HTTP MCP OAuth 2.1 + PKCE 客户端登录（瞬时 `127.0.0.1:0` 回调）、`HookEventKind::TurnSettled`、`RoutingStrategy` 策略与意图分流/`CircuitBreaker` 熔断器；并在 `zhuye-tools` 堆装 `AuthorizationOutcome::Blocked(Box<ToolResult>)` 消除工作区 clippy 大错误体积告警、`zhuye-session::mount_sync_bundled_plugins` 同步对齐默认内置运行时插件，并补齐双仓全量 `AGENTS.md` / `README*` / `docs/*` / SDK README 文档。
  2. **纯 Rust 桌面宿主同步与能力扩充（`crates/zhuye-desktop-host`）**：`state/plugins` 委托上游 `zhuye_session::{default_runtime_plugins, reload_runtime_plugins}` 并打通 `audit_log`、`network_allowlist`、`ResultBudget.emit_locator`、`memory_editor` 与 `prompt_sections`/`traffic_transforms` 下行通道；`services/plugins` 拆分 `bundled_catalog.rs` 与 `ui_hints.rs`，统一管理 20 项内置插件目录/表单校验、`PluginUiHints` 插槽提示、`list_session_spills`、`/btw` 旁白与 `Arena` 盲测对比投票；新增 `services/mcp_oauth.rs` 打通 RFC 9728 / RFC 8414 PKCE 授权与 encrypted secret store；`skills` 补全候选技能审批晋升/拒绝、`memory` 补全条目统计、`connect/sandbox` 补全出站白名单与严格模式配置热重载、`models` 补全熔断器诊断复位与 `tos_avoid`/`RoutingStrategy`/`intent_routing` 编辑。
  3. **纯 Rust GPUI 界面全覆盖与契约同步（`crates/zhuye-gpui` & `tests/contracts/events.json`）**：补齐 `EventMsg::WorkspaceChanges`（64 变体穷尽归约）与 `SessionState::workspace_changes`；交互审批卡新增 JSON 参数内联编辑与 `ApproveEdited` 提交；`TurnChangesCard` 标注交付物 `presented` 徽章；`SideChannelPanelView` 升级为侧通道 + `/btw` + `ArenaPanelView` 三标签工作台；`RoutingPanel` 新增四档调度策略、意图分流与熔断器监控/复位；`MarketplacePage` 新增 `SkillCandidates` 审核队列与 `PluginUiHints`；`MemoryPage` 展示 `source_session`/`read_count` 溯源统计徽章；`TracePage` 新增 `Plugins` 插槽提示页签；`Inspector` 新增溢出工件定位卡片；`SandboxPage` 暴露出站域名白名单与 `strict_network` 控制；`McpPage` 新增 OAuth PKCE 登录/撤销 UI；设置/模型下拉同步 `tos_sensitive` 与 `tos_avoid`。

## 0.0.10 — 2026-12-08

- **模型供应商浏览器网页登录授权、OAuth 令牌加密自动续期与多账号凭据池管理**：
  1. **上游引擎动态凭据与团队配额适配（`zhuye-agent` 子模块 `zhuye-secrets` / `zhuye-llm` / `zhuye-config`）**：`zhuye-secrets` 新增 `OAuthSecretPayload` / `OAuthSecretKind`（`OpenAIChatGpt` / `GitHubCopilot` / `MiniMaxCode` / `XiaomiMimo` / `Cursor`）与 `secret://` URI 加密存取与跨进程锁标识；`zhuye-llm` 引入 `CredentialAuthResolver` trait、`AuthRequestProfile`（含 `MiniMaxCode` Mavis 请求头与 `identity` SSE、`XiaomiMimoApp`、`CursorConnect`）、`send_with_auth_retry`（遇 `401` 至多 1 次强制续期并重放）、`OpenAIChatGptDirect` `/v1/responses` 请求体裁剪以及纯 Rust `CursorClient`（Connect + Protobuf `RunSSE` + `BidiAppend` 原生流式客户端），`ZhipuQuotaProvider` 支持 `Bigmodel-Organization`/`Bigmodel-Project` 团队配额请求头与 `CREDIT_LIMIT` 解析，`MinimaxQuotaProvider` 与 `StepfunQuotaProvider` 分别支持 MiniMax Code 与 Step Plan 套餐配额；`zhuye-config` 的 `CredentialConfig` 增 `auth_mode` / `extra_headers`，装配层挂载 `SecretKeyResolver` / `OpenAIOAuthResolver`（双检锁 + `fs2` 文件锁并发续期）/ `CopilotOAuthResolver` / `MiniMaxOAuthResolver` / `MimoOAuthResolver` / `CursorOAuthResolver`（`oauth_providers`），并支持 `endpoint = "cursor"` 建池。
  2. **桌面宿主浏览器授权服务（`crates/zhuye-desktop-host`）**：新增 `services::auth` 模块（`catalog` / `pkce` / `loopback` / `commit` / `flows::{zhipu, zhipu_api, stepfun, minimax, mimo, mimo_session, cursor, openai_oauth, copilot, openrouter}`），打通智谱 BigModel（国内，携带 64-hex `Authorization`、保留直连 HTTPS CLI 回调、对齐网关订阅探测并在无 Coding Plan 时不强改组内选定套餐端点）/ Z.ai（海外）、阶跃星辰 StepFun / StepCode（国内/国际）、MiniMax Code（国内/海外 OAuth Device Flow + PKCE 与跨区跳转校验）、小米 MiMo（长轮询扫码与 Token Plan 探测）、Cursor（网页 PKCE 与 Account/Plan 查询）、OpenAI ChatGPT OAuth、GitHub Copilot Device Flow 与 OpenRouter PKCE；`commit` 自动迁移遗留单值 `group.api_key`；新增 `services::models::{auth_probe, auth_probe_special}` 统一模型清单（含 MiniMax Mavis 携带 OAuth 与 401/403 匿名回退）/连通性/配额探测，新增 `cursor` 品牌家族与 `ApiFormat::CursorConnect`，并将多站区/多方案预设聚合为 18 组品牌家族。
  3. **纯 Rust GPUI 界面与交互（`crates/zhuye-gpui`）**：`groups_presets` 扩展为 18 项两栏 9 行对齐（含 GitHub Copilot 与 Cursor），新增 `groups_variants`（国内/海外站区与方案分段选项卡）、`groups_credentials` / `groups_auth_modal` 展示多账号凭据池卡片（`优先` / `OAuth` / `团队` 徽章、切换优先、单凭据配额查询、移除）与浏览器授权等待弹窗（`cx.open_url`、目标登录域名提示与无痕切号指引、大号等宽 Device Code 复制、手动粘贴回环回调 URL 兜底、多方案复选导入）；将右侧详情面板重构为 `grp-detail-scroll` 统一垂直滚动容器以防止高表单与凭据池挤扁模型列表，并让「添加模型」弹窗 `ProviderEndpointCtx` 携带 `group_id` 改调 `list_group_models` 自动展开 `secret://` OAuth 凭据，新增 `copilot.svg` / `cursor.svg` 与双语 `strings.json` 词条。

- **固定会话级审批策略，消除 `/goal` 自动续跑与后台唤醒权限降级弹窗（submodule `desktop-patches` `2ab9ff2d`）**：
  1. **核心固定槽与自动续跑继承**：`zhuye-core` 为 `AgentConfig` 新增会话级固定审批策略 `approval_policy`（`with_approval_policy` / `set_approval_policy` / `current_approval_policy`），`turn_runner` 缺省时回退会话固定 `approval_policy` 与 `sandbox_default`；`LoopState.last_turn_settings` 配合 `effective_continuation_settings` 让 `goal-cont-*` 与 `bg-wake-*` 一致继承权限、沙箱与模型覆盖（并优先使用中途切换后的实时固定策略）。
  2. **宿主机每会话缓存与热重载恢复**：`MinimalAgentInner` 新增每会话固定审批策略缓存，`thread_factory` 统一注入 `with_approval_policy` 与 `with_sandbox_default`（热重载强制重绑不丢权限），`services::agent::set_approval_policy` 与 `prepare_and_submit_turn` 在建绑前/后原子固定。
  3. **GPUI 零竞态同步**：`session_effects::apply_permission_selection`、历史/新建会话 `sync_new_session_policies` 与 `worktree_submit` 均即时将已持久化 `ApprovalPolicy` 固定到宿主机与 `AgentThread`。

- **修复 `/goal` 模式因缓存重读与隐式 500k 预算在首轮误判停机、补齐无进度熔断与停机错误反馈（submodule `desktop-patches` `e3974ed7`）**：
  1. **无上限预算与有效用量计费**：`zhuye-goal` 将 `token_budget = None` 修正为不设 token 预算上限（`DEFAULT_TOKEN_BUDGET` 仅作常量兼容保留），确保目标已达成且命令通过（`met`）优先于预算上限；`zhuye-core` `turn_runner` 新增 `goal_effective_tokens`（先归一化未折叠缓存段，再按 `(input - cached) + output` 排除 90%+ 缓存前缀重读）。
  2. **无进度熔断、停机显式错误与 `[goal].max_turns` 接线**：`zhuye-goal` 新增 `GoalStopReason` 与连续 3 轮无工具 `unmet` 熔断（`NO_PROGRESS_THRESHOLD = 3`）；`turn_runner` 在非 `Complete` 终态退出 `TurnComplete` 前发射 `GOAL_BUDGET_EXCEEDED` / `GOAL_BLOCKED` / `GOAL_NO_PROGRESS`，修正 telemetry `"goal_turn"` 为真实 Goal 轮次并补充无正文校验上下文兜底；`zhuye-core` / `zhuye-session` / 桌面宿主 `thread_factory` & `reload` 接入 `[goal].max_turns`（支持就地热更新不重绑会话）。
  3. **单回合触顶检查点提示与 GPUI 同步**：Goal 活跃态触及 `max_iterations` / progress nudge 时不再注入 `FINAL ANSWER:` 误导文案，改为要求输出已验证进展与剩余项检查点；`AgentStore` 在收到 `GOAL_BUDGET_EXCEEDED` / `GOAL_BLOCKED` / `GOAL_NO_PROGRESS` 后同步核对并清理 `goal_active`。

- **修复同步子代理 120s 超时截断、Rollout 轮转与中止 UI 误报及 `/goal` 停在方案不执行（submodule `desktop-patches` `c5615f8c`）**：
  1. **工具分级超时与子代理轮转父级保留**：`zhuye-tools` 为 `Tool` trait 新增 `execution_timeout` 并由 `ToolExecutionQueue` 结合调用方上限动态仲裁（长 `bash` / `background_wait` 保留 +5s 宽限）；`CallSubAgentTool` 将 `mode="sync"` 上限提高至 `900s` 并在工具说明引导优先 `mode="async"`；`zhuye-rollout` `rotate()` 保留 `parent_session_id`。
  2. **直连 `/goal` 校验模型修复与自主续跑**：`zhuye-goal` `verify_with_model` 将剥离组前缀的模型名写入 `ChatRequest.model`（消除空 `model` HTTP 400）；`zhuye-core` 在 `submission_loop` / `turn_runner` 新增独立 `/goal` 自动续跑队列（上限 `16` 轮，`GOAL_VERIFY_FAILED` 显式报错，`Op::Interrupt` 清理活跃 Goal，且与 `__queue_goal_driver__` 隔离），并在 `pre_loop` 注入 `## Goal Mode Active` 执行约束。
  3. **GPUI 子代理四态语义徽章、Rollout 对账与 Goal 同步**：`primitives::subagent_state_badge` 替换 3 处 `common.done` 二分映射，正确区分 `Running` / `Done` / `Cancelled` / `Failed`；`replay` 与 `replay_reconcile` 对账 `InputDisposition` 与 `ToolExecution` / 未闭合工具调用；`message_rows::render_aborted_turn_notice` 为 `TurnRunStatus::Aborted` 渲染只读警示条；`AgentStore` 与 `reducer::background` 同步清理终态 `goal_active` 并标注 `goal-cont-*` 自动续行说明。

- **修复子代理不继承「完全访问」/沙箱策略、10k 上下文压缩熔断及 GPUI 可观测缺口（submodule `desktop-patches` `69338409`）**：
  1. **每回合审批/沙箱与 Compactor 继承**：`NodeContext` → `ToolEventForwarder` → `ToolContext` 透传 `approval_policy` 与 `sandbox_policy`，`CallSubAgentTool` 经 `SpawnThreadOverrides` 写入子会话首条 `Op::UserInput.thread_settings`（同时保留 `subagent_scope` 越界写硬拒与 `.git`/`.agents`/`.aws`/`.zhuye` 边界）；`InheritablePolicy` 继承父会话 `compactor` 并新增 `subagent_m4_deps`（缺失时按 `WindowRatio(0.85)` 自适应），解决 1M 窗口模型下子代理在 ~10k token 误触发 `compact_rapid_refill` 中止的问题。
  2. **审批来源标注、主动状态广播与 `activeWorkers` 修复**：`ApprovalRequestEvent` 新增可选 `source_role` / `source_session_id`（双 SDK 类型同步）；`CallSubAgentTool` 转发审批时补齐外层子代理来源（保留内层嵌套来源），并在 spawn 及所有终态退出路径主动推送 `EventMsg::SubagentStatus`；`activeWorkers` 改按运行中子代理数报告。
  3. **GPUI 前端可见性与交互闭合**：`TakeoversView` 审批卡展示 `approval.fromSubagent` 来源徽章；`activity.rs` 将 `TurnItem::SubagentTool` 归入活动步骤分组（`role · tool_name`）取代静默跳过；`chat_view.rs` 清理 `sub_pop_open` 死字段并使底栏「子代理 (N)」按钮切换工作区胶囊「子代理」分节；`complete_session_bind` 在活跃线程就绪时主动刷新 `query_subagents`。

- **修复「完全访问（`FullAccess`）」下工作区 `.git` 写操作被 OS 沙箱 / 路径保护持续拦截（submodule `desktop-patches` `7756839d`）**：
  1. **细粒度 `.git` 写控制与 `FullAccess` 联动**：`zhuye-config` `[sandbox]` 新增 `protect_git: Option<bool>`（`None` 跟随审批策略 / `true` 始终锁定 / `false` 允许工作区 `.git`）；`zhuye-sandbox` `OsSandbox::with_allow_git_write` 在保持系统目录、`.agents`/`.aws`/`.zhuye` 与敏感凭据读保护不变的前提下按需放行已有仓库 `.git` 写入；`zhuye-tools` / `zhuye-core` / `zhuye-session` 将 `allow_git_write` 贯通每轮 `turn_runner`、`ToolContext`、前后台 bash（含 `UntrustedGate::ForceSandbox` 保真）及 `classify_writable_path_with_git`。
  2. **宿主机与 GPUI 原生控制面**：`thread_factory` 与 `[sandbox]` 热重载同步 `protect_git`；拆分 `services/connect/sandbox.rs` 暴露 `protect_git`、`untrusted_gate_enforced`、`untrusted_gate_status` 与 `set_sandbox_protect_git`；`SandboxPageView` 与设置「行为」页提供三态 `.git` 开关，且当 `os_level = false` 但 `UntrustedGate` 仍拦截模型 bash 命令时如实展示门控状态；工具因 `.git` 保护失败时触发 `sandbox.gitBlockedHint` Toast 指引切换「完全访问」或放行 `.git` 写入。

- **submodule 前移 `dd468570` → `611b20c4` —— `zhuye-session` 装配单源接线，闭合 7 处桌面装配缺口、7 处宿主侧滞后与 exec 专属工具缺位**：
  1. **升级适配**：上游新增 `zhuye-session` crate（46→47，headless 与库门面共用会话装配）；根 `Cargo.toml` 与 `zhuye-desktop-host` 补 `zhuye-session` 继承键（缺键则整个 workspace 无法解析）。协议面零变化（`Op` 29 / `EventMsg` 63）。
  2. **引擎内自动生效的行为增量**：`zhuye-tools` 把执行队列按工具名硬编码的 bash 特判上提为 `Tool` trait 声明 —— 声明 `Deny` 的工具在 Auto / 无 gate 模式同样被拦截、任意 `RiskLevel::High` 工具强制显式审批、`FloorEnforcingTool` 钳制外部工具（Plan 模式不得自降 Auto、风险不得自报 Low）；goal 队列回合错位校验与校验失败探针停摆修复。
  3. **闭合的桌面装配缺口**：① coding plan 配额窗口跨重启恢复（`install_quota_tracker` 补 `load_state`，此前重启或任何触发 tracker 重建的配置保存都会把已用额度清零）；② `[sanitize]` 段接入运行时脱敏器（此前设置页「输出敏感信息脱敏」是死开关，未配置时显示「关」而实际在跑默认规则）；③ coordinator 模式补齐 worker worktree 隔离、footer、`WriteNote` / `ReadNotes` 工具与团队 spec 同步（此前只注入了 system prompt，worker 在共享目录裸跑）；④ 压缩摘要复用主对话 prompt cache（compact 主前缀槽），摘要器与子代理的模型调用进会话 model-io；⑤ explorer 回落提示词按子代理实际模型解析；⑥ 配置热重载改用上游 `ConfigDiff` —— `[model]` / `[context_windows]` 变更重建 registry 并重绑，`[sanitize]` / `[compact]` / `[prompts]` / `[subagent_models]` / `[[subagents]]` / `[coordinator]` / `[web_search]` / `[permissions]` / `[telemetry]` 变更对当前会话重绑，填入 web_search key 即注册工具（此前要重启）。
  4. **收敛**：删除桌面镜像的配额 tracker 构建与厂商 provider 映射，改用上游 `ZhuyeConfig::build_quota_tracker` / `QuotaSource::build_provider`；会话级依赖装配收拢到 `state/session_deps.rs`，`zhuye-desktop-host` 不再依赖库门面 crate `zhuye`。
  5. **闭合的宿主侧滞后**（以 exec 引导流程为对照逐项核对 M4 / M5 / M6 / LSP / hooks / 后台任务）：① MCP elicitation 面板按服务端 schema 逐字段渲染并回 `{字段名: 值}`（此前无视 schema 只回固定的 `{"value"}`，URL 引导模式没有打开链接入口），未应答请求补 300 秒 TTL 兜底（此前一直挂到重绑会话）；② MCP 工具改以 `ToolSource::Mcp` 注册，tool-defer 目录、`deferred_call` 展开与外部来源标注自此对 MCP 工具生效（此前设置页开关实际无效）；③ `lsp` 与 `add_session_note` 工具补上外部来源权限 floor 与工具定义扫描；④ MCP 工具注册收拢到 lifecycle 转发器按最新快照对账，消除与清单变更的互踩，`McpServerStarted` 事件不再先于注册到达；⑤ 新增后台记忆整理任务（此前桌面从不整理 MEMORY.md 的同名与空条目）；⑥ 动态模型（`model = "free"`）解析后上下文窗口覆盖表按最终模型重灌。
  6. **exec 专属工具接线与偏好审批面**：`zhuye-desktop-host` 补 `zhuye-exec` 依赖（clap / OpenTelemetry 随之为纯 Rust 传递依赖），`state/exec_tools.rs` 按 headless 口径注册模型侧 `memory` / `preference` / `cron` 与 goal-queue 插件的 `queue` / `goal`（队列 driver 句柄存 agent，随插件门即时接线 / 撤除）；偏好审批门补 `services::preference` 与 Memory 页「偏好」页签（接受 / 拒绝 / 忘记，与 CLI 同一份 `preferences.json` 跨进程锁共享）—— 模型观察的 pending 偏好自此可在桌面确认生效。
  7. **待决策**：无（此前登记的 exec 专属工具缺位已由第 6 点闭合；详见 `docs/capabilities.md` §3.42 / §4）。

## 0.0.9 — 2026-12-04

- **插件化后台进程监听与空闲自动唤醒（`zhuye-agent` 分支 `feat/background-watch-plugin` `fbb5c038`）+ 侧栏/进度条/问答选项卡三项 UX 改进**：
  1. **子模块 `background-watch` 插件与引擎原语**：`zhuye-protocol` 新增 `EventMsg::BackgroundTaskUpdated`（62→63）与 `Op::KillBackgroundTask`（28→29）；`zhuye-tools` 实现 `BackgroundWatchPolicy`、`background_wait`、`background_kill` 并纳入 `ALWAYS_ON_TOOLS` 与 `PlanModeGate`；`zhuye-core` `BackgroundTaskQueue` 补齐 `watch::Sender<u64>` 状态信号、每任务子取消令牌、`Failed` 唤醒修复与 `submission_loop` 会话空闲自动注入 `bg-wake-*` 续跑回合；`zhuye-plugin` 新增 `BackgroundWatchPlugin`（支持 `[plugins].disabled_plugins` 热卸载并复位 `auto_wake_on_finish`）与 `plugins/background-watch/plugin.toml`；`zhuye-shell` 新增按正则/退出唤醒的 MCP `shell_wait` 工具。
  2. **宿主机与 GPUI 原生后台监视面板**：`zhuye-desktop-host` 挂载 `BackgroundWatchPlugin`、`bundled` 暴露第 9 项内置门控插件及 `[plugins.config.background-watch]` 配置校验、新增 `services::agent::kill_background_task`（含无头桥 `zhuye_kill_background_task`）并在 `rebind` 驱逐策略保护含活跃后台进程的会话；GPUI 新增 `BackgroundTaskMirror`、`reducer_background`、底栏可折叠 `BackgroundStrip`（终止 / 清除已完成）及侧栏运行态呼吸灯。
  3. **三项对话与侧栏交互改进**：侧栏工作区列表超 5 个默认折叠为「显示更多」（`WS_GROUP_FOLD_LIMIT = 5`，检索自动展开）；Composer 与检查器未使用（`used == 0`）上下文进度圆环渲染中性空轨道并隔离空/会话元素 ID；`ask_user_question` 交互以只读 `TurnItem::QuestionCard` 持久化进入消息流并支持 `RolloutRecord` 跨消息历史回放与多题标签切换。

- **submodule 前移 `d79b2d82` → `e8b04b37` —— Plugin v2 / `ModelRoutingPlugin` / `smart-switch` / `tool-defer` 全链路与原生 UI 接线**：
  1. **构建与契约修复**：`Cargo.toml` 与 `zhuye-desktop-host` 引入上游 `zhuye-model-routing`；`list_hook_events` 与 `PluginHookForwarder::events` 补齐 `BeforeModelCall`、`OnModelPoolExhausted`、`AfterModelCall` 三类模型生命周期事件。
  2. **宿主运行时接线**：`state/plugins/` 升级 `bootstrap_plugins_v2` / `reload_plugins_v2` 挂载 `ModelRoutingPlugin` 与用户命令目录；`apply_bundled_tool_gates` 与 `thread_factory` 补齐 `deferred_call` 与 `tool_defer_enabled`；`state/quota/smart_switch.rs` 启动 `SmartSwitchController` 后台配额轮询发射 `GroupDrained`；`thread_factory` / `reload` 补齐 `[cache_warming]`、`[tool_results]`、`build_read_before_edit` 与 `CrossSessionRecallHook`。
  3. **桌面 UI 暴露**：`services::plugins::bundled` 与扩展中心「插件」页支持 8 个内置门控插件启停与 `[plugins.config]` / `user_config` 动态表单配置；模型设置左侧新增「智能路由」面板编辑 `TierRouter`、`[routing.main.complexity]`、`fallbacks` 与 `smart-switch`；行为设置页暴露 `tool-defer` / `read_before_edit` / `cache_warming` / `tool_results` 开关；Composer `/` 补全融合插件命令与用户自定义命令目录。

- **纯 Rust GPUI 原生前端重构与遗留 Tauri / React 栈彻底退场**：
  ① **核心桌面栈架构升级**：用基于 `longbridge/gpui-kit`（`gpui-fast` 原生 Metal / Vulkan / DX12 后端）构建的纯 Rust 前端 `crates/zhuye-gpui` 替换原 React 19 + Vite + Tauri 2 WebView 外壳；抽离完全 UI 无关的纯 Rust 宿主层 `crates/zhuye-desktop-host`（承接 `MinimalAgent`、`HostPlatformSink`、28 域 `services/` 与无头全链路桥接器 `examples/desktop_ipc_bridge/`）。
  ② **原生控件、状态机与主题体系**：实现 `ZhuyeTheme` 暖石墨暗色/亮色与一键 Monochrome 覆盖、内嵌全量双语 `locales/strings.json`（49 命名空间、2,257 条文案）、62 变体详尽 `EventMsg` 归约器、8ms/120Hz 节流批交付与控制通道 0ms 直通；自研流式 Markdown / Mermaid / LaTeX、VTE+PTY GPU 栅格终端（CJK 宽字符与 SGR 鼠标）、单槽 CDP 浏览器视图、虚拟化 Code/Diff 编辑器与「焰羽生花」矢量/粒子徽章，全覆盖 6 路由工作台、`BottomDock`、`Inspector` 5 档、命令面板、`SettingsView`、`AutomationPage`、`Trace/Usage`、`Connect` 与原生菜单/托盘/热键/macOS Dock 角标。
  ③ **遗留代码归档与工程门禁重构**：将重构前的完整原 Tauri 2 + React 19 代码（`src-tauri/`、`src/`、`public/`、`index.html`、`package.json`、`pnpm-lock.yaml` 及 Vite/Vitest/TS 配置）从提交 `93909fd2` 归档至只读目录 `archive/tauri/`（通过 `[workspace].exclude` 与 CI 门禁隔离）；移除根目录 Web 工具链入口与 WebDriver/Playwright 脚手架；应用图标/授权迁移至 `assets/` 并由纯 Rust `scripts/build.sh` 与纯 Python `scripts/gen-icons.sh` 驱动 `.app`/`.dmg`/`.deb`/`.AppImage`/`.exe` 打包；门禁 L1–L6、CI workflows 与 `desktop_ipc_bridge` 全数切换至纯 Rust 工作区。

- **修复 `7cfd87a8` 合并后三平台 CI 失败与实测暴露的切回重复渲染 / dock 隐藏缺陷**：
  ① **Windows Rust 测试与 E2E 环境隔离**：`src-tauri/src/workspace_state.rs` 单测改用 `tempfile::tempdir()` 替代硬编码 `/tmp`；`tests/e2e/window-env.sh` 在 `MINGW*/MSYS*/CYGWIN*` 下改用 `mkdir -p` 替代会触发 `Permission denied` 的 `mkdir -m 700`。
  ② **Ubuntu Rust 列表竞态与本地模型替身 `<system-reminder>` 匹配**：`src-tauri/tests/ipc_workspace.rs::session_meta_stays_first_line_when_mode_changed_before_first_message` 等待会话进入 `zhuye_list_sessions` 索引；`tests/e2e/mock-provider.mjs` 在识别当前轮用户提示词前剥除引擎追加的 `<system-reminder>` 块，修复 `approval-allow` / `question` / `switch-approval` 工具回执后误判 `unexpected prompt`。
  ③ **会话切回重复轮与 dock 收起态 / macOS AX 修复**：`Turn` 记录 `turn_started.turn_id` 为 `rolloutId`，`backgroundSessions.mergePendingInto` 同时按 `Submission.id` 与 `rolloutId` 原地合并去重（保留 `Submission.id` 承接后续在飞事件）；`.app.no-inspector .inspector` 补齐 `visibility: hidden` 与 `aria-hidden`；`window.scenario.test.ts` 与 `macos_agent_scenario.sh` 修复常驻 DOM 假阳性、WebKit 分裂 `Viewing session` AX 节点及英文大小写匹配。

- **快捷键注入 E2E 场景落地 + 原生菜单事件全接通（v1.14 快捷键基建）**：
  ① **产品修复**：原生菜单派发的 7 个 `menu-*` 事件此前只有 check-updates 有前端消费者（菜单 accelerator 还会吞掉按键，webview 侧同名快捷键永不触发）——`useMenuEvents` 全量接线（⌘, 设置 / ⌘B 侧栏 / ⌘\` 终端 / ⌘⇧M 切换模型 / ⌘⇧R 切换思考深度 / ⌘N 新建 / ⌘⇧I 中断），循环切换纯函数化（`menuActions.ts`：读当前 → 取下一档 → 写回 → 记 per-session 偏好，与模型页同款）。消解双重绑定：webview 删掉与菜单 accelerator 撞键的 ⌘N / ⌘⇧M / ⌘⇧R 分支，收件箱 / 单色模式改绑 ⌘⇧N / ⌘⇧U。
  ② **AX 驱动扩展**（`tests/e2e/macos_ax_driver.swift`）：`key <键名+修饰>` 组合键注入（全局 HID 层，activate 应用后投递；实测 `postToPid` 对部分组合键会被 WKWebView 吞掉，⌘K 正常而 ⌘I 无效，故组合键一律走全局层）、`resize <宽> <高>`（避开 useResponsiveShell 窄窗自动折叠）。已知边界：按 pid 的 AX 菜单栏子树不完整（仅系统 Apple 菜单可遍历），按名按压菜单项不可行。
  ③ **快捷键场景**：`shortcuts`（WebDriver）/ `shortcuts-macos`（AX 驱动）——⌘I dock「关→开」+ ⌘K 命令面板 + ⌘, 设置弹窗（`menu-settings` 消费链，含复按可重复触发）+ ⌘\` 终端面板，每步「按 → AX/DOM 断言 → 复原」。本机宿主 `shortcuts-macos` 已 PASS。已知产品怪癖登记：dock **开着**时 ⌘I 关不掉（store→UI 绑定「开→关」方向断开，稳定复现待修）；dock/终端开关状态持久化在 WebView localStorage（不随 `ZHUYE_HOME` 隔离），场景以 AXPress 按钮恢复基态。
  ④ **E2E 基建**：`E2E_PREBUILT=1` 跳过 Vite dev server（release 构建前端内嵌，UTM 来宾免装 pnpm，`tests/guest/*.sh` 默认开启）；AX 等待循环加 System Events「戳」（WKWebView 辅助功能树需 AX 客户端首连才构建——此前偶发「AX 树未就绪」SKIP 与组合键断言不稳的共同根因）+ 上限 20s→60s；`RUST_LOG=info,zhuye_desktop_lib=debug` 默认导出（应用日志不再只有 ERROR）。
- **桌面端非 GUI 全链路演练与离线网关门禁 + 四项后端接线问题修复**：对齐上游
  `zhuye-agent/tests/live/cli_e2e.*` 与 `tests/e2e_gateway/run.sh`，在不改动真机 GUI 窗口测试的前提下
  补齐桌面端完整 IPC + AgentThread + HTTP/SSE 全链路验证，并修复全链路实测揭露的四项桌面后端既有缺口。
  - **无头桥接器**：`src-tauri/examples/desktop_ipc_bridge.rs` 复用 `tauri::test::mock_builder()`
    与 `zhuye_desktop_lib::configure()` 生产唯一命令注册表、`events.rs` 及 `side_channel_forwarder`，
    通过 stdio JSONL 驱动全量 IPC 命令与事件流。
  - **双轨场景矩阵**：`tests/live/desktop_e2e.sh` / `desktop_e2e_run.py` / `desktop_e2e_lib.py` /
    `desktop_e2e_scenarios/` 组织 12 组 36 场景，支持 `ZHUYE_E2E_GATEWAY=1`（复用上游 `ScriptedGateway`
    离线确定性网关，零 token）与 `ZHUYE_LIVE=1`（对接 `desktop_e2e.toml` 真模型）；按场景隔离工作目录与进程，
    检查项经 `suite_absorb` 折算为标准 `.status`/`.cases`。
  - **门禁与 CI 集成**：新增 `tests/e2e_gateway/run.sh`、`tests/run_all.sh e2e-gateway` 独立入口（保持全量
    `ALL_SUITES` 不变）、`.github/workflows/ci.yml` 独立 `e2e-gateway` job（`GATE_STRICT=1`）、
    `tests/test_registry.py` 条目 `desktop.e2e.gateway` 及 L1 自测 `tests/static/desktop-e2e-contract.test.sh`；
    退役旧 Rust 骨架测试 `src-tauri/tests/ipc_live_cli_e2e.rs`。
  - **修复四项桌面后端既有缺陷**（均补齐单测/集成测试与网关端到端强断言）：
    ① 新增 `src-tauri/src/state/prompt_guard.rs` 并在 `install.rs` / `thread_factory.rs` / `reload.rs` /
    `agent.rs` 同步装配 `PromptGuard` 与共享 `GuardStats`（挂载 `agent.inner.tools`、主线程、子代理与侧通道，
    支持 `[prompt_guard]` 与 `ZHUYE_PROMPT_GUARD` 热同步及 `zhuye_query_guard_stats` 真实统计）；
    ② `thread_factory.rs` 补接 `.with_policy(Arc::new(cfg.routing_policy_with(&model_spec)))` 与
    `.with_effort_model_routes(cfg.effort_model_routes())`，打通跨组 `[routing.main].fallbacks`
    与 `[routing.main.complexity]` 思考强度分级路由；
    ③ `src-tauri/src/state/permissions.rs` 的 `FailsafePermissionResolver` 覆盖
    `resolve_with_resource` / `resolve_with_resources` 并委托 `PolicyEngine::default().evaluate_resources`，
    消除含 `resource_glob` 的 `deny` 规则对非目标路径的 fail-closed 误拦截；
    ④ 修复 `app-core/src/activity.rs::ActivityLog::clear_memory` 在 `persist=true` 时先占位释放旧 `Arc`
    再获取/新建持久化 logger，消除 `OnceLock` `Weak` 缓存导致 `zhuye_clear_activity()` 内存清空失效的问题。
- **智能切换（smart-switch）全链路落地（上游 feat/smart-switch，submodule 16abdff→aff1654 系列）**：模型组额度耗尽的准确识别与整组自动切换，引擎能力下沉上游（其他上游消费者共享），桌面做接线与第二步骤（图标 / 余额 UI）。
  ① **引擎侧（上游四能力提交）**：错误体耗尽分类（`billing/exhaustion`：402 一律钱包耗尽、`insufficient_quota` / `credit_balance_too_low` / `RESOURCE_EXHAUSTED` / `usage limit` / 中文余额额度词为强特征码，每分钟限流负向词一票否决）——4xx 余额类错误从 `GiveUp` 终止回合改为 `QuotaExhausted` 长冷却 + failover，五个 provider 的 429 分流保留 body 交统一分类；钱包余额 QuotaProvider 九家（DeepSeek / Moonshot / 硅基流动 / StepFun / OpenRouter / Novita / 智谱余额 / AiHubMix / new-api 中转站，端点对齐 QuotaHub，`QuotaSnapshot` 增 `balance` / `currency`，`balance <= 0` 判耗尽）；smart-switch 门控型 bundled 插件（`plugins/smart-switch/`，默认开）：余额主动轮询（默认 5 分钟）提前冷却、充值 / 窗口重置恢复解除冷却、整组耗尽发 `Routing{group_drained}` 前瞻信号（协议 additive）；`max_tokens = 0` = 本地窗口不判耗尽（钱包凭据 API 瞬时失败回退不误判）。
  ② **桌面接线**：`state/quota.rs` / `commands/config.rs` 镜像九家映射，`PlanQuotaSnapshot` 增 `balance` / `currency`；planFailover 主路径升级为引擎 routing 信号持久化跟随（`group_drained` 迁移 `[active].group`、`spec_fallback` 按 `targetHint` 跟随引擎实际切换目标），错误文案匹配降为兜底；模型组页凭据行加 `check_via` 余额来源下拉（13 家）与「查余额」试查 chip，`GroupNav` 加「整组冷却」耗尽徽标。
  ③ **内置 Provider 图标（第二步骤）**：`public/icons/providers/` 内置 58 个第一方厂商 SVG（lobehub/icons 体系，MIT 许可本地转拷），`providerIcon.ts` 本地化（离线可用，取代 models.dev 在线拉取）+ 关键词映射扩至全量 58 家；单色 SVG 走 CSS mask 跟随主题色（暗色不黑块）；`GroupDetail` base_url 输入行实时识别徽标。
- **修复非 macOS 平台编译失败（CI 三平台全红）—— shell_env PATH 补全的 cfg 门控不一致**：GUI 启动 PATH 补全
  （`src-tauri/src/shell_env.rs`，随 7d3fc67d 引入）里 `ENV_BEGIN_MARKER` / `ENV_END_MARKER` 两个定界标记带
  `#[cfg(target_os = "macos")]`，而消费它们的 `parse_snapshot_path`（纯函数）与 `capture_login_shell_path` 的脚本
  拼装**没有**同样的门控 —— macOS 本地编译通过，Linux/Windows 直接报 `cannot find value ENV_BEGIN_MARKER`
  （E0425 × 6 处）。CI 上表现为 clippy / cargo test 三平台全红 + native e2e 三平台窗口场景超时 900s（应用构建
  失败的次生症状，非独立问题）。修复：两个 marker 是平台无关字节串，**去掉 cfg 门控**（单测须在所有平台编入）；
  非 macOS 下生产路径不采样，仅单测引用 → 给 marker 与两个纯函数加 `cfg_attr(not(target_os = "macos"),
  allow(dead_code))` 放行无意义警告。顺带清理三处 clippy 硬错误（`models.rs` 模块 doc 列表缩进、
  `ipc_live_cli_e2e.rs` 的 doc 列表续行缩进 / 单模式 match / 多余 `format!`）—— 均为 `cargo fmt` 重排后暴露的
  存量 lint，语义不变。验证：非 macOS 分支用隔离 crate 模拟（编译零 error 零 dead_code 警告）、macOS 侧
  `cargo test` 全量 257 suite 通过、`cargo clippy --workspace --all-targets` 零 error、`cargo fmt --check` 干净。
- **Gemini 线格式接入模型组编辑器 + Persona 开关进设置表单（引擎 2eb29377）**：上游三能力批的桌面接线补全（此前仅指针前移，两处「有命令但无 UI 消费面」的半接线本轮补出界面）。
  ① **`endpoint = "google"`（Gemini `streamGenerateContent`）**：模型组编辑器线格式下拉收录 `google`；base_url 留空 =
  官方端点（`generativelanguage.googleapis.com`，版本段 `v1`/`v1beta`/`v1alpha`/`v1beta1` 归一，其余补默认 `v1beta`），
  占位符与 Key 行提示随线格式切换（GEMINI_API_KEY / GOOGLE_API_KEY env 兜底）。后端模型清单 / 连通性测试补 google 第三
  分支：新模块 `models_wire.rs`（线格式派发：URL / 鉴权头 / 测试请求与响应投影，从 models.rs 拆出守 500 行预算）+
  `models_google.rs`（Gemini 专属纯逻辑）—— 鉴权官方 `x-goog-api-key` / 第三方网关 `Bearer` / 空 key 一律不发头
  （与引擎 `zhuye-llm::providers::google` 同口径）；清单解析适配 Gemini 的 `{ models: [...] }` 外层：`models/` 前缀归一
  （存配置不拼出 `models/models/...`）、`inputTokenLimit` / `outputTokenLimit` 进窗口与输出上限、`supportedGenerationMethods`
  不含 `generateContent` 的条目（embedding / TTS）不作为对话模型提供；连通性测试走非流式 `models/{model}:generateContent`
  （`generationConfig.maxOutputTokens` 压 32，无 system 无 tools）。② **Persona / 用户偏好注入开关**（`[active] persona`）
  进设置「高级配置」结构化表单（`schema.ts` FieldSpec + 双语文案）：`None` = 默认开启；显式关闭后引擎不读
  `<workspace>/.zhuye/persona.toml`、`~/.zhuye/persona.toml` 与 `$ZHUYE_HOME/preferences.json`；文案注明模型学到的偏好
  须经 `preference accept` 审批门确认。③ 同批引擎侧「子代理越界写恒为硬拒」（堵权限规则直通逃逸向量）桌面零适配。
  测试：`models_wire` / `models_google` 15 条纯逻辑用例（URL / 鉴权 / 测试形态 / 清单过滤 / 前缀归一）+
  `groups.test.ts` google 线格式往返 2 条。
- **六项交互反馈修复 —— 智能折叠 / 文件预览高亮与分栏 / 检查器去重 / 菜单本地化 / 远程设置分区 / 个性化注入验证**：
  ① **窗口缩窄智能折叠**：新增 `logic/harness/shell/useResponsiveShell`（ShellBinding 挂载）—— resize 时实测
  `.main` 宽度，主区不足 520px 先收右 dock、仍不足再把左侧栏收进 rail（+48px 滞回恢复，逆序展开）；只恢复
  **被自动收起**的面板（`stores/shellUi` 新增 `autoDockCollapsed` / `autoRailCollapsed` 标记，用户手动开合即停手）；
  完整视图（`dock-full`）跳过。② **文件预览高亮与布局**：右 dock「文件」标签正文改走新组件
  `features/workbench/files/CodeViewer.tsx`（CodeMirror 6 只读查看器，`@codemirror/language-data` 按扩展名懒加载
  约 140 种语言 + 行号，取代 Prism 静态注册约 40 种且超 10 万字符退回纯文本的旧路径）；`.fdock` 由纵向 flex 改
  grid 左右分栏（目录树在左、正文在右），`.app.dock-files` 默认宽度 340px → `minmax(560px, 1.2fr)`，完整视图下
  内容占满窗口右侧。③ **检查器彻底去重**：检查器只留独有信息（上下文仪表 + 压缩统计 / 待处理交互 / MCP·LSP /
  Todo / 最近错误 / git 分支与提交历史）；「文件」「改动」子页签移除（后者迁为
  `features/workbench/git/ChangesTab.tsx`，审查标签改引新位置，testid 不变）、Token 用量与会话指标移除（归用量
  标签）、子代理 feed 移除（归子代理标签）；`InspectorTab` 类型收窄为 `'overview' | 'git'`，`Inspector.tsx`
  620 → 283 行并移出文件大小棘轮名单。④ **原生菜单随界面语言**：`src-tauri/src/menu.rs` 引入
  `MenuLocale` + `MenuLabels` 标签表（en / zh-CN），托盘文案同步（`tray.rs`）；新增命令
  `zhuye_set_menu_locale`（落盘桌面偏好 `desktop.json` 的 `menu_locale` + 立即重建菜单与托盘），前端
  `I18nProvider` 挂载与切换语言时同步调用 —— 启动按落盘值构建，无「先英文后切换」闪烁；Rust 单测锁死两语言
  文案齐全且中文包非英文复制品。⑤ **远程设备设置分区重排**：六卡平铺归组为四卡（iOS 设备接入 / 网络接入 /
  SSH 远程开发 / 状态与诊断），SSH 连接参数由一行内联输入改为逐行「标签 + 控件」，补齐此前只在草稿里存在
  未露面的 `port` / `user` 字段，活跃会话与已保存主机各自成小节。⑥ **个性化注入端到端验证**：新增
  `src-tauri/tests/ipc_agents_md_inject.rs`（真后端 + 真 AgentThread + 本地 mock 网关）—— 断言设置页
  「个性化」保存的正文确实进了首个 `/v1/messages` 请求体（`## Project Instructions` 段）、用户级与项目级
  AGENTS.md 合并顺序（用户级在前）、以及每会话只注一次（第二轮不重复注入）。
- **GUI 启动 PATH 补全 + write 工具 EPERM 根因修复 + workspace 外写走审批（引擎 ca7cc68）**：三件事出自同一会话实证
  （ZhuYe-Pages 工作区：agent 拿不到 `/usr/local/bin/node`、write 报 `Operation not permitted`、改动卡恒 +1 −1）。
  ① **PATH**：从 Finder/Dock/登录项启动的 GUI 进程 PATH 只有 launchd 最小集，agent bash（`env_clear` 白名单拷贝）/
  MCP stdio / LSP 全部继承 —— 新增 `src-tauri/src/shell_env.rs` 在 `run()` 早期补全：快路径合并 bootstrap 目录
  （`/usr/local/bin`、`/opt/homebrew/bin` 等）+ 后台 `$SHELL -ilc 'env -0'` 采样 login shell 完整 PATH（4s 超时、独立
  进程组，覆盖 nvm 这类只在 interactive rc 注入的版本管理器）；`ZHUYE_NO_PATH_FIX=1` 逃生。口径对齐 ZCode 的
  `runtimeLoginShellEnvCapture`。② **write EPERM**：根因在 PinnedWrite 的 stage+rename 原子写 —— macOS
  `fcopyfile(ACL|XATTR)` 整包复制被系统管理的 `com.apple.provenance` xattr 拒绝（EPERM），`fchown` 保留 wheel 类
  旧属组同样 EPERM；上游降级为 ACL 单独复制 + xattr 逐条复制（EPERM 跳过）、属组保留失败 warn+跳过（上游
  zhuye-tools，随 ca7cc68 进桌面）。③ **越界写审批**：write/edit/delete_file/notebook_edit 对 workspace 写根之外
  不再 `PathEscape` 硬拒，改经审批门新增的 `ask_tool_forced`（never-auto：完全访问/自动批准/模式直通全失效，
  权限规则与会话拒绝档仍生效，审批卡「始终允许本会话」可记忆）—— 对齐 ZCode「审批管危险操作、不设路径硬墙」；
  headless 无审批通道维持旧行为。④ **失败元数据结构化**：工具执行失败 output metadata 新增 `error: {type, message}`
  （`ToolError::kind()` 九类），前端可区分 EPERM / 路径越界 / 沙箱拒绝 / 审批拒绝。⑤ **改动卡累计**：
  `turnChanges.ts` 同轮同文件多次改动从 last-wins 改为 diff 增量拼接（引擎每次 edit 只产出本次替换的调用级 diff，
  last-wins 让卡头恒停在最后一次的 +1 −1）；`WRITE_TOOLS` 补 `ast`。已知限制不变：bash heredoc 写文件在落盘记录里
  无 diff/path，改动卡不可见（需上游在 bash 输出 metadata 增加写入检测，另行跟进）。
- **思考 / 工具活动显示对齐 ZCode Reasoning 方案 —— 思考滚动、展开可滚动**：思考折叠块升级为有状态切片组件
  `ThinkingCollapsible`（render 层本地实现退役，经 messageList slots 注入）：折叠摘要不再倾泻 60 字符原文快照，
  流式显示「思考中」扫光文字（ZCode `animated-gradient-text` 同款），结束后显示「思考 持续了 N 秒」—— 打点数据
  来自 store thinking item 新增的 `startedAt`/`endedAt`（新开思考记起点，工具落位 / 正文分段 / raw↔summary 切换 /
  回合收尾补记终点；回放与 `<think>` 合成条目无打点，回退「持续了几秒」）。展开正文 15rem 限高滚动 + 流式吸底跟随
  （新 hook `logic/conversation/messages/useBottomFollowingScroll`，移植 ZCode scrollMask：离底 ≤2px 跟随、上滚
  暂停、回底恢复，上下边缘 24px 渐隐遮罩）；已结束的内容展开停在顶部，阅读位置交给用户。工具侧：活动组 / 工具组
  组体限高 26rem 滚动（运行中的活动组吸底跟随），工具行参数区 15rem 限高滚动（长命令不再撑爆卡片）；`Collapsible`
  新增受控 `open`/`onToggle` 形态。i18n 退役 `chat.thinkingWith`，新增 `chat.thinking.thought` /
  `chat.thinking.durationSeconds` / `chat.thinking.durationFewSeconds`。
- **界面文字层级按 WCAG AA 重校准 —— 弱文字从 3.35:1 抬到 7.8:1，底色同步抬一档**：设计稿
  原值（暗色 `--fg` / `--fg-2` / `--fg-3` = `#e9e8e5` / `#949391` / `#676765`）在暖石墨底上
  只有 3.35:1（浅色更差，2.93:1），问候语副标题、会话时间戳、「对话 / 轨迹」标签、输入框
  占位符这些小字几乎读不出来。根因是 `--text-muted`（271 处）/ `--text-tertiary`（13 处）/
  `--text-faint`（15 处）三个语义名**全部别名 `--fg-3`**，另有 80 处直接写 `--fg-3` ——
  合计 379 条文字规则压在同一个色值上。一处 token 改动即可全覆盖，无需动 79 个 CSS 文件。
  暗色：`--fg` → `#f2f0ec`、`--fg-2` → `#c4c2bc`、`--fg-3` → `#a8a69f`；浅色：`--fg` →
  `#171614`、`--fg-2` → `#2f2d29`、`--fg-3` → `#45433e`。底色同步抬一档（暗色 `--bg`
  `#101011`→`#1a1a1a`、`--bg-2` `#161617`→`#232322`，浅色反向加深）以拉出侧栏与主区的
  层次差。**底色与文字必须同步改** —— 控制变量实测：单独抬底色会让所有文字对比度下降
  （弱文字 3.35→3.07、正文 15.52→14.20），只抬文字才是正解（弱文字 3.35→7.81）。
  落地后实测：主区正文 14.95:1、次级 8.83:1、辅助 6.46:1（暗色侧栏），浅色 16.01 / 11.02 /
  7.93，三档全部过 AA。同批清掉三处「弱文字再叠 opacity」的二次变暗：会话轨迹折叠态
  （`opacity .6` → 去层，3.26→6.51）、工具输出角色标签（`.7`→`.9`，3.92→5.57）、全局与
  设计系统禁用态基线（0.38–0.5 → 0.55，2.10→2.97）。`--bg-app-rgb` 等三组 rgb 变量与
  `appearance.ts` 的兜底值同步。

- **清空视觉基线目录 `tests/visual/__baselines__/`（254 张 / 15MB 出库）**：像素判定关闭
  （`VISUAL_DIFF_DETECTION = false`）后基线无消费方，残留基线双重过时 —— `/import` 路由与
  `settings-modal` 旧面已不存在（陈旧残留），其余内容停留在 2026-11-20 的界面，settings 14 个
  分区面基线从未入库。判定恢复时按既有流程重建：本机 `VISUAL_UPDATE=1` 出 macos +
  `visual-baselines` workflow 出 linux/windows；`__baselines__/<platform>/` 为空即首跑写入模式，
  spec 无需改动；旧图可从 git 历史检出。`tests/AGENTS.md` / `tests/README.md` /
  `tests/COVERAGE.md` / `src/features/AGENTS.md` 基线表述同步。
- **旧品牌残留全量清除**：文档（README 双语 / SUBMODULE / SECURITY / 文档站）、
  注释、品牌资产（占位图 / CNAME / npm 包名）与仓库 URL（`Asketisch/ZhuYe-Desktop`）
  统一到 zhuye；环境变量与测试探针前缀统一为 `ZHUYE_*`（更新检查
  `ZHUYE_UPDATE_URL`、L6 演练 `ZHUYE_LIVE*`、能力覆盖层 `ZHUYE_TEST_HOME` 等
  —— 顺带修复 `ZHUYE_LIVE=1` 与用例读取变量名错位导致 L6 无法开启的断线）；
  移除旧命名时代的一次性迁移逻辑（localStorage 旧前缀键搬运、agent 记忆旧目录
  搬运）。上游 submodule 同步全量更名（`zhuye_config::ZhuyeConfig` /
  `from_zhuye_section` 等），桌面随之切换并前移指针。
- 更新引擎至 main `e52bfdac`：子代理可沿用已完成会话继续执行，消息活动中标识续派；恢复会话时提示未确认结果的工具调用。
- 接入任务预算、工具日志、串行回合、动态上下文及来源治理配置，并让子代理继承父线程配置和工作区。
- 适配上游浏览器插件的新后端，桌面浏览器面板保留 CDP 帧流和交互。插件控制还需安装上游 browser 插件及其 agent-browser 可执行文件。

## 0.0.8 — 2026-11-27

- **submodule 前移 `ea7039db` → `5127f722` —— Seatbelt 放行 Mach IPC，修 Chrome headless `Abort trap: 6` 与 `/tmp` 死规则**：`(deny default)` profile 下补 `(allow mach-lookup)` / `(allow mach-register)` / `(allow ipc-posix-shm)` 三规则 —— Chromium 系工具起进程即需 launchd 服务查询与 `bootstrap_check_in`（MachPortRendezvous），缺任一直接 SIGABRT，`--no-sandbox` 也绕不开（本机 sandbox-exec 消融实证，最小集即此三条）；`/tmp`、`/var/tmp` 是指向 `/private/*` 的符号链接，Seatbelt 按 vnode 真实路径匹配，字面规则不生效（生产会话实证 `> /tmp/x` EPERM、heredoc 建临时文件失败），改写 `/private/tmp`、`/private/var/tmp`。`zhuye-sandbox` 103 测试全绿（含 rm -rf 拦截、git 保护等真实 sandbox-exec 集成用例），新增 profile 内容断言（三规则必须在、死规则字面必须不在）。

- **多 agent 同回合提问不再提前放行提交**：父 agent 与子代理同回合的提问共享同一父 turnId（子代理事件转发时重打父信封 id），reducer 曾在 `tool_call_end` 按 turnId **连坐清空**整个回合的 `pendingQuestions` / `pendingAskUser` —— 第一个提问被应答后，其余 agent 仍挂起的提问卡被误删、composer 在引擎还在等答案时提前回归。现移除连坐清理，挂起交互收敛为三条清理路径：store action（`approve` / `answerQuestion` / `answerInput`）IPC 后按 `request_id` 本地移除、`interaction_resolved` 事件按 `request_id` 逐条移除、`turn_complete` / `turn_aborted` 按 turnId 兜底。配套两处：① submodule 补丁（`zhuye-subagent` 转发白名单两处放行 `EventMsg::InteractionResolved`，`ea7039db` 已随 submodule main 直推上游）让子代理提问的了结广播进入父事件流，外部了结（TTL 过期/取消/中断）的挂起卡也能精确清理；② 提交门控补齐 —— `QuestionTakeover` / `QuestionModal` 每题都「选了选项或填了自定义」才「显示」提交按钮（未答完不渲染而非置灰，Enter 无从触发；两处同口径；空 questions 的请求保持可提交以解锁引擎），`AskUserTakeover` / `AskUserModal` 空文本置灰提交，显式跳过走 Skip / 关闭（空答案语义不变）。

- **`PROMPT_PROFILE_NOT_FOUND` 报错自清理，不再每次切回会话重复弹**：bind 恢复把 per-session localStorage 缓存的手动提示词 profile 原样重发（`syncSessionPromptSelection`），profile 已不在当前线程提示词库（换工作区打开老会话 / 内置变体随版本改名 / 用户层 `.zhuye/prompts/*.md` 被删）时引擎报本错误且校验失败**不落 rollout**，失败又被静默吞掉、缓存键不清理 —— 每次切回该会话都重复报错。现 store `subscribe()` 订阅到该 error code 时调 `clearStalePromptSelection` 清掉缓存键并拉一次 `promptList()`（引擎权威 selection 经 `prompt_list` 事件回流校准镜像），下次 bind 恢复跟随全局默认、不再重发；`PromptPicker` 经 `subscribePromptSelectionChanges` 进程内订阅同步回落回显。错误本身仍按事件通道原样展示一次，不掩盖；其他 error code（含同文案的 `PROMPT_SAVE_FAILED`）不触发清键。

- **图标源迁至 submodule `zhuye-agent/res/`，macOS 托盘改彩色直出**：上游 res/ 已提供 `logo.png`（应用图标源）与 `clear-logo.png`（透明底彩色徽章），与仓库根 `logo.png` / `tray.png` 逐字节相同，根目录两份重复资产删除，`gen-icons.sh` 默认源改指 submodule（`ZHUYE_ICON_SOURCE` / `ZHUYE_TRAY_SOURCE` 默认值与缺失提示同步，指向 submodule 未初始化时的 `git submodule update --init` 指引）。托盘 `icon32.png` 从「RGB 归黑 + alpha ×1.35 剪影」改为**保留原色原 alpha 直出**，`tray.rs` 去掉 `icon_as_template(true)` —— 菜单栏不再被系统着成纯黑/纯白，明暗外观都显示彩色公鸡徽记（几何管线不变：bbox 裁剪 → 方形居中 → 32×32 内容 28/32）。回落链路（托盘源图缺失 → logo.png 亮度阈值推导）保留 RGB 亮部颜色，与新彩色口径一致。门禁自测 `tests/static/gen-icons.test.sh` 的 cp 源与期望文案同步，res 源图缺失（submodule 未初始化）时显式 skip（build.sh 的 `icons:check` WARN 仍会点名，门禁不被静默弱化）；`build.sh` WARN 文案、`scripts/AGENTS.md` 双源契约（「仓库根单一源图」→「submodule res/ 双源，只读」）、`docs/architecture.md` §7 注释、`src-tauri/AGENTS.md` tray 行同步。

- **侧栏左下角改成整行设置按钮 + 版本 / 更新状态**：原先孤立的 26px 齿轮按钮改为铺满侧栏宽度的横向入口（齿轮 + 「设置」文案），点击下方新增状态行——绿点 + 当前版本号（`ping`），有可用更新时再显示琥珀点 + `有可用更新 · vX.Y.Z`（点击打开设置页的更新分区）。探测失败 / 离线时不显示更新提示，不谎报「已是最新」；rail 收起态只保留齿轮，状态行隐藏。版本与更新检查分别复用 `ping` / `zhuye_check_update`，无新增命令；`ShellBinding` 供数经 `HarnessData` 新增 `version` / `updateVersion` 两字段传给纯展示视图。补 3 个交互测试（整行入口与版本、更新提示点击、探测失败不显示）；顺手修复视觉构建入口 `tests/visual/main.tsx` 两处 v3 重组遗留的旧 import 路径（`RendererProvider` / `bootstrapAppearance`），`vite build --config vite.config.visual.ts` 已可产出并截图核对效果。

- **submodule 前移 `9e96988` → `991ab86b`（v0.1.17）—— 引擎目录大重组，桌面 4 处模块路径适配**：上游 37 提交里 30 个是把 45 个 crate 的内部实现按职责分入子目录（`zhuye-llm/billing`、`zhuye-memory/{insight,lifecycle,retrieval,storage}`、`zhuye-tools/{builtins,guards,checkpoint,interaction,execution,fs,web,human,plan,exec,meta}`、`zhuye-mcp/{protocol,protocol_ext,client,tools,catalog}`、`zhuye-lsp/{protocol,session}`、`zhuye-config/model_discovery` 等），`crates/protocol/` 零变更（`Op` / `EventMsg` / `Submission` 线格式不动），前端零改动。桌面适配 4 处「模块搬家、根级 re-export 未覆盖」：`app-core/src/worktree.rs` 的 `zhuye_tools::worktree::worktree_dirty` → 根级 `zhuye_tools::worktree_dirty`；`commands/lsp.rs` 的 `zhuye_lsp::matching` → `zhuye_lsp::session::matching`；`commands/mcp.rs` 的 `zhuye_mcp::registry` → `zhuye_mcp::catalog::registry`；`state/{install,reload}.rs` 的 `zhuye_config::discovery` → `zhuye_config::model_discovery`。同批带入上游行为修复（桌面均零适配）：大输出回执改头尾各半并标注总字节数与头尾偏移、bash 新增 `stdout_truncated` / `stderr_truncated` 且落盘文案改「已捕获输出」（`056f13a5`）；压缩管线四缺陷修复——单行超长内容绕过字符预算、快速回填守卫误用 `below_trigger`、手动强制压缩静默失效、`Skip` 不推进窗口锚点（`53909596`）；项目描述进默认提示词（`c80b6e26`）。后续指针再前移至 `502a620b`（上游 main 现尖端：`545fe218` kms Windows 编译修复 + `c63c4095` 新增 `res/clear-logo.png` 资源，零代码零接线）。

- **前端四层按 9 域族同构收拢，目录扇出全部落进渐进披露预算**：
  `contracts/`（61 平铺 → 8 簇 + `renderer.ts` 根 hub）、`features/`（42 切片
  目录 → 9 族）、`render/`（45 域目录 → 9 族，`styles/` 留顶层）、`logic/`
  （49 切片目录 → 9 族）统一采用 conversation / input / harness / workbench /
  orchestration / telemetry / knowledge / connect / pages 域族分类学（源自
  features 速览分组，设置并入壳层），跨层导航完全对齐；`utils/commands/`
  48 个领域文件与 `stores/agent/`（types/ + policy/ 拆分）同批归位。
  共 ~800 处 import 别名改写，`renderer.ts` 组装 hub、`commands/index.ts`
  barrel、`types/index.ts` 类型桶同步；`features/harness/shell` 与
  `render/harness/design-system` 的组件族子目录（topbar/pickers/dock/status）
  一并落位。新增 `render/AGENTS.md`、`logic/AGENTS.md`、`contracts/AGENTS.md`
  三个路由篇，各层登记表按族重写。每层独立提交，逐批
  `pnpm typecheck` + 全量 vitest（2089 用例）+ 渲染边界守卫全绿。

- **v3 迁移收尾：`src/features/` 兼容转发 shim 全部退役，73 个转发层清除、34 个测试跟随真身搬家**：
  v3 harness 重设计曾把控制器/hook 真身迁入 `src/logic/`、纯展示视图迁入
  `src/render/`，并在旧 `features/` 路径留下 1–3 行 `export * from` 转发 shim
  过渡。本次按「测试与源码同目录」惯例收尾：73 个 shim 全删；34 个
  就近测试 `git mv` 跟随真身进入 `logic/`（如 composer 9 个 hook/引擎
  测试、design-system 7 个、sessions 4 个）；全仓约 60 处旧路径 import
  （含 `logic/` 内部的反向引用与 `render/` 29 处 `PageShell` 引用）改写
  至真身别名。`features/` 只剩绑定壳（slot 组装件）与其测试；
  `features/AGENTS.md` 布局规则同步改写（控制器/hook 一律 `logic/<slice>/`）。
  每批独立提交并跑 `pnpm typecheck` + 全量 vitest（2089 用例），
  L1 静态门禁 27 项全过。

- **图片附件自带来源标注，模型不再反推「这图是哪来的」**：
  粘贴 / 拖拽 / 文件选择器导入的图片一律以内联字节提交，协议里只有
  字节 + MIME，模型无从得知出处 —— 实测会先在工作区 glob/ls 一轮反推。
  现在附件三入口在提交时记录来源通道（粘贴 / DOM 拖拽·浏览器选择器 /
  原生拖拽·选择器并携带绝对路径），发送时在每个图片 item 前注入一条
  本地化出处标记（如 `[图片 #1：剪贴板粘贴]`、`[图片 #2：来自本地文件
  /path/x.png]`），随消息进模型并落盘。
  标记对 UI 不可见：乐观渲染与队列预览只取首条文本；回放时按双语整块
  匹配还原为图片附件上的来源字段（缩略图 tooltip 可见），不渲染成用户
  正文；一键重生成按附件上保存的标记原样重发。视觉降级剥离图片时标记
  一并剥离，不留孤儿文本。新增 `stores/agent/imageProvenance.ts`
  （通道类型 + 标记构建 + `IMAGE_MARKER_RE` 整块判别）。

- **排队消息按 ZCode 的行形态重做，并支持拖拽调整顺序**：
  每行改为 `[⠿ 拖拽柄] 正文 / 附件名（下方弱化小字）… [↑ 立即发送] [✎] [🗑]`，
  整块是一张圆角卡、行间细分隔；按住拖拽柄可拖到别的行上重排（目标行
  顶部显示琥珀插入线），**顺序即 `drainQueue` 的发送顺序**。
  新增 store 动作 `reorderQueued(fromId, toIndex)` —— 队列按会话混存在
  一个数组里，重排只在前台会话的子序列内进行、其他会话条目槽位不动。
  会话内「排队」弹层不再自己维护一套行 UI，改为复用同一个 `QueueList`；
  底栏重复的「立即」按钮移除（每行已有自己的），只在运行中显示提示。

- **修复点击会话区靠右元素时整列横向滚走**：
  输入卡里的提示气泡是绝对定位浮层（隐藏时仍占布局），靠右的触发点把
  `.chatpane` 的 `scrollWidth` 撑出容器 31px，于是点击/聚焦容器内靠右的
  元素（如右上角胶囊）会让浏览器把整个对话列横向滚动过去，表现为「界面
  整体左移一截」。给 `.chatpane` 加 `overflow-x: clip`（纵向仍 visible，
  浮层可越出）彻底禁掉横向滚动。

- **多题问答改为「一题一页签」**：
  `ask_user_question` 返回多个问题时会一并呈现，原先竖向堆叠 —— 三个问题
  （每题 3–4 个选项 + 自定义输入）就把 composer 座位撑成一整屏，提交按钮
  要滚好几屏才够到。现在改为**一题一个页签**：页签按 `question.header`
  命名、已答的打勾、右上角显示 `1 / 3` 进度，底部提供「上一题 / 下一题」，
  一次只渲染当前题。答案仍按题号保存在组件内，切页签不丢；提交一次性回传
  全部 `answers[]`，未作答的题给空选择（与「跳过」同语义）。单题时不显示
  页签条。e2e（`window.smoke`）相应改为先切页签再作答。

- **修复右栏展开/拖宽后输入区控件互相重叠**：
  输入卡底栏左侧是「+ / 工作模式 / 提示词预设」、右侧是「用量环 / 模型 /
  思考深度 / 锁定 / 发送」。此前左簇是 `flex: 1`（basis 0）+ `min-width: 0`，
  空间不足时会塌成 0 宽，其子控件便**溢出压到右簇上**——右 dock 打开并拖宽、
  对话列被挤窄时（实测 1100px 窗口 + 620px dock，底栏只剩 156px）控件全部
  叠在一起。
  修法：右簇改为 `flex: none`（固定控件组不再被压扁）、底栏允许换行
  （左簇 `flex: 1 1 auto`，basis = 内容宽），放不下时右簇整体换到第二行；
  另加两条容器查询按对话列宽度依次收起「提示词预设」（<620px）与
  「思考深度」（<520px），优先保模型与发送。

- **四个通用任务模板收进「+」菜单的「建议」二级目录**：
  「探索并理解代码 / 审查代码改动 / 构建新功能 / 修复问题」原先散在两处
  （首页 Hero 下方的 chips、会话内「建议」chip），现统一为「+」菜单里的
  一个二级子目录，按「先读懂 → 再动手」分两组。点击语义不变：只**预填**
  composer 草稿、不自动发送。数据源 `logic/home/quickPrompts.ts` 单一。

- **会话改动下沉到每轮末尾，并补上逐文件「审查」**：
  原先是「全会话改动汇总成一块面板、挂在消息流顶部」，且只有路径、没有
  diff、没有审查入口。现改为**每轮一张卡**，挂在该轮 assistant 内容之后
  （对齐 ZCode v4 的改动卡位置约定）：折叠头显示文件数与增删行数，展开
  逐文件列出，行内「审查」按钮就地展开该文件的 unified diff。
  数据源是引擎 `edit`/`write` 工具输出自带的 `metadata.path` + `metadata.diff`
  —— **未新增后端命令**。

- **会话区右侧常驻工作台列收进折叠胶囊**：
  目标 / 计划 / 进程 / 上下文 原先摊在会话区右侧 300px 的常驻列里，把对话
  区挤窄且与右 dock 信息重复。现改为**浮在会话区右上角的折叠胶囊**：收起
  只显一行摘要（进程 / 目标 / 上下文% / 计划状态），点击展开成分节浮层面板
  （限高内滚）。绝对定位锚在 `chatpane`，**不占会话流高度**，展开也不会把
  输入区推下去。
  **计划正文仍在右 dock 的「计划」标签页**（浮出策略与 `PlanDock` 未动），
  胶囊里只给一个跳转入口。

- **修复切会话误报「提示词已刷新」，且提示词实际没切换**：
  两个缺陷同源 —— 前端拿自己的 `store.prompt.selection` 镜像当权威依据，
  而该镜像取自 `current_prompt_selection()`（会回落到全局默认），于是：
  ①几乎恒非 null → 每次切会话都下发 `Select` → 引擎必回 `prompt_switched`
  → reducer 无条件弹 toast，用户每次切会话都看到一条「提示词已刷新」，
  内容却毫无变化；②镜像初始为 `null` → 首个会话被误判「已是跟随默认」而
  跳过 `Select` → **上个会话的提示词残留到下个会话**。
  修法：`zhuye_bind_session` 回传该会话的**权威 override**（取自 rollout
  末次 `PromptSelectionChanged`，与引擎恢复逻辑同源同序），前端据此决定
  是否真要下发 `Select`（相同则不发）；reducer 侧只在**生效结果真的变了**
  时才弹提示。

- **界面配色与质感换为「烛夜 · Amber / Graphite」，并移除自定义主题色**：
  配色与材质刻度取自设计稿 `zhuye-agent-theme.html`（暖石墨中性色 + 琥珀
  强调色）。`tokens.css` 暗 / 亮 / 跟随系统三段逐值对齐设计稿，并成为强调色
  的唯一来源 —— 设置页「主题色」卡片（预设色板 + 取色器 + 重置）与启动时
  写到 `<html>` 上的 `--accent*` 内联覆写一并移除，旧偏好里的 `accentColor`
  读入即丢弃（无需迁移）。配套收尾：设置页套件的 `--z-*` 私有色板、Prism
  代码高亮、旧终端页、diff 增删行与八处状态色残留由写死的冷色改为 token；
  xterm 与 Mermaid 图表接上主题（从计算样式读 token，随明暗切换）；补齐
  16 个被引用但未定义的 token 别名。质感对齐（只动样式，不改组件结构）：
  圆角刻度压缩为 4 / 6 / 8 / 12、投影改为低不透明度的大软投影、焦点反馈
  改为 2px 琥珀外框、主按钮改为白色实心加顶部高光（悬停转琥珀）、输入卡
  改为单层悬浮卡（聚焦 = 琥珀描边 + 光晕）、用户气泡换细描边招角圆角、
  浮层统一皮肤、侧栏选中会话与右侧页签加琥珀指示条、状态点加同色光环、
  主区顶部加琥珀光晕。删除已过时的 `scripts/render-display-png.py`。

- **侧栏品牌位显示真实烛夜徽记**：harness 侧栏顶部的品牌位原先是占位用的圆角
  方块 SVG（accent 色实心），现替换为 `public/brand-mark.png`（18×18 渲染、
  64×64 位图，透明底彩色徽记，明暗主题通用）。资产纳入图标生成管线：
  `gen-icons.sh` 由托盘源图 `tray.png` 推导（裁内容 bbox → 方形居中 → 64×64，
  内容 56/64 与托盘 28/32 同比例；**保留原色不归黑**，与 template 托盘相反），
  缺 Pillow 时退 `sips -Z 64`，托盘源图整体缺失时回落应用图标；
  `--check`（`pnpm icons:check`）新增 brand-mark 存在性与对 tray.png 的
  新鲜度校验，环境变量 `ZHUYE_BRAND_MARK` 供门禁自测重定向。

- **修复 autopilot 重启用例的 read-modify-write 竞态（Windows runner 判红）**：
  `ipc_autopilot_restart` 的 `autopilot_recovers_interrupted_run_after_process_restart`
  在 Windows runner 上判红（同批次 macOS / ubuntu 均绿，本地 macOS 连跑 6 遍全绿）：
  失败现场的历史里只有一条 `failed`（`"autopilot interrupted by application
  shutdown"`），缺第二条 `success`。根因是**用例与 autopilot 驱动各写各的
  `history.json`，没有共同同步点** —— 典型的 lost update：
  1. 子进程被 kill 后，驱动接管租约的那一拍执行 `finalize_run_by_status`，
     **读-改-写整个 `history.json`**；
  2. 用例同时在读历史、改 `executedAtMs` 为「120 秒前」、再整份写回；
  3. 两者写回互相覆盖 —— 用例的「标过期」被驱动的写回抹掉，
     `executedAtMs` 复原成运行创建时刻 → `is_due` 判为未到期 → 第二条运行
     永不创建 → 断言 15s 超时。

  **实证**（CI 失败现场）：失败历史里的 `executedAtMs = 11:20:36`（= 运行创建
  时刻）而非用例写的 ≈`11:18:38`（120 秒前）→ 确证是被覆盖而非未写。

  修法：①先 `wait_history` 等驱动**完成接管**（历史里目标运行变 `failed`），
  **再**标到期 —— 此时驱动的最后一次写已发生，用例的写不再被覆盖；②按 run
  **id** 定位目标记录，不再假定 `history[0]` 就是它（驱动接管时可能在前面插入
  新记录）。产品行为零变化（仅用例时序）。

- **修复 GitHub CI 持续判红（Windows runner，submodule 侧修复）**：`rust test
  (windows)` job 在 `zhuye-sandbox` 的
  `protected_path_outside_writable_root_is_enforced_by_default` 上失败 ——
  期望 `EnforcedByDefault`，实得 `Unsupported{reason:"当前平台无可用沙箱后端
  (status=WindowsJobObject)"}`。根因不在生产代码，而在**用例把 macOS/Linux
  的结论写死**：「可写根外的写被默认拒绝」只在沙箱**真的接管了命令执行**时
  成立（Seatbelt / Landlock 会把命令裹进沙箱）；Windows 的 Job Object 后端
  （F24）已实现但**未接入 bash spawn 路径**（`tools/builtins/bash.rs` 只对
  Seatbelt / Landlock 包裹命令），Windows 上命令透传执行、写权并未被撤销，
  此时报「已强制只读」是对宿主撒谎。上游 ZhuYe 的跨平台 CI 只跑
  `-p tools -p config -p core -p rollout --lib`
  （不含本 crate），该用例从未在 Windows 上跑过；桌面端 CI 跑全量
  `cargo test --workspace --all-targets` 才第一次暴露。修法（submodule 内）：
  ①用例按 `sandbox.status()` 分平台断言（Seatbelt/Landlock →
  `EnforcedByDefault`；WindowsJobObject → `Unsupported` 且 `strict_paths`
  时失败关闭）；②新增**跨平台**回归用例（显式构造
  `backend=WindowsJobObject` 跑同一份断言并钉住原因文案），避免「只在
  Windows runner 才红」的盲区；③原因文案按后端如实分述 —— Windows 说
  「后端已实现但未接入 bash spawn 路径」而非误称「无可用后端」。产品命令 /
  Op / EventMsg / 配置与 SDK 公开面零变化，桌面端零代码适配。

- **会话列表壳过滤（修复 8 位 ID 空会话刷屏侧栏）**：侧栏曾成批出现 `d4c78c15`
  式 8 位十六进制空条目（4 小时 8 个）——磁盘实证为**上游 zhuye-agent mock
  测试 / example 直写真实 `~/.zhuye/sessions/` 的残留**（facade 默认 recorder
  落 `$HOME/.zhuye`、脚本无 `ZHUYE_HOME` 隔离；壳文件仅含 `session_meta` +
  审计记录、无任何用户消息，前端过滤被 `message_count` 的「计所有记录类型」
  语义穿透）。三层修复：
  1. **后端列表壳过滤**（主防线）：`zhuye_list_sessions` 不再返回「无首条
     用户消息且非子会话」的条目（`title = None && parent_session_id = None`，
     精化 → 过滤 → 分页的顺序保证手动命名的壳与分页正确性）；命名的壳与
     孤儿子代理维持保留策略，被滤条目 `zhuye_replay_session` 仍可按 id 访问。
  2. **存量清理**：删除当日 8 个 mock 壳文件（删前逐个校验无用户消息）。
  3. **上游脚本隔离**（上游仓库配套）：mock 测试脚本统一 `ZHUYE_HOME` 沙箱，
     recorder 不再触碰真实数据目录（上游侧变更，随下次 submodule 同步带入）。
  前端 `useSessions` 的 `message_count > 0` 过滤保留为双保险（注释对齐真实
  语义）；L3 `ipc_core.rs` 新增壳过滤用例（壳不出现 / 命名壳保留 / 孤儿子
  会话保留 / 正常会话出现）。

- **submodule 前移 `a7e5858`：子代理异步派发 + 回合挂起（桌面零代码适配）**：上游 `feat/async-subagent-suspend-turn` 合入 main —— `call_<role>` 新增可选 `mode=async`（缺省仍同步）：异步立即返回占位回执（`tool_call_end` 的 `output.metadata` 带 `async` / `pending` / `child_id`），子代理后台运行，父回合收尾前在 `check_stop` 挂起等待，结果注入当前回合同轮续跑（仍一次 `turn_complete`）；打断父回合同步级联取消在途子代理（异步不跨越派发它的回合）。Op / EventMsg / 命令面零变化，事件流形状不变（占位回执进消息流、子代理进度照常入 dock feed）。桌面配套：根 workspace `Cargo.lock` 的 tokio-util 0.7.18 → 0.7.20（新引擎代码依赖 0.7.20 新增的 `PartialEq for CancellationToken`，旧 lock 编译 E0369）；GUI dock feed「后台运行中」标注为可选增强待接（不阻断）。

- **右侧栏对齐 ZCode + 计划自动展开 / 可滚动 / 可执行**（会话 `889c3bd0` 计划呈递修复）：
  1. **右 dock 标签页化**：从五档固定按钮改为 ZCode side-pane tabs 同款 —— 标签条（图标胶囊 / 拖拽排序 / 中键关闭 / 右键菜单「关闭·关闭其他·关闭所有」/ 标签总览搜索 + 最近关闭 / ⌘⇧F 完整视图）、新标签页启动器（检查器 / 文件 / 浏览器 / 审查 / 子代理 / 用量，有计划时追加「计划」）、内容面板按标签**保活**渲染（非激活 `hidden`，切来切去不丢状态）、关掉最后一个标签页即收起侧栏、重新展开补启动器。终端保留底部面板（不迁入启动器）；浏览器因后端单实例保持单例。`shellUi` 新增 `dockTabs` / `dockActiveId` / `recentlyClosedTabs` / `dockFullView`，旧 `dockMode` 持久化读入即迁移。
  2. **计划升为顶级 dock 标签**（`PlanDock`，从 Inspector 迁出）：根节点 `flex:1; min-height:0; overflow-y:auto`，配合 `.dock-body` 高度约束层修复「计划不可滚动」；原 Inspector「计划」子页签移除。`usePlanSurfacing` 触发源从仅 `pendingPlan` 扩为 `pendingPlan` / `plan`（终稿，含回放水合）/ `planDraft`（草稿落盘），按 id / 路径去重，同一计划只主动展开一次；切到无计划会话自动关该标签。
  3. **草稿可执行兜底**：草稿已写好但模型用纯文本收尾（未调 `ExitPlanMode`）时，`PlanDock` 与 composer 审批条新增「提交并执行」入口 —— 调 `zhuye_exit_plan_mode`（引擎侧读真实 `.zhuye/plan/*.md` 发 `plan_ready`），`planSubmitSignal` 让下一次 `plan_ready` 到达即自动批准 + 补发「计划已批准，请按计划开始执行」。
  4. **引擎侧配套（submodule）**：预算收尾提示计划感知（Plan 模式不再注入 `FINAL ANSWER` 诱导，改 `runtime.nudge-final-plan`）、`PlanWrite` 输出提示下一步调 `ExitPlanMode`、提示词把「PlanWrite 成功后必须调 ExitPlanMode 收尾」写成硬约束、`check_stop` 守卫否决「已写 plan 却未提交」的收尾（上限 2 次）、强制收尾轮 Plan 模式保留全量工具且工具调用真正走 `ToolExec`（此前直接 `CheckStop` 导致 `ExitPlanMode` 永不执行）、`Op::ExitPlanMode` 读最新 plan 文件而非占位串。

- **思考强度偏好持久化（修复「选了 max 显示 medium」）**：composer / Models 页选档走
  `Op::SetEffort` 只写**当前会话线程的内存槽位**，而每次换绑（切换会话、保存设置 /
  配置热重载、模型切换、重启）都会以 `[model].reasoning_effort` 的配置默认值重新播种
  档位 —— 用户选的 max 静默变回配置里的 medium。新增 `effortPreference`
  （per-session localStorage + `'new'` 预创建键，仿 permissionPreference）：显式选档落
  偏好，bind / 配置重载后 `syncEffortPreference` 对比线程槽位并重放选档（一致则跳过，
  不发冗余 op）；模型不支持时由能力表在发 wire 前钳制降级，槽位存原始档无损。写入点：
  composer EffortPicker / Models 页 effort 控件 / `/effort` slash；恢复点：bind 链、
  模型切换成功后（含 capability 缓存失效）、配置保存成功后、EffortPicker 的
  `config_reloaded` 监听。

- **权限三档 + `/` 命令对齐 ZCode（第二轮交互收敛）**：
  1. **权限三档**：composer 权限菜单收敛为 ZCode 同款三档单选 ——
     **询问**（wire `prompt`，语义升级见下）/ **自主模式**（wire `auto`，
     在有风险时询问）/ **完全访问**（审批策略 `full_access`，切入走
     确认弹窗）。计划移出权限菜单，入口保持在「+」菜单与 `/plan`；
     会话处于计划模式时三档都不勾选，菜单顶部显示计划态提示行。设置页
     行为分区同步：三段 Segmented（计划/询问/自主模式）+ 完全访问开关；
     原审批策略四段 Select（跟随模式/请求批准/帮我批准/完全访问）从 UI
     移除（wire 值保留兼容，偏好读写不变）。
  2. **询问档语义升级（上游）**：`PermissionMode::Prompt` 从「逐工具
     审批」升级为「只读探索 + 危险拦截」—— `zhuye-hooks` 新增
     `ask_mode` 判定（复用 PlanModeGate 只读白名单 + bash 分级）：
     只读工具与 Safe bash 自动放行（审批门 `ApprovalGate` Prompt 臂
     免弹窗批准）；写类工具（write/edit/delete_file/notebook_edit/
     ast 改写）直接拒绝「询问模式下不能修改文件」；Risky/Dangerous
     bash 拒绝并带命令；其余未知工具落回审批弹窗兜底。`pre_loop` 的
     write/edit 工具裁剪同步扩展到 Prompt 模式。Op / EventMsg 零变化。
  3. **`/` 命令对齐 ZCode**：弹层候选置顶六命令 —— `/plan`（开启计划
     模式）/ `/goal`（显示或设置当前会话目标）/ `/compact`（压缩上下文，
     **可附加指示**）/ `/init`（根据项目创建或更新工作区 AGENTS.md，
     模型驱动：固定提示词 + args 附加块，agent 分析项目后写入，
     `AgentsMdHook` 下轮自动读取）/ `/btw` 与 `/side`（新建并打开辅助
     对话：启动侧通道后跳转 `/lanes` 泳道页；无参数给用法提示）。
     「+」菜单同步追加「辅助对话」「初始化 AGENTS.md」。
  4. **`/compact <指示>` 上游贯通**：`Op::Compact` 增加可选
     `instructions`（serde default，wire 兼容）；`AgentConfig` 新增
     `compact_focus` 槽，`pre_loop` 手动压缩时取出注入摘要 prompt
     （`Summarizer::summarize_*_with_focus`，默认实现回落旧方法，
     旧 summarizer 实现零适配）。`zhuye_compact(instructions?)` 命令
     参数随之扩展。

- **计划与消息流交互对齐 ZCode（8 项体验修复）**：
  1. **计划模式免确认 + 新会话粘性**：上游 `dispatch_plan_request` /
     `dispatch_plan_request_blocking` 在会话已处于 Plan 模式时直接跳过
     （不再发 `PlanRequest` 弹「进入计划模式？」）；前端新增
     `permissionPreference`（per-session localStorage + `'new'` 预创建键，
     仿 approvalPolicy），首页选「计划」随首条消息建会话后由
     `syncPreferredPermissionMode` 校准（`useEnsureSession` 转正键、
     `ChatBinding` bind→replay 后应用；老会话尊重 rollout）。
  2. **完全访问在计划模式下放开 bash**：上游 `HookContext` 增加
     `approval_policy` 字段（additive，serde default），工具队列从
     `ApprovalGate.turn_policy` 注入本回合策略；`PlanModeGate` 的 bash
     分支在 `FullAccess` 下直接放行（write/edit 仍受 `.zhuye/plan`
     白名单约束）。Op / EventMsg 零变化。
  3. **web_search 无 API key 不暴露**：桌面新增 `state/web_search.rs` ——
     插件门之外再要求 `[web_search].api_key` 或 `BRAVE_API_KEY` 非空，
     否则工具不进共享注册表（install 与 `apply_bundled_tool_gates`
     同一判定）；同时 `construct_thread` / 侧通道工厂补
     `with_tool_env`，配置的 key 此前从未注入（CLI headless 同口径）。
  4. **计划审批迁出全局弹窗**：`PlanReadyModal` / `PlanRequestModal`
     删除；计划到达由 `usePlanSurfacing` 自动打开右 dock「计划」页签
     （`usePlanSurfacing` 同时把已在计划模式下的冗余 request 以
     manual_approve 静默应答）；Inspector 计划页签新增挂起计划卡片；
     输入框上方新增 `PlanApprovalBar`（同意执行计划 / 逐项确认 /
     查看计划；请求态进入 / 暂不）；挂起时输入框 placeholder 切审批
     语境，发送文本 = `revise` 打回并以 steer 注入反馈（同回合改计划）。
  5. **思考并入工具折叠栏**：`MessageList::groupToolNodes` 重构为活动
     缓冲 —— 思考（含 `<think>` 标签拆出）与工具调用同组折叠，跨正文
     保留到后续工具一起成组，无后续工具回落独立思考块；活动组组头
     带去重工具名（`执行 bash ×2` 等），折叠态可读「动过什么」。
  6. **流式光标移除**；**右侧凭据池移除**（StatusPanel 段与 Inspector
     概览分区，设置页模型组健康点保留）；**标题条 dock 快捷按钮
     （浏览器/文件/用量）移除**（与 dock 页签重复，档位只在 dock 内
     切换）。
- **CLI 端到端演练扩成场景套件（上游 tests/live/cli_e2e.sh，31 场景，
  本地专用不进 CI）**：原单流程脚本（plan → 确认 → 开发 → git commit）
  扩成**场景套件** —— 一场景一进程（崩溃 / 超时互不牵连），每个检查项
  折成一条 tcase。覆盖 agent 协议面七组：plan（出 plan / 打回修订 /
  只读门控，含沙箱 `.git` 归属快照回归点）、goal（自校验达成 / 未达成
  续作注入 / 预算熔断 / goal-queue 插件）、compact（阈值自动压缩 /
  手动强制压缩**绕过熔断守卫** / LLM 摘要 / **rapid-refill 熔断**
  —— sess_77cd626f 事故形态 / 窗口占满收口）、cache（空闲期保温 /
  命中读取 / 写入分段）、interact（中断 / 转向 / 提问 / 审批放行与拒绝）、
  session（续作回放 / 回退截断 / 迭代上限 / token 预算）、ext（子代理 /
  后台任务 / 客户端远程工具 / 管理面 Op）、guard（OS 沙箱越界拦截 /
  `read_before_edit` hook 未读先写被拒 / 回合级审批策略 deny 与
  full_access）。两种模式：`ZHUYE_LIVE=1`
  走真实模型，`ZHUYE_E2E_MOCK=1` 走内置 mock provider 离线自检
  （123 项检查全绿，多次连跑结果一致）；真模型下 31 场景全量
  **87 通过 / 27 跳过 / 0 失败**。首发暴露的问题全部属**场景设计**（引擎
  行为均正确），已修正：goal 裁判未判达成改为跳过、迭代上限判据改用模型
  调用次数、后台任务注入改用 rollout 观测、`read_before_edit` 改为「成功
  read 前不得有成功写入」的顺序断言、`plan_readonly` 打回而非批准。断言只到**协议形状 + 产物
  存在性 + 终态语义**，不断言模型文本；真模型不配合（如该用
  `bash(run_in_background)` 却去查 `background_status`）判**跳过**而非
  失败 —— 协议面无异常，缺的是模型配合，确定性口径由 mock 自检覆盖。
  真模型跑全套还暴露并修掉两处场景设计问题（均非引擎缺陷）：
  `plan_readonly` 此前批准 plan，批准会合法切出 plan 模式，之后的 write
  不再受只读门控约束（leak.txt 真的落盘）—— 改为**打回**，会话停在
  plan 模式；`resume` / `rewind` 依赖 request_echo 回显判断历史，真模型
  不回显 —— 改以 rollout 为真相来源。桌面仓库不保留副本 —— 对上游仓库运行：
  `ZHUYE_E2E_MOCK=1 bash ../ZhuYe/tests/live/cli_e2e.sh`（`ZHUYE_E2E_BIN`
  可指桌面构建的二进制验 pin 态）。
- **submodule 升级（98072c5e → df99688f）—— 压缩水位按同一次模型上报校准**：
  本地估算偏低时，microcompact 会在真实上下文仍超阈时提前返回，
  rapid-refill 守卫把这次弱压缩登记成成功，后续更强阶段被熔断拦住。
  现用「本次上报值 / 本地估算」计算 1–3 倍缩放，microcompact 与
  smart_prune 都按缩放水位决定是否继续升级；只有缩放后低于触发阈值
  才登记快速回填锚点。没有上报、上报为 0 或手动压缩哨兵时比例为 1。
  压缩决策日志提升到 info，包含阶段、本地值、缩放值、上报值、阈值和
  停止原因，不记录消息正文。`CompactionOutcome.below_trigger` 是引擎
  内部字段，Op / EventMsg / 命令面零变化，桌面零代码适配。
- **CLI 真模型端到端演练脚本（上游 tests/live/cli_e2e.sh，本地专用
  不进 CI）**：把本次人工验证
  的全流程固化为可重放自动化 —— 实际构建 zhuye-cli → 隔离工作区 +
  plan 模式启动（stdin JSONL Submission 驱动）→ agent 出具 plan →
  确认 plan（自动批准 auto_mode）→ 正常开发 → git init + commit →
  断言产物。隔离：mktemp 假 HOME + ZHUYE_HOME，rollout / session
  notes 全落临时目录，不污染真实 ~/.zhuye；git 身份经假 HOME 的
  .gitconfig 提供。端点 / 密钥 / 模型 / 上下文窗口 / 思考强度 / 任务
  提示词 / 验收期望集中配在 `cli_e2e.toml`（全中文注释，字段级
  `ZHUYE_E2E_*` 环境变量覆盖，脚本据其在隔离 HOME 生成独立引擎
  配置；入库的是 `cli_e2e.example.toml` 模板，真实 toml 已
  gitignore，首次运行自动从模板落一份）。断言只到**协议形状 + 产物
  存在性**（plan markdown 非空、审批后权限切换、全程无
  compact_rapid_refill、产物齐、提交由 agent 在沙箱内完成），不断言
  模型文本。端点不可达判 **SKIP** 不判失败;本地专用、不进 CI 门禁链
  （依赖本机真实端点），默认跳过，脚本落地上游 `tests/live/`（与免费
  模型池 pytest 互补：那边测协议形状，这里测真实模型下的完整工作流
  回归），桌面仓库不保留副本 —— 对上游仓库运行：
  `ZHUYE_LIVE=1 bash ../ZhuYe/tests/live/cli_e2e.sh`（`ZHUYE_E2E_BIN`
  可指桌面构建的二进制验 pin 态）。
- **submodule 升级（e246299e → 98072c5e）—— compact 幽灵压缩修复 + 触发
  阈值按模型窗口推导 + 沙箱 .git 归属快照 + 阈值按当前模型重算**：修复
  `compact_rapid_refill` 熔断误杀健康会话（实证：MiniMax-M3.1-Flash（1M
  窗口）的 12K token
  plan-mode 会话在第 5 步被熔断）。两层修复：① **幽灵压缩**——压缩器
  三级（microcompact 提前退出 / smart_prune 未越阈 / 摘要不可用）全部
  空转时，消息列表原样却被包装成 `SmartPrune(removed=0)` 返回，pre_loop
  据此给 rapid-refill 守卫登记锚点，上下文没变小 → 后续每步越阈被判
  refill，3 连击 Abort；现提前返回与尾部兜底在 removed=0 且
  truncated=0 时一律降级 `Noop`，pre_loop 上膛口径收紧为「有效压缩」
  （removed>0 或有摘要，与落盘空压守卫同齐）。② **阈值推导**——
  `触发点 = 模型上下文窗口 × 压缩比`，取代一刀切 10K：窗口解析顺序为
  显式配置（`[context_windows]` / `[model].context_window`）→ 引擎静态
  表（MiniMax M3 系 = 1M）→ models.dev → 128K 兜底；压缩比经新配置
  `[compact].trigger_ratio` 调整（默认 0.85，>1 钳 1、≤0 回落默认），
  `[compact].trigger_tokens` 保留为显式绝对值逃生舱。桌面 facade 与
  CLI exec 两条装配路径统一走同一推导（此前 facade 只认 env/TOML 显式
  值，窗口联动静默失效）。按新默认无需任何配置：MiniMax-M3.1-Flash
  触发点 850K、200K 窗口模型 170K、未知私端模型 108.8K。③ **沙箱 .git
  归属快照**——两轮修复：顶层 `.git` 无条件只读 deny 会堵死非仓库
  workspace 的 `git init`（mkdir/touch .git 全 EPERM）；改「存在才
  deny」后又因 profile 每条命令重建，agent 在同一条命令里 init + add
  成功、下一条命令起 `.git` 变只读，commit 永远拿不到 index.lock。
  现以 `GitProtectionSnapshot`（会话级归属快照）定案：只读保护的是
  **会话开始前已有提交历史的用户仓库**（改 hook 即提权面）；agent
  `git init` 的空仓库（unborn HEAD）归 agent 所有、全程可写，提交
  历史一经产生下个会话起恢复保护；判定失败（worktree 指针 / 读不到
  HEAD）fail-closed 视为用户资产。快照由 `AgentConfig::new` 创建，
  经 `ToolContext` 同源透传前台 BashTool 与后台 bash，子代理显式继承
  父会话判定。`.agents` / `.aws` / `.zhuye` 保持无条件只读。
  真机回归 `agent_can_init_add_and_commit_across_commands`（跨三条
  命令 init→add→commit，反向验证变异回逐命令语义即红）。④ **compact
  阈值按当前模型重算**（98072c5e）：此前阈值在启动时冻结，模型热切后
  失配；且「只截断、无移除」的真实压缩被幽灵压缩守卫当成空操作丢弃。
  现每次压缩决策按当前模型窗口重算阈值；实际发生的改动写入
  `RolloutRecord::Compaction.context_snapshot`（可选字段，serde default
  容忍旧记录）供 resume 恢复；上下文超限且无法压缩时返回可诊断错误。
  `RolloutRecord` additive 增量（可选字段），Op / EventMsg 零变化，
  桌面零代码适配。
- **submodule 升级（28c0b9a8 → e246299e，切跟 main）+ MCP 宿主互操作接线**：
  上游 `McpLifecycleEvent` 新增 `Elicitation` / `ToolsChanged` 两个宿主
  变体，协议新增 `EventMsg::mcp_elicitation` 事件与
  `Op::McpElicitationResponse` 回执（另含执行边界加固、
  `[compact].trigger_tokens` 透传修复、门控插件分支合入）。桌面
  lifecycle 转发器对齐 exec bootstrap 参考实现：elicitation **先登记
  waiter 再推事件**（顺序颠倒回执会被引擎按「无对应 waiter」丢弃；
  broadcast 无订阅者时立即 cancel 了结，不杀转发循环）；ToolsChanged
  按 `McpTools` 所有权增量同步注册表（消失的反注册、新增绑活连接
  重注册，插件挂载级 manager 工具不经注册表只记日志）。elicitation
  等待表为 agent 生命周期唯一一张（`AgentInner.mcp_elicitations`），
  thread_factory 装进线程 `approval_context`（rebind 清空重建，旧会话
  未决请求随 oneshot drop 快速失败），插件侧与主线程同表共享。回执
  命令 `zhuye_mcp_elicitation_response` + IPC 包装 + op/event 类型 +
  契约样本 + 真后端 IPC 测试已接线；**GUI elicitation 弹窗待接**
  （未决请求由引擎 TTL 以 `cancel` 兜底，fail-closed 不悬挂；面板与宿主侧 TTL 兜底已在「未发布」的 `611b20c` 轮闭合）。跟踪
  分支自 develop 切回 main（`.gitmodules`，SUBMODULE.md 同步改述）。
  同批适配：上游权限求值安全加固 —— 带 `shell_pattern` 的 Allow 规则
  命中含未解析 shell 语法（`$` / 反引号 / 重定向 / `{}` / `()` 等）的
  命令时，即使 glob 命中也降级 `Ask`（glob 不理解 shell 展开，命中 ≠
  已授权）；桌面 `escaped_literal_shell_pattern` 测试按新契约改写并补
  无特殊字符的 Allow 正向对照。`op-parity` 门禁的变体正则同步支持
  元组形式（`Name(...)`，此前只认 `Name {` / `Name,`）。
- **macOS 菜单栏托盘图标换新「金焰凤凰花环」**：托盘源图与应用图标
  源解耦 —— 仓库根新增 `tray.png`（金焰凤凰花环徽章，独立于
  logo.png 应用全家），gen-icons.sh 的 icon32 从它推导：裁内容 bbox →
  方形居中 → 32×32（内容 28/32 留菜单栏呼吸位）→ RGB 归黑 +
  alpha ×1.35（template image 只取 alpha，系统按外观着色；轻度增益
  补 16-18pt 实际渲染的笔画实度）。`tray.png` 缺失回落 logo.png 亮度
  阈值推导（历史行为）；`--check` 增加托盘源新鲜度独立校验；环境
  变量 `ZHUYE_TRAY_SOURCE` 供门禁自测覆盖。
- **发送前模型守卫（mock 运行时显式拦截）**：空会话的完整成因闭环
  —— mock 池由 env `ZHUYE_MODEL=mock` / `ZHUYE_PROVIDER=mock` 显式
  opt-in 注册，且**优先级高于配置文件的 `[active].group`**；继承了该
  环境的应用实例整个运行时解析到 mock，任务消息进 mock 模型即时失败，
  占位线程的 bootstrap 落盘留下空会话。Composer 发送与命令面板分发
  现统一前置守卫：`agent-status` 显示无模型或 model 为 mock/空时拦截
  发送并 toast 指明排障方向（检查 env 或启用模型组）；status 缓存未
  就绪时放行（不因状态未查询而堵死发送）。
- **侧栏过滤占位空会话（0 消息且未命名）**：排查「未归属」分组大量
  id 前缀空会话 —— 落盘实况为 `session_meta` + 2 条
  `prompt_selection_changed`（selection=null = 跟随默认），model=mock、
  workspace="."：默认配置的占位线程上首个 op（prompt/permission 同步）
  即触发 SessionMeta 落盘，本应跟进的用户消息被 workspace/模型守卫
  拒绝，留下无内容会话。侧栏/分桶现过滤 `message_count === 0` 且未
  命名的会话（手动命名视为有意保留；首条用户消息落盘后自动回归列表）。
  引擎侧「非 UserInput op 不落 SessionMeta」的根治属上游 follow-up。
- **设置「高级」页隐藏 9 个无消费面分区**：逐分区核实（引擎生产代码 +
  桌面 src-tauri/app-core 双向 grep）后，`analytics` / `notifications` /
  `postgres_session` / `sse_redis`（headless 服务端部署件,桌面运行时
  未接线）、`bridge` / `voice` / `dap` / `acp`（上游 schema 自述 P2/P3
  stub）、`config_version`（引擎内部计数）标记 hidden 不再进表单 ——
  这些分区填了没有任何行为。定义与 i18n 保留（引擎接通后去掉标记即
  恢复展示），存量 TOML 值原样保留；结构化分区卡由
  `SIMPLE_FIELDS_BY_SECTION` 派生,隐藏分区不再产生空壳卡。保留项均
  真实接线：sandbox / routing / coordinator（引擎 bootstrap 消费）/
  ask_user_question / model / model_discovery / sanitize / prompt_guard
  / plugins / bundled_skills 与全部 COMPLEX_SECTIONS（mcp / lsp / hooks
  / subagent_models / feature_flags / routing）。
- **自动压缩阈值下沉为模型组配置（默认 85%）**：设置页全局「接近最大
  上下文时自动压缩」开关移除，改为模型详情 → 高级配置的组级
  「自动压缩阈值」百分比输入（空 = 默认 85%，越界值不写入）。上游
  `fix/effort-xhigh-ladder` 新增 `ModelGroupSection.auto_compact`
  （`28c0b9a`，已推送；引擎不消费，仅作持久化位 —— 桌面落盘走 serde
  重序列化，GUI 私有键会被静默丢弃）。autoCompact 控制器读活跃模型组
  的阈值（越界钳 5%-95%），上下文来源不变（`[context_windows]` 配置 →
  会话上报窗口兜底）；localStorage 开关偏好（`zhuye.autoCompact`）
  不再消费，自动压缩恒启用。结构化配置表单同步移除 `compact` /
  `token_budget` 两个分区（压缩触发已下沉为组级阈值，token 预算属
  引擎底层治理参数；存量 TOML 里的这两个段原样保留，高级编辑器仍是
  出口）。
- **`/plan` 二次修复（首页场景）+ 模式指令前置到输入框最前**：上一轮
  只把斜杠分发切到 `SetPermissionMode`，但首页（未建会话）时模式落在
  占位线程上，首条消息建会话 rebind 出的新线程回落默认 —— 模型调
  `EnterPlanModeTool` 再次弹「进入计划模式?」（实测踩过）。现在与
  `/plan` 提示词预设完全同语义：登记 plan 预设选择（'new' 键随建会话
  转正，bind 时 `syncPlanPresetPermissionMode` 校准兜底）+ 有任务文本
  先 `ensureSessionReady`（模式/消息都落真线程）+ 下发
  `SetPermissionMode(Plan)` + 提交消息。「+」菜单的 计划/目标 填充
  改为**前置**到输入框最前（`/plan 为官网做规划`），不再追加到末尾
  语义倒挂；空输入维持 `/plan ` 待补参数。补 3 例行为锁定测试
  （前置填充 ×2 / 预设登记落键）。
- **思考强度 pill 换模型即时刷新**：effort capability 查询原为静态
  key + 30s staleTime，切换模型后前端缓存不失效，pill 继续显示旧模型
  档位。改为**按模型 spec 分键**（store `session.model`），ModelPicker
  切换成功后乐观同步 `session.model`（引擎只在下次 turn 才发
  `session_configured`，热重载当下无事件）；EffortPicker 显示值跟随
  capability 的 `effective`（当前模型生效档）而非 `requested`（线程槽
  原始偏好）—— 从支持 max 的模型切到 qwen 这类低上限模型不再顶
  `max`，下拉列表也不再出现不支持的档位（钳制是无损投影，偏好留在
  槽位，切回支持模型自动恢复）；钳制时 tooltip 说明
  「偏好 {requested} · 当前模型生效 {effective}」。
- **上游 xhigh 档修复（已推分支并升级 submodule）+ 桌面全链路接入**：
  qwen3.8 系显示 low/medium/high 而非真实档位 low/medium/xhigh 的根因
  是上游阶梯无 `xhigh` 档 + qwen 静态条目短路目录。已在上游 `zhuye-agent`
  建分支 `fix/effort-xhigh-ladder`（两个提交，已推送）：`637eb523` 协议 /
  LLM 枚举新增 `XHigh`（wire 词 `xhigh`，声明序 High < XHigh < Max）、
  `EFFORT_CAP_TABLE` 增 `("qwen3.8" → XHigh)` 排在泛 qwen 前、`ladder_cap`
  补 xhigh 词表、config/CLI 同步；`73f61e5c` 新增 `effort_menu_for_model`
  —— UI 菜单不再用线性阶梯合成（会凭空补厂商没声明的 `high`），改为
  models.dev 厂商词表逐词精确映射（去重/升序/丢弃 none 类词），未收录
  回落阶梯；钳制语义不变。桌面 submodule 已指向分支尖端，Rust
  `parse_effort`/`get_effort`/`effort_name` 与前端 `ALL_EFFORTS` /
  `/effort` 校验 / ModelsBinding 提示全部纳入 xhigh，
  `zhuye_effort_capability` 的 `supported` 改用菜单函数 —— qwen3.8 思考
  档下拉 = 厂商声明 `[low, medium, xhigh]`，与设置页获取的完全一致。
  ⚠️ gitlink 钉在未合入 develop 的分支尖端 commit（`.gitmodules` 仍跟踪
  develop 未改），合入 develop 前**勿跑** `git submodule update --remote`
  （会重置回 develop 顶点、静默丢掉 xhigh 修复）；合入后正常跟随。
- **会话活动流折叠（Codex/ZCode 式活动组）**：思考块不再打断工具调用
  段 —— 「思考 → 执行 → 思考 → 执行」混合段聚合为一个活动组，默认
  整体折叠为一行摘要（执行 N 命令 / 思考 M 次，运行中转琥珀色前缀），
  点组头展开逐条活动（组内竖线 + 紧凑状态行），组内单行（工具格/
  思考块）仍可各自展开看详情；纯工具段保持原 ToolGroup 聚合、思考-only
  段保持独立思考折叠块，会话默认只露 LLM 真实输出。新增
  `ActivityGroup` slot（contracts/messageList）+ 4 条 i18n key；
  MessageList 补思考/工具混合聚合与思考-only 两例行为锁定测试。
- **`/plan <任务>` 直进计划模式，免「进入计划模式?」审批框**：斜杠
  分发改走 `Op::SetPermissionMode(Plan)`（引擎直接翻转模式并作废在途
  plan 审批，前端经 `permission_mode_changed` 回流），剩余文本作为
  首条消息正常提交 —— 模型在 Plan 模式约束下规划执行，不再先弹
  EnterPlanMode 审批（引擎对 `Op::EnterPlanMode` 无条件派发
  PlanRequest，与「默认直接进入」的预期相悖）。纯 `/plan` 只切模式
  不发消息。权限 pill 新增 `data-mode` 态：plan 模式下高亮 accent 色，
  「当前在计划模式」一眼可辨。fakeBackend 的 `zhuye_set_permission_mode`
  同步补发模式变更事件（与真后端语义对齐）。
- **会话头（WorkHead）去重：窗口级切换收敛回标题条 + 死按钮清理**：
  终端/右栏/主题/设置四个按钮接的是 v2 遗留 `shellState`（全仓库仅剩
  ChatBinding 一个消费方），与标题条的 `shellUi` 状态分裂——主题按钮
  甚至误接成右栏开关（`toggleRight`）、设置跳已下线的 `/settings`
  旧路由、右栏状态无消费者、"..." 菜单含纯占位死项、ViewRing 旁的
  "..." 无 onClick。四钮移除，会话头只留会话级动作（fork + 更多菜单
  ：导出 Markdown / 分叉 / 设置…，设置改接 `shellUi.setSettingsOpen`
  设置弹窗）；`ChatViewProps` 同步摘除 `rightOpen`/`onToggleTerminal`/
  `onToggleRight`/`onToggleTheme`；孤儿 i18n key `head.rightPanel`/
  `head.theme` 清理。
- **菜单二级面板右侧飞出（提示词预设 / 技能 / 插件）**：`PromptPicker`
  组项与 `ComposerPlusMenu` 技能/插件的二级列表不再在同级列表内缩进
  展开，改为贴父项右缘的飞出面板（底边对齐父项向上生长，零间隙保
  hover 桥，超高自身滚动）；PromptPicker 一级菜单解除 max-height 裁剪
  （飞出面板需要 overflow 可见上下文），组行 hover 离开即收起。
- **build.sh 新增 `--sync-app` + 全量构建嵌前端保鲜守卫**：前端资产由
  `generate_context!` 编译期嵌进二进制（.app Resources 无前端文件），
  而 tauri-build（≤2.7.x）不监听 dist 变化——完整构建也可能嵌旧前端
  （实测踩过：vite 重建 dist 后 .app 内嵌的还是旧 index 哈希）。
  `--sync-app`（macOS）：dist → 增量重编应用壳（依赖全缓存）→ 新二进制
  换入现有 .app → ad-hoc + entitlements 重签，前端改完免重跑打包器；
  cargo 命令带 `--features tauri/custom-protocol` 与 CLI 同口径（v2 的
  dev 判定是 tauri-macros 编译期常量，缺了它 `generate_context!` 不嵌
  dist、运行时指向 devUrl）；全量路径同样加 `refresh_embed_if_stale`
  守卫（dist 比二进制新即 touch `src-tauri/src/lib.rs` 触发嵌前端
  crate 重编）。
- **侧栏子会话区三处改进**：① 会话行间距加大（行高 29→32px，子会话
  行 30px、块内间隙加宽）；② 有子代理会话的父会话行标题前新增折叠
  chevron（展开/收起整块子会话行，默认展开；与「显示全部 N 个」的
  部分展开语义独立）；③ 子代理会话行可点开 —— 主区挂**只读查看器**
  （`/chat/<父id>?sub=<子id>`，纯 replay 落盘记录构建 turns，不 bind
  子线程（引擎宿主拒绝）、不动主 store（父会话在飞事件不污染查看器），
  composer 不渲染防误发；顶栏「返回主会话」退出）。
- **/plan 提示词预设联动计划模式**：选中 `/plan` 预设即下发
  `Op::SetPermissionMode(Plan)`（选中的新会话在 bind → replay 为空时
  由 `syncPlanPresetPermissionMode` 校准，首页预选的场景也覆盖）——
  引擎在 Plan 模式下跳过 `EnterPlanMode` 审批派发，不再弹「进入计划
  模式？」确认框；有历史的老会话尊重已持久化的权限模式不被覆盖。
- **计划审批弹窗卡死修复（僵尸 plan gate）**：引擎上游 `Op::PlanApproval`
  只摘 waiter 不清挂起注册表，已确认/已拒绝的「进入计划模式?」弹窗会
  随会话换绑复活（`pending_gates` 快照重发），再点确认被引擎静默丢弃
  —— 桌面端三层修复：`zhuye_plan_approval` 受理决策时登记
  `resolved_plan_gates`、bind 返回前过滤；前端 `hydratePendingGates`
  对 Plan 模式会话兜底滤除 plan_request；`approvePlan` 命令失败改为
  toast 告知 + 照常关弹窗（不再吊死）。引擎侧补 `pending_resolve` /
  `InteractionResolved` 的根治在上游跟进。
- **模型上下文窗口保存失败修复**：引擎 `ContextWindowsSection` 的
  Serialize 是 derive 的，任何一次保存都会把 `[context_windows]` 重
  序列化为嵌套 `[context_windows.entries]` —— 前端 TOML 手术层只认
  扁平表头，导致保存后读回空、再次写入另起一张表被引擎 Nested 分支
  静默丢弃（qwen 系 500k 设不进去的根因）。`readContextWindows` /
  `setGroupContextWindow` 双形态兼容（嵌套优先，与引擎 Either 实读值
  对齐），顺带修掉删除末键时误删下一表头的越界问题。
- **缓存命中率口径修正（1052% → 真实值）+ 回合累计事件不再双计**：
  工作台「平均缓存命中率」显示 1052% 的根因在上游引擎 —— Anthropic
  线缆的 `usage.input_tokens` **不含** cache_read / cache_creation 两段，
  而引擎契约要求「缓存分段是 input 的子集」；适配层原样透传导致
  `cached > input`，引擎回合收尾再补发一条**回合累计** `token_count`
  （数字 = 本回合逐次调用的累计），桌面端把它与逐次调用一并累计，
  于是出现 > 100% 的荒谬值（真实案例：41486 / 3942 = 1052%）。
  修复分两层：**上游**（zhuye-agent `develop`，submodule 指针
  `bfa28695 → 70291c4e`）—— Anthropic 适配器上报前把两个缓存分段折入
  `input_tokens`（`TokenUsage::fold_cache_segments`），读取历史 rollout
  时按「缓存分段之和 > input」这一特征幂等修复旧口径记录，
  `SessionStats::cache_hit_rate()` 钳到 `[0, 1]`；同时给
  `TokenCountEvent` 增加 `turn_total` 标记回合累计（additive，逐次
  调用的 wire 逐字节不变）。**桌面端** —— reducer 只累计逐次调用的
  事件（`sessionTotal` / `sessionCost` 此前实为 2 倍），回合累计不再
  覆盖「最后一次调用」快照（上下文占比因此失真），另存
  `tokens.turn` 供**本回合**口径使用；工作台与检查器的命中率改显
  「本回合缓存命中率」（`usage.turnCacheHitRate`），用量面板的
  「缓存命中率」仍是**会话级**口径（后端 `zhuye_session_stats`）——
  两个口径各标各的，一律钳到 `[0, 100%]`；检查器 Token 构成条四段
  改互斥（未缓存提示词 = `input − 缓存命中 − 缓存写入`，此前把
  `input` 与缓存分段直接相加属重复计入）。
  连带修正（上游）：Anthropic 的新鲜输入此前被按缓存价计费
  （`pricing::price` 的 `non_cached` 饱和到 0）、`total_tokens` 漏掉
  缓存段导致上下文占用与配额低报、压缩触发判据只看 fresh delta 而
  几乎永不触发。

- **新会话延迟落盘 + 侧栏「工作区 / 会话」分区重构 + 输入框移除拉取
  模型 + 思考强度文案统一中文**：① 新建会话不再预分配 session id /
  预插侧栏缓存（`ShellBinding.handleNewChat` 只导航 `/chat` 首页，
  `WorktreePanel` 开会话同改造）—— 会话在首条消息发出时经
  `useEnsureSession` 创建落盘，侧栏届时随列表刷新出现带真标题的
  条目，不再先闪 8 位 ID 空壳；侧栏列表同时过滤无消息的空会话
  （历史遗留壳不再显示）。② 侧栏分区重构：「工作区」区头下挂目录
  分组（组下列各工作区会话），「会话」区头下为全部会话平铺
  （最近活跃倒序）；同一会话渲染两份行 —— testid 命名空间区分
  （平铺区持权威 `harness-session-*`，分组副本 `harness-ws-*`），
  ⋯ 菜单与行内重命名框只挂被操作的副本（`menuScope` / `renameScope`）。
  ③ 占位工作区（cwd 解析失败的 `.`）不再裸显：归组时并入「未归属」，
  hero 与工作区胶囊显示「默认」；后端启动 workspace 回退 `.` →
  `$HOME`（`state/agent.rs`，与 `restore_last_used` 同口径）。
  ④ 输入框 ModelPicker 移除「拉取模型列表」三件套（自动拉取 effect /
  刷新按钮 / 接口模型 optgroup），能力保留在 设置 → 模型组。
  ⑤ 思考强度档位文案统一中文：新增 `effortLabel` helper
  （`composer.effort.*` 键 + 厂商扩展档 xhigh→极高 / minimal→极低 /
  none→不思考），设置页「默认思考强度」下拉、Models 页分段控件与
  「实际生效」提示、模型徽标（models.dev `effort_levels`，qwen 显示
  低/中/极高）全部本地化。
- **提示词预设两级化：一级工具名、二级模型变体 + 智能识别按模型命中**：
  输入卡底栏提示词预设 pill 从平铺厂商层升级为两级菜单 —— 一级工具
  （Claude Code / Codex / Kimi / Qwen / Gemini CLI / DeepSeek / GLM /
  Grok / MiniMax），二级模型变体（如 Claude Code 13 个模型档、Codex
  8 个模型/人格档），单变体工具为一级叶项；「智能匹配模型」在两级
  目录中按当前模型 spec 匹配（精确型号 > 最长家族前缀），命中即选用
  对应变体，无匹配回落默认并在 tooltip 说明原因。变体文案来自
  `asgeirtj/system_prompts_leaks`（独立固定 revision `0aa4be30`），
  英文策展（剥离工具 schema / 会话残留 / 产品专属段），共 26 份内嵌
  于 submodule `zhuye-prompt/prompts/tools/`；`PromptSelection` 线
  格式不变，`prompt_list` 事件新增 `groups`（additive，旧引擎平铺
  回退）。前端 `PromptPicker` 改自定义弹层（`ComposerPlusMenu` 同款
  交互），旧会话已存选择按 profile id 原样兼容。
- **build.sh 新增 `--frontend-only`：只构建前端不编译 Rust**：只跑
  `pnpm build` 产出 dist/ 即结束——跳过 Rust 编译、打包与签名
  （cargo/rustc 缺失不阻断，打包相关参数不生效仅 WARN，与
  `--no-frontend` 互斥），改 ts/tsx 后快速验证前端显示不再等全量编译。
- **输入卡底栏三处形态修正 + 工作台目标段按需显示**：① 工作台右侧
  面板「目标」段改为仅在 goal 模式（激活或有快照）显示 —— 面板信息
  按需出现，空闲态不再常驻 /goal 引导空段（折叠窄条的目标小图标同步
  条件化）；② 输入卡语音输入按钮移除（Web Speech 识别尚未接入，
  `useDictation` 切片与路由页保留待回归）；③ 上下文用量环改为常驻
  （无 token 上报时空环，上报后按比例填充；百分比与输入/输出/缓存
  细分收进 tooltip，≥80% 转 warning）；④ 底栏新增发送锁定按钮
  （`sendOnEnter` 偏好，锁定时 Enter 只换行、⌘/Ctrl+Enter 发送，
  防没打完字误触发出；锁定态高亮，紧邻发送键）。
- **submodule 跟随 develop：v1.x 可靠性与治理能力批次（`467607c` →- **输入卡重排为三层布局（顶栏上下文 + 权限/思考深度收进卡内）**：
  输入卡改为双层嵌套 —— 外层 surface 承载顶栏胶囊行（工作区下拉 /
  git 分支下拉 / 添加工作区，右簇为运行位置与 worktree 隔离开关），
  内卡承载输入区 + 底部工具栏；原输入卡下方的上下文条
  （`ComposerContextBar`）与控制行（`ComposerControls`）移除收编。
  底栏左侧为「+」菜单（收编斜杠命令与 @ 文件引用显式入口，新增
  空会话态提示词预设子菜单）+ 工作模式下拉（计划/询问/默认 +
  审批策略四档分区单选；完全访问档触发器转警示色，切入弹确认）；
  底栏右侧为用量圈 + 模型选择器 + 思考深度 pill（档位中文化）+
  麦克风 + 发送。placeholder 三态（新会话引导 / 追问 / 排队）。
- **分支切换与 worktree 会话隔离（新命令 ×2 + 草稿意图链路）**：
  新增 `zhuye_git_branches` / `zhuye_git_checkout`（实现下沉
  `app-core::git_branch`，分支名校验防选项注入；脏树走「提交后重试」
  —— stage → checkpoint commit → checkout 重试）。worktree 隔离：
  顶栏开关只登记草稿意图（`agentStore.worktreeIntent`，换会话/重置
  即清空），勾选后分支胶囊原位替换为「起点分支选择器」（当前 HEAD
  或本地分支）；建树发生在发送瞬间（`zhuye_create_worktree` →
  `zhuye_set_workspace` → 首条提交携带 worktree 路径，与 Git 页
  「在此开会话」同链路），意图一次性消费；斜杠命令首发被拦截；
  非仓库不渲染开关，已在隔离 worktree 时转只读指示态。
- **submodule 跟随 develop：v1.x 可靠性与治理能力批次（`467607c` →
  `5fd69a08`）**：跟踪分支自本轮起 main→develop（`.gitmodules` 同步
  改写）。上游 feat/zcode-gap-v1x 合入 9 提交 —— 流锚点恢复（SSE 中断
  从安全锚点重开流、丢弃尾部留痕不回放）、Prompt Snapshot（跨重启保
  已发送前缀字节，prompt cache 不因重渲染全量失效）、输入守恒 ledger
  （turn 终态显式落盘，崩溃窗口永不静默重放）、rapid-refill 熔断器、
  prompt cache 保温调度器（`[cache_warming]` 默认关闭）、工具结果预算
  （`[tool_results]`，超限落盘 artifacts）、tool-defer 按需加载等。
  协议面 `EventMsg` 54→59 变体（`cache_warming` + `stream_recovery`
  四变体，引擎主动推的诊断事件）+ `MAX_STEER_INPUT_BYTES` 常量；Op
  27 变体零变化。桌面接线：TS 协议镜像与契约样本各 +5（三方奇偶门禁
  59=59=59 过）；消息流对 `stream_recovery_started` 发「流式输出中断，
  正在自动恢复」toast（半成品输出被清空后的显性反馈），其余四事件
  no-op 保穷尽；config / Builder 变更全部 serde(default) 增量，零适配
  （`cargo check` + `cargo test` + `pnpm typecheck` + `pnpm test`
  全绿）。详见能力矩阵 §3.41 与协议桥 §3.14。

## 0.0.7 — 2026-11-22

- **目标面板改纯只读投影（对标 ZCode ConversationStatusPanel）**：右上角
  「目标」胶囊体不再提供设目标表单（原 textarea + token 预算输入 + 启动
  按钮全部移除）—— 目标的唯一输入路径是 composer 的 `/goal` 斜杠命令，
  面板空态只留「入口说明 + 一键填入 /goal 到输入框」引导（沿用
  `emitComposerPrefill`）。活跃态维持只读展示（目标 / 状态徽标 / 轮次 /
  token / 最近三轮校验结论）+ 刷新 + 退出。引擎协议目前只有
  `Enter/ExitGoalMode`（状态机含 `paused` 但无 pause/resume Op），
  暂停/恢复按钮待上游补协议后接入。顺带清理
  `corner.goal.setIdle/placeholder/budget/enter` 四个死 i18n 键。
- **首页空态徽记升级为「焰羽生花」v5 动效版（柔和档）**：ChatHero 的白脸
  像素吉祥物与轮廓水印换为 `ZhuyeEmblem`（造型数据拆分至
  `emblemArtwork.ts`）—— 移植设计稿 `zhunye_pixel_animated_v5.html` 的
  纯 Canvas 动态徽记（1024 世界坐标缩放渲染：金弧 + 四条凤凰形尾羽 +
  焰羽雄鸡含冠/眼/喙 + 双色花瓣萼片，按 8 组语义分组），四层 640×640
  画布（本体逐帧分组微动效合成：光环呼吸/焰羽轻摆/鸡首轻点/花瓣微开合/
  焰心流焰 + embers 层星光/弧环高光/带尾迹火星/花芯热尘；soft·bloom
  双层辉光 CSS 呼吸），动效幅度固定柔和档（三档 柔和 .45/灵动 1/炽烈
  1.65 中取 .45），40FPS 上限降功耗、页面隐藏即暂停，320px 展示在
  2x 屏 1:1 逐像素。遵循 `prefers-reduced-motion`（静止一帧），jsdom
  无 2d 上下文时跳过绘制不阻塞测试。英雄态判定同步放宽：无会话
  （首页）**或已加载的空会话**（工作区新建 / 刚创建未发言）均显示徽记
  问候 + 居中 Composer（`ChatBinding::hero`，空会话「没有消息」横幅
  让位，首条消息发出后落回常规布局）。纯前端视觉变更，无协议接线。
- **会话创建时的提示词预设选择入口（零协议接线）**：接通引擎既有
  `PromptSelection`（跟随默认 / Auto 智能匹配 / Manual 指定方案）的会话
  创建入口 —— composer 控制行在空会话态（turns 为空）新增「提示词」
  下拉（跟随默认 / 智能匹配模型 / `prompt_list` 回流的可用层：内置
  厂商层 + 用户 `~/.zhuye/prompts/*.md` 层），会话开始后入口消失：
  系统提示词恒定是供应商 prompt cache 命中的前提，UI 层面锁定会话中
  变更。选择存 per-session localStorage（`'new'` 预创建键，会话 id 落定
  后转正 —— 顺带修复既有问题：首页选择的审批策略在首条提交时丢失）；
  bind 会话时 `syncSessionPromptSelection` 恢复该会话自己的选择（无记录
  恢复跟随默认，避免跨会话串味；已跟随默认则跳过不写冗余 rollout）。
  Auto 语义如实展示引擎 `fallback_reason`（当前内置方案均 unverified，
  Auto 等效跟随默认 + 原因说明）。纯前端接线：复用既有
  `Op::PromptCommand` / `prompt_list` / `prompt_switched` 通道，无新增
  命令、无线格式变更。
- **子代理会话树形展示（侧栏父会话下缩进，minimax code 形态）**：上游
  submodule c0c41d94/c34c5a1f 落地子代理 JSONL 落盘 —— 子线程 rollout 从
  内存态改为持久化到 `sessions/` 树，`SessionMeta.parent_session_id` 记录
  血缘、workspace 继承主会话。桌面端 `groupSessionsByWorkspace` 把带
  `parent_session_id` 的会话挂到父会话 `children`（顶层只留主会话），
  侧栏在父会话行下缩进渲染子会话（样式与主会话一致），超过 3 个默认
  折叠为「显示全部 N 个」（展开态为 binding 持有的本地 UI 态，渲染层
  无 hook）。孤儿子会话（父已删/归档）按顶层处理不静默丢。
- **启动恢复上次工作区**：修复 Finder/Dock 启动时进程 cwd 为 `/` 成为
  默认工作区 —— 首页新会话归属无意义根目录，叠加用户此前隐藏 `/` 项目
  后表现为新会话在侧栏彻底消失。setup 首行恢复 `workspaces.json` 里
  最近使用的非隐藏项目（无历史/全隐藏时退回 `$HOME`）。
- **模型上下文窗口与默认思考强度可配置**：接通引擎既有但桌面未接的两条
  配置链 —— ①分组编辑器新增「上下文窗口 (tokens)」字段（写
  `[context_windows]` 表，键=组默认模型名，与引擎归一化/前缀匹配同口径），
  本地扩窗模型（如 1M）不再吃内置回退表；②模型设置分区新增「默认思考强度」
  下拉（写 `[model].reasoning_effort`，未设置/low/medium/high/max/ultra），
  thread_factory 补 `with_initial_effort` 接线（此前桌面会话初始恒 low，
  配置死信）+ `with_context_window_overrides` 装配（此前覆盖表恒空，
  SessionConfigured 窗口分母错误）；composer 订阅 `config_reloaded`
  重读档位。实测：qwen3.8-27b 配 1M 后容量卡分母 1,000,000、新会话
  初始 medium。
- **引擎三支柱升级（上游 submodule fe87e8e9，对标 ZCode 可靠性形态）**：
  gate 真相上收引擎（挂起交互注册表 + `AgentThread::pending_interactions()`
  查询 + `interaction_resolved` 了结广播 + rollout 审计落盘；webview reload /
  换绑后审批 UI 从引擎快照重建，不再依赖前端内存投影）、事件序号（`Event.seq`
  会话扇出单调赋号，前端缺口检测 + 转发器 `zhuye_event_gap` 合成通知双保险，
  触发重放收敛）、上下文构成（`context_composition` 六类估算分解 —— 系统提示
  词/记忆/技能/工具 schema/外部工具/消息，工作台容量卡新增构成条形）。
  `zhuye_bind_session` 返回由单一 mode 字符串扩展为
  `{permission_mode, pending_gates}`（有意协议变更，线格式见
  `docs/protocol-bridge.md` §2）。上游四提交：
  `feat(protocol)` Event.seq+新变体 / `feat(tools)` 挂起交互注册表 /
  `feat(core)` 查询面+序号+计量 / `feat(protocol)` payload 原始载荷。
- **设置页重建为全屏两栏布局 + 14 分区**：设置从 harness 弹窗改为全屏
  覆盖层（268px 分组导航 + 圆角内容面板 + 896px 内容列，窄窗口收 68px
  图标栏），分区按「基础设置 / Agent 能力 / 数据与统计」三组组织：常规 /
  外观 / 模型设置 / 远程设备 / 个性化 / 行为与工具 / 记忆 / 子智能体 /
  插件 / MCP 服务器 / 技能 / 钩子 / 使用统计 / 高级。路由页内容
  （远程 / 记忆 / 子智能体 / 插件 / MCP / 技能 / 钩子 / 用量）经
  `SettingsSlots` 嵌入对应分区（PageShell 壳自动折叠），权限内容并入
  「行为与工具」，语言选择与通知移入「常规」，结构化 TOML 表单与原始
  编辑器、配置健康 / 注入防护 / 安全扫描 / 更新检查收进「高级」。
  **新增「个性化」分区**（用户级自定义指令）与两条命令
  `zhuye_get_user_instructions` / `zhuye_save_user_instructions`
  （读写 `<数据目录>/AGENTS.md`，与会话首轮注入同源，保存即对后续所有
  会话生效），payload 契约样本与 fakeBackend 替身同步。⌘K 分区搜索弹层。
- **会话区右上角浮动状态面板**：任务 / 目标从 composer 上方 chips 行
  迁出，与「计划」合并为浮动状态面板（目标 / 计划 / 进程 三节，
  mini 胶囊 ↔ 320px 展开卡两态，容器查询 ≥1280px 自动展开，可手动
  收起）；「计划」行点击直接打开右侧检查器的计划页签
  （`shellUi.inspectorTab` 新增编程切换入口）；设目标表单保留在面板
  目标节（空闲可用）。composer 上方 chips 行只留子代理 / 建议 / 排队。
- **输入框对齐**：输入卡改为抬升实心底 + 半像素发丝边 + 16px 圆角，
  悬停 / 聚焦边框提亮；工具行基线对齐（左「+」/ 命令 / @，右上下文环 /
  模型 / 语音 / 圆形发送），宽度上限对齐内容列（896px）。
- **右侧检查器计划面板对齐**：页签头改 48px 高左对齐页签 + 底部发丝边；
  计划正文改文档流排版（去盒装框与高度裁剪，宽 dock 限宽居中），
  接近右侧 plan 详情面板的阅读形态。

- **品牌名彻底清理 + 导入源收敛**：全仓（前端 / Rust / 文档 / 测试 / 注释 /
  i18n 键 / testid）移除参考产品品牌字样——`shell/zcode/` 目录更名为
  `shell/session/`（`ZDock` → `SessionDock`、`ZRail` → `ViewRail`、
  `zcode.module.css` → `session.module.css`），i18n 命名空间键 `zcode.*`
  去前缀（rail / dock / traj / approval…），testid `zcode-*` →
  `session-*`；会话导入命令面只保留 `claude_code` / `codex` 两种来源
  （`zhuye_import_discover/sessions` 对其余 kind fail-fast，协议文档与
  能力覆盖矩阵同步），对应导入选项与文案一并移除。

- **上游 0.1.16 门控型 bundled 插件接线**：submodule 升到 `8da90e56`
  （门控基建 + `zhuye-kms` 归位 integrations）。引擎侧新增
  `[plugins].disabled_plugins` 显式禁用表与统一判定
  （`bundled_plugin_enabled`：显式禁用 > 显式启用 > 默认开关；默认开
  web-search / notebook，默认关 verify-hooks / lsp / goal-queue）。桌面端
  按三条装配路径同源接线：启动注册内置工具走
  `register_builtin_tools_with_gates`（关闭的工具不进注册表）；
  `zhuye_toggle_plugin` 语义对齐 CLI（bundled 插件停用写禁用表、启用清
  禁用表，否则默认开插件停用是 no-op），保存后
  `apply_bundled_tool_gates` 即时差量同步共享工具表（web_search /
  notebook_edit register/unregister，无需重启）；verify-hooks 插件启用 =
  线程构造时注入 verification / test_runner 内置 hook；LSP 手动开启在
  `[plugins].disabled_plugins` 含 lsp 时显性报错。设置页插件编辑器补
  `disabled_plugins` 按行编辑。

- **模型组设置页改版为主从布局（模型设置页改版）**：旧的「状态横幅 +
  默认组卡片平铺 + 大表单」单列堆叠换成 页头（内联就绪状态点 + 添加按钮）→
  左列组列表（展示名首字头像 + 线格式 / 凭据数元信息 + **凭据池健康点**
  （绿 = 全可用 / 橙 = 有冷却，数据来自 `zhuye_credential_pool_status`），
  选中即进入右侧详情）+ 全局开关（额度耗尽自动切换 / 自动压缩翻新为
  switch）→ 右列详情面板（详情头带「设为默认」开关写 `[active].group` 与
  删除；连接配置（线格式 / Base URL / API Key）→ 模型列表（自动拉取清单
  渲染成行式能力徽标：上下文窗口 / 输出上限 / 视觉 / 思考，点选即设为组
  默认模型）→ 折叠「高级参数」与「组内凭据」）。数据模型与 TOML 手术层
  零改动，保存即落盘语义、组内凭据池与自动拉模型行为全部保留；组件拆为
  `GroupNav` / `GroupDetail` / `GroupModelList` / `GroupAdvancedFields`
  （替换旧 `GroupForm` / `GroupList`）。顺带修正
  `CredentialPoolStatus` 前端类型与后端出线不一致的问题（`provider` →
  `group` + `endpoint`，此前 Inspector 凭据池面板因此显示 undefined）。

- **移除「提供商方案」，配置面只保留模型组**：模型接入从「内置端口 + 编码
  套餐」两层收敛为**模型组唯一**一层。引擎侧（`zhuye-agent` 子模块）先把
  配置模型改成 `[[model_group]]`（组 id 即模型 spec 前缀与 registry 池名），
  `[active].provider` 改名 `[active].group`，并内置 **v1→v2 迁移**：旧的
  `[anthropic]` / `[openai]` / `[ollama]` 固定段读入即就地转成等价模型组
  （组 id = 段名，api_key / base_url / model / credentials 原样下沉），
  已有同 id 的组不被覆盖，迁移幂等，写回只输出新格式 —— 老用户无感升级。
  桌面端随之删掉「提供商」设置分区与「编码套餐」子面板（多 key / 配额
  下沉到模型组内的凭据），设置导航收敛为「模型组 / 权限 / 显示 / 通知 /
  高级」五档；`zhuye_set_model` 入参由 `provider` 改名为 `group`；凭证池
  健康度改为遍历模型组（顺带修好旧实现漏掉自定义组的问题）。协议层事件
  字段（如 `TokenCountEvent.provider`）保持不变，IPC 向后兼容。

- **会话流默认折叠工具调用与思考（工具折叠聚合改版）**：连续的工具调用
  聚合成一行摘要（`ToolGroup`：写明用到的工具 + 次数），展开后逐条列出；
  思考块（含模型把推理混进正文的 `<think>` 段）默认收起 —— 会话里默认只看
  到模型的真实输出，工具的参数与输出留在折叠层内（含 diff 的工具组仍默认
  展开，改动内容不被藏起来）。

- **计划正文改为 markdown 渲染，不再倾泻原文**：计划正文（`plan_ready` /
  `plan_draft_updated` 的 markdown 字段）此前以 `<pre>` 原文出现在右 dock
  Inspector「计划」tab、计划审批弹窗与 `/plan` 页；现在统一用共享
  `Markdown` 组件渲染成结构化文档（标题、列表、代码块、表格），会话里计划
  类工具（`exit_plan_mode` / `plan_write`）的参数也折叠成一句提示，不再
  把整篇计划塞进消息流。

- **主工作区聊天栏改版（聊天栏改版）**：输入卡片底栏左侧是
  一个「+」入口菜单（添加文件或图片 / 技能 / 插件 / 压缩 / 目标 / 计划，
  技能与插件是二级子菜单），右侧是模型选择器、语音输入与圆形发送按钮；
  模型选择器从卡片外的控制条移进卡片底栏（仍走 `zhuye_set_model`），
  压缩等会话命令改走 slash 管线（不再把 `/compact` 当普通文本发给模型）。
  卡片下方一行给出「工作区 / 运行位置（本地或远端主机）/ git 分支」，再
  下方是思考深度 / 审批策略 / 权限三段控制行。

- 会话按工作区折叠展示，操作菜单锚定会话行，重命名改为行内编辑；上下文用量改为圆形进度，主题按钮每次切换实际深浅，跟随系统时会同步更新会话区底色。修复浏览器页面 CDP 地址、帧确认和鼠标键盘输入；重新打开面板可恢复最近画面和设备尺寸，修复设备尺寸在连接断开后失效。在用量概览展示缓存命中率。

- **修复 v3 harness 换装引入的五处界面回归**：桌面端整体切换 harness 全新
  设计（v3）后暴露的问题，逐条定位根因并修复 ——
  ① **设置弹窗内容不可见**：`.modal` 仍是「200px 侧栏 + 内容」双列栅格，而
  弹窗只渲染 `.ms-main`（无 `.ms-side`）→ 内容落进 200px 窄列，内层设置页
  侧栏吃光宽度，**提供商 / 模型组 / 权限等分区全部塌成 0 宽**。改为单列
  栅格（内容组件自带分区导航），并给承载设置的 body 去掉自身滚动。
  ② **亮/暗主题切换不作用于会话区**：body 背景色以行内样式写入且只在启动时
  算一次，主题切换后冻结 → 会话区（自身无背景）透出旧底色，亮色模式下变成
  深底深字。主题切换后按新 token 重放一次偏好，重算 body 底色。
  ③ **右 dock 无法拖拽**：v3 整块删掉了宽度拖拽实现。新增左缘分隔条
  （pointer 拖拽 + 键盘 ←/→，宽度钳制并持久化到 `zhuye-harness-ui`），
  宽度经 CSS 变量 `--dock-user-width` 投影，未拖过时各档位仍用默认宽度。
  ④ **右 dock 浏览器不可用**：面板此前只有 screencast 只读画面，后端从不
  发 `Input.dispatchMouseEvent` / `dispatchKeyEvent` —— 只能看不能点。新增
  `zhuye_browser_input` 命令把面板的鼠标 / 滚轮 / 键盘注入页面（坐标送
  归一化值，后端按页面 CSS 视口换算），输入与帧流共用同一条 page 级连接；
  右 dock 的浏览器成为真可交互浏览器。
  ⑤ **子代理 / 目标 / 任务列表飘在整个窗口右上角**：原为 window 级 fixed
  浮层（所有路由都飘着），且与 composer 上方 chips 行重复。四块内容并入
  **会话区** chips 行（任务 / 目标 / 子代理 / 建议），删掉全局角标栈。
- **视觉回归门禁修复**：视觉构建此前**没引 `harness.css`** —— 基线拍到的是
  没有任何壳层布局样式的页面；主题注入又跨用例泄漏 `localStorage`，导致
  **暗色基线里是亮底、亮色基线里是暗底**（基线与文件名相反）。两处都已修
  （构建入口补引 `harness.css`；主题改为页面脚本之前注入 + 固定
  `colorScheme`），并加一条守卫断言防止 `harness.css` 再次被静默丢掉。
  另补上**交互面（弹窗）**的基线：路由矩阵只覆盖「一页一面」，设置弹窗对
  视觉门禁完全隐形 —— 它整页空白（内容被压进 200px 窄列）时，路由基线张张
  正常、毫无信号。现在 `SURFACES` 表登记弹窗面，基线集合完整性口径改为
  「路由矩阵 + 交互面」× 双主题恰好相等。
- **视觉的像素判定暂关**（`visual/visual.spec.ts` 的 `VISUAL_DIFF_DETECTION
  = false`）：v3 harness 界面处于高频改版期，逐像素基线每次改动都要三平台
  重生成（churn 大于收益），平台字体差异还会反复假红。现行行为改为
  **只出图、不判定** —— 截图写 `.test-results/visual-current/` 供人工翻看，
  基线保持原样、绝不被悄悄覆盖，缺基线/陈旧基线也不再点名失败。判定代码
  整段保留未删未改，界面稳定后把开关改回 `true` 即恢复。
- **全仓统一命名到 zhuye**：仓库内部命名（Cargo crate 名 / 命令面 / 事件通道
  / localStorage 键 / Tauri identifier）统一切到 `zhuye`。上游 crate 即
  `zhuye-*`，桌面侧旧别名层已删除；`~/.zhuye` 数据目录下的偏好键统一为
  `zhuye.*` 前缀。对外 Tauri identifier 为 `com.asketisch.zhuyedesktop`。
- **右上角交互栈**：主窗口右上角新增常驻可折叠的「任务清单 / 目标 / 子代理
  / 建议」四组件（事件驱动实时刷新）：清单逐条显示 TodoWrite 进度；目标可
  内联进入/退出/刷新快照（含逐轮 verdict）；子代理可刷新状态、逐 child 中断、
  跳检查器；建议点击预填 composer 草稿。与检查器 TodoPanel 同源（`store.todos`）。
- **Worktree 完整管理**：git worktree 原语（列表/创建/删除/清理判脏）下沉
  `app-core::worktree`，命令层新增 `zhuye_create_worktree` / `zhuye_remove_worktree`
  / `zhuye_prune_worktrees`。Git 视图 WorktreePanel 升级为可操作面板：内联新建
  （同名新分支或指定已有分支）、一键「在此开会话」（切 workspace → 建会话 →
  导航）、脏树 confirmDialog 后 force 删除；保留「改动滞留」告警。
- **AGENTS.md 注入不再静默截断**：桌面自有 `AgentsMdHook` 缺省**完整注入**
  `<data_dir>/AGENTS.md` + `<workspace>/AGENTS.md`（合并顺序不变）。需要限
  制上下文占用时可在 `~/.zhuye/desktop.json` 设 `agents_md_max_bytes`，超限
  按字符边界截断（不切碎 UTF-8）并附可见提示 + `tracing::warn`。
- **harness 全新界面（v3 重设计）**：桌面端 UI 整体切换到「harness」设计稿
  （黑白单色主色 + 发丝线层次，语义色可经 ⌘⇧M 一键中和为灰阶；亮/暗主题
  保留）。壳层重构：标题条（任务中心角标 / 终端 / dock / 命令面板 / 单色 /
  主题）、侧栏（新会话 / 终端 / 插件 / 子代理 / 自动化任务 / 更多 + 会话
  待办旗标与运行计时）、右 dock 五档（检查器 / 浏览器 / 文件 / 子代理 /
  用量，⌘⇧B/E/S/C 直达）、底部真 PTY 终端面板（⌘`，Windows 下接
  PowerShell）、任务中心（⌘⇧R，跨会话待批准 / 待回答 / 未读产出汇总）。
  新增 shellUi store（窗口摆法持久化）、session badges / unread 投影、
  harness 快捷键组。旧路由页面全部保留（侧栏「更多」菜单可达），设置改为
  模态弹窗承载原 SettingsView。
- **浏览器面板升级为可导航 dock**：新增 `zhuye_browser_navigate /
  back / forward / reload / set_device` 五个 CDP 命令（短连接逐命令下发，
  `Page.navigate` 等待 loadEventFired ≤10s；URL 归一化补全 scheme；
  `set_device` 经 `Emulation.setDeviceMetricsOverride` 提供桌面 / 平板 /
  手机三档视口）。screencast 循环跟踪 `Page.frameNavigated`，面板 URL 栏
  与状态随之更新。dock 组件 `BrowserDock` 提供后退 / 前进 / 刷新 / URL
  输入 / 设备档 / 启停（`docs/protocol-bridge.md` 浏览器节已同步）。
- **终端 shell 选择（Windows）**：`zhuye_pty_start` 在 Windows 下优先
  PowerShell（探测 PATH 内 pwsh.exe → powershell.exe 兜底），macOS/Linux
  维持 `$SHELL`（默认 zsh）。
- **SSH 远程开发（会话层接缝）**：桌面端 SSH 到某台机器，agent 会话在远端
  跑 —— 远端执行 `zhuye serve`（stdio JSONL），桌面以 SSH 子进程为传输成为
  协议客户端。新增 host 注册表（`$ZHUYE_HOME/remote-hosts.json`，`/remote`
  页 CRUD + `zhuye --version` 连通性探测）与 8 个命令（`zhuye_remote_*`）；
  连接 = 握手（session_configured）→ bind 置前台插槽 → `zhuye_submit` /
  `zhuye_submit_op` 整条路由远端 stdin，事件经既有 session/background 通道
  回前端（审批弹窗零改动）；断开杀本地 serve 子进程（远端 rollout 已落盘）。
  传输复用 BatchMode/ConnectTimeout argv 模式（无新 SSH 库），二进制可经
  `ZHUYE_REMOTE_SSH_BIN` 覆盖（测试 stub 注入点）。
  **远端一键安装**：新增 `zhuye_remote_bootstrap` —— 经 ssh 送 POSIX sh
  脚本到远端执行（探测 OS/架构 → 解析上游 latest tag → 下载
  `zhuye-<版本>-<triple>.tar.gz`，curl/wget 自适应 → 装到 `~/.local/bin`
  免 sudo → 自验 `--version`），失败按退出码给可行动引导（OS/架构不支持、
  缺 curl、无法解析版本）。配套两处传输修正：serve/probe 一律改经
  `sh -lc`（登录 shell）执行 —— 非交互 ssh 命令的默认 PATH 不含
  `~/.local/bin`，登录 shell 才会带上；桌面端缺 ssh 二进制时按平台给
  安装引导（Windows OpenSSH 客户端是可选功能）。跨平台矩阵
  （macOS→Linux 主场景 / Windows→Linux 前置 / 其余未验证）与共同前置
  （known_hosts 首连、BatchMode 密钥）见 docs/plans/ssh-remote.md §1a。
  v1 有意边界：远端会话
  在 /remote 页管理（侧栏「远程」分组列后续）；文件/编辑器/git 面板对远程
  工作区有意降级；密码交互认证不支持（报错引导配 key）。
- **内置受控浏览器（F39）**：上游 submodule 新增 `zhuye-browser` crate +
  `plugins/browser` 插件 —— agent 经 MCP 工具控制本机 Chrome/Edge/Chromium
  （导航 / 可及性快照 / 点击 / 填写 / 按键 / 滚动 / 截图），CDP 仅 loopback
  + 单 target 强制校验、隔离 profile（`$ZHUYE_HOME/browser-profile`）、
  `@eN` 元素引用 + 快照绑定（旧 ref 显式失效防误点）。桌面端新增 `/browser`
  浏览器面板：CDP screencast 帧流只读渲染（`zhuye_browser_start/stop/
  status/env` 命令 + `zhuye_browser_frame` 事件），与插件控制通道共享
  同一发现契约；本机无浏览器或插件未装时双层优雅降级（Unavailable 文案 /
  面板空态引导）。submodule 指针升至上游 `feat/browser-plugin`（f064c1c），
  ModelInfo 适配上游 models.dev 新字段（supports_vision / max_output_tokens）。
- **应用自更新（OTA）**：设置页从「只检查不安装」升级为完整自更新回路 ——
  检查 → 下载（进度条，minisign 签名校验）→ 安装 → 重启引导，基于
  tauri-plugin-updater + tauri 核心 `request_restart`（Rust 侧驱动，不经
  插件 JS API）。新增命令 `zhuye_download_install_update` /
  `zhuye_relaunch_app` 与 `zhuye_update_progress` 事件；发布链产
  latest.json 更新清单（`scripts/gen-latest-json.sh`），minisign 密钥生成
  见 `scripts/gen-update-keys.sh`（私钥走 GitHub secrets，未配置时 release
  构建硬失败）。updater 插件只在生产 runtime 注册（其初始化硬要求
  `plugins.updater` 配置段，mock context 无此段）；设置页挂载即自动检查，
  原生菜单「Check for Updates…」事件接线到设置页（此前该事件无前端消费者）。
- **模型组（`[[provider_group]]`）**：模型配置从「anthropic / openai 两个内置
  端口」升级为「任意多个命名模型组」—— 每组自带线格式（openai / anthropic）
  + base_url + api_key，组 id 直接注册为引擎凭证池名，模型 spec 前缀 = 组 id
  （`<组id>/<模型>`）。引擎侧（submodule `main` tip `26e0d04` ∪ `feat/provider-group`，
  合并提交 `f5edab5`）：新 schema `provider_group.rs`、builder 组装配（非法/重复 id 与
  未知 endpoint warn 跳过）、`active_provider` 接受组 id、anthropic 端点补齐
  `list_models`（`model = "free"` 与 `zhuye models list` 对 anthropic 格式端点
  此前不可用）。桌面侧：设置页「Coding Plans」升级为「模型组」统一管理面
  （内置端口 plan 与自定义组平铺选默认；组保存后**自动拉取**组内模型清单，
  点选即设组默认模型；TTL memo 避免重复打网络）；Composer 模型选择器把组
  作为与 plan 平级的可切换目标；`zhuye_set_model` 的 `provider` 值域扩展
  为「内置段名或已声明组 id」（命令与负载结构不变）；热重载 diff 纳入
  `provider_group` 段。旧配置零迁移、内置三段行为不变。
- **skills.sh 技能市场 + `.agents/skills` 加载链**：Skills 页新增「技能市场」——
  搜索框从 skills.sh 公开 sitemap 建的全量本地索引(24h 缓存)匹配 2000+ 社区
  技能,结果带 `owner/repo` 来源徽标与第一方「官方」标签,一键安装整目录
  (SKILL.md + 附属 scripts/references)到 `~/.zhuye/skills/` 并即时生效;
  市场安装含 zip-slip 防护、跳符号链接、装前供应链扫描与原子替换。原 GitHub
  单仓直装降为「高级」入口。skills.sh 搜索 API 需 Vercel OIDC 认证无法直调,
  故走公开 sitemap + 本地评分搜索(无语义/安装量排序)。运行时加载链经上游
  收敛到唯一出口 `default_skill_dirs`:`<ws>/.zhuye/skills` → `<ws>/.agents/skills`
  → `~/.zhuye/skills` → `~/.agents/skills`(同名前者优先),业界通用
  `.agents/skills` 目录让烛夜与 Cursor/Codex 等 agent 共享技能。新命令:
  `zhuye_search_skill_market` / `zhuye_install_skill_from_market` /
  `zhuye_refresh_skill_market_index`(上游 `26e0d040`)。
- **模型能力智能化（models.dev 社区目录 + 四维能力接线）**：此前 provider 清单
  拉到了 `context_window` / `supports_vision` 但前端零消费，`max_output_tokens`
  根本不在元数据里，思考强度只靠代码内静态表，Anthropic 官方端口拿不到任何
  能力信息。借鉴 magpie 的多来源聚合思路：
  **上游**（zhuye-agent `34e19acf`）—— 新增 `zhuye_llm::models_dev`：models.dev
  社区目录（10,010 模型 / 324 provider，CC0），跨厂商投票（窗口/输出取众数、
  视觉/思考多数表决）、变体拼写与 `-128k` 名字后缀兜底链、内嵌 gzip 快照
  （`scripts/fetch-models-dev.sh` 产出）+ 磁盘缓存（24h TTL）+ 显式刷新，
  **引擎启动不联网**；窗口/输出上限/思考档位三个级联均插目录档（策展静态表
  优先、目录只填空缺，与 magpie Decorate 同语义），CLI/TUI/SDK 同享。
  **桌面** —— 新命令 `zhuye_lookup_model_abilities`（纯内存查询、不发网络）；
  `zhuye_list_provider_models` 的条目经目录补缺（Anthropic 官方端口从此有
  窗口/输出/视觉/思考）；模型选择器与 Plan 列表展示「200K 上下文 · 32K 输出 ·
  支持视觉 · 支持思考」标签，点选模型时「最大上下文」留空则一键带入；Models
  页卡片展示当前模型四维能力；**视觉降级** —— 当前模型明确不支持视觉且带
  图片时输入框常驻警示条、点发送弹确认框（剥离图片并发送 / 取消），
  未知（`null`）不拦截；设置页暴露 provider 段 `max_tokens` 表单字段。
  思考档位随上游目录补全后，Composer / Models 页的档位选项自动变准。
- **修复 macOS 点击 Dock 图标无法唤回窗口**：close-to-tray 设计下点红色关闭
  按钮只是隐藏窗口（进程后台存活），但此前 `run()` 用的是无回调的
  `.run(ctx)`，macOS 点击 Dock 图标投递的 `RunEvent::Reopen` 事件被静默丢弃
  —— 隐藏后的主窗口永远唤不回来（只能靠托盘菜单或 Cmd+Shift+Space）。
  现改为 `.build(ctx)` + 带 run 回调的 `App::run`，无可见窗口时经
  `reopen_main_window`（复用托盘 `show_main_window`：show + unminimize +
  set_focus）唤回主窗口；已有可见窗口时由 AppKit 默认激活行为接管。
- **沙箱对齐 workspace-write 口径**（上游 871924bf + 桌面接线）：此前文件工具
  只能访问当前工作区（读旁边的项目直接 `path escaped sandbox`），Seatbelt
  默认 `(deny network*)`（连 localhost 一起拦），设置里的「允许出站网络」
  只写盘不被消费。现在：
  **读** —— 全盘可读，仅拒绝用户主目录下的凭证路径（SSH 密钥 / 云凭证 /
  钥匙串，与 OS 沙箱同口径）；
  **写** —— 允许根 = 工作区 ∪ 附加目录 ∪ `/tmp`；`.git` / `.zhuye` /
  `.agents` / `.aws` 元数据只读（改 hook / 配置是提权面，读不受影响）；
  **网络** —— 关闭时仍拒出站，但放行 localhost 与 Unix socket（本地 IPC）；
  设置页「允许出站网络」真正接进运行时（主线程 + 侧通道 + 后台 bash 同源），
  `[sandbox]` 段变更对当前会话即时生效；
  **进程** —— `(allow process-exec)` 不限目录（子进程继承沙箱；Xcode 的
  git 此前被四个固定 bin 目录白名单拒绝执行）。
  计划模式仍整模式只读；审批「完全访问」仍只跳过审批弹窗，不关沙箱。
- **会话切换不再丢历史 / 会话假死修复**：切走一个正在运行的会话再切回来，
  此前会出现「历史凭空消失、停止按钮消失、plan 审批框永久丢失、回合永远
  挂着」—— 根因有三层，均已修：
  ① 引擎此前只在**回合结束**时才把 assistant 消息落进 rollout，阻塞在 plan
  审批的回合从未结束 → 解析 session 文件复现不出助手历史。上游已改为按步骤
  增量落盘；桌面端同时在切走时把前台实时投影（turns + 待确认交互）播种进
  后台注册表，切回时整体注回主 store —— 正在流出的半截文本、运行态、审批框
  全部复原。
  ② `turnsFromRollout` 把历史 turn 一律标成「已结束」→ 运行态判假、停止
  按钮消失；现在在飞回合的 `streaming` 状态随投影一起恢复。
  ③ 后端 promote（bind 回后台会话）会**再起**一个 forwarder，而
  `subscribe_session()` 是追加订阅者语义 → 同一线程事件双发（delta 文本
  翻倍）；改为「一个线程一个 forwarder」，promote 复用既有实例。
- **会话列表运行态标识**：正在运行的会话（含**当前打开**的活动会话）在侧栏
  行显示呼吸变色点，待确认交互显示 `●N` 徽标 —— 此前只有非活动会话有
  静态圆点，活动会话完全无标识。
- **回放不再显示注入的系统信息**：环境上下文（`## Environment Context`）与
  AGENTS.md 项目指令（`## Project Instructions`）由引擎以
  `<system-reminder>` 包裹注入，并与用户输入同批落盘（role 仍是 user）——
  回放时它们冒充用户发言渲染成气泡。现在回放层剥除这些注入块（模型侧
  上下文完全不变）。
- 设置页配置健康诊断由后端统一生成问题代码，界面按当前语言显示说明。

- **会话后台持续运行**：切换会话不再中断原会话的运行（此前换绑会取消旧
  线程的会话级令牌，等于 `Op::Shutdown`，「切走即停」）。后台会话经新
  `zhuye_session_event` 通道（载荷 `{session_id, event}`）继续上报；会话
  列表新增「运行中 / 待确认」徽标与 toast 引导；后台积攒的待确认交互
  （审批/提问/plan，不落 rollout）切回时自动合并，不再静默卡死；跟进消息
  队列按会话隔离，展示与排空只作用于前台会话。bind 回后台会话时复用
  warm 线程（promote 免重建）；热重载清场后台表（provider 栈一致性）。
  已知边界：后台会话不能远程停止/应答（须切回）；切回时进行中的回复从
  首个到达增量起续流。
- **上下文注入接线**：桌面端补挂 AGENTS.md 项目指令注入（引擎已有该
  hook 但仅 headless CLI 注册——半接线修复；`[active] agents_md` 开关
  缺省开）并新增环境上下文块（工作目录 / 平台与架构 / OS 版本 / 今天
  日期 / shell，会话首轮 `<system-reminder>` 注入）——对齐主流 agent 的
  环境注入实践。实现住 `app-core::prompt_env`（exec crate 拖 CLI 依赖
  不适合 GUI；上游收敛候选）。
- **权限模式三态归一**：批准计划后输入框右下角切换器不再出现第四项
  「accept_edits」——引擎计划批准的 `auto_mode` 选择会切到已弃用档
  （`submission_loop.rs`，与其「accept_edits 已并入 auto」的协议注释相悖，
  上游待修），桌面在 reducer 事件回读与 bind 返回值同步两个写入口统一
  归一化（`accept_edits→auto` 语义恒等、`bypass→prompt` 安全基线、
  `deny/bubble→auto` 与 StatusBar 回落口径一致），切换器恒为
  计划/询问/默认三态。
- 对齐 DeepSeek chat demo 的三线增强（附件 / 渲染 / 消息操作，引擎协议零变更）：
  **附件管线** —— 文件按钮经 `zhuye_pick_files` 原生多选拿真实路径；粘贴 /
  DOM drop 的字节流文件经 `zhuye_ingest_upload` 落盘 `<workspace>/.zhuye/uploads/`
  转 file mention（agent `/read` 沙箱内可读），不再产生 `(file) 名字` 假占位；
  附件带 pending/ready/error 状态机（失败可重试，非就绪禁发）；历史消息渲染
  真实附件（图片缩略图 + 文件 chip），live 提交与回放（image 字节数组 / `@path`
  标注块）同型，`(N attachments)` 占位文本删除。
  **渲染** —— LaTeX 公式（KaTeX）、Mermaid 图表按需渲染（strict 安全 + 图表/代码
  切换）、Prism +18 种语言与别名归一、图片点击 Lightbox 放大（Markdown 图片 URL
  净化放行 `data:image/`）。
  **消息操作** —— 用户/助手气泡整条复制（助手侧剥离思考链）；一键重生成
  （Rewind 到目标轮含 + 附件原样重发）；末轮「继续生成」（引擎无 Continue Op，
  以续写指令近似）。
  **附带修复** —— `turn_rewound` reducer 与 `editRewindTargetFor` 与引擎
  `truncate_after`「丢弃目标轮含之后」语义对齐（此前本地多保留一轮、编辑
  index>0 时会连带删掉前一轮）。
- 修复「先切权限模式再发首条消息的会话从侧边栏消失」：上游 rollout
  索引只认 jsonl 首行为 SessionMeta，而首条消息前的模式切换会抢先落盘
  成为物理首行，整个会话被索引丢弃、workspace 归属随之丢失（磁盘实测
  同一目录约 1/4 文件受影响）。上游 `199a3d3b` 双修：写路径在 SessionMeta
  未落盘时不持久化 mode/plan 记录（初始模式改由会话头落地时补记），读
  路径在前 8 条非空行内扫描 SessionMeta —— 存量坏文件免迁移直接恢复。
  submodule 已升级，L3 回归用例覆盖「首行必须是 session_meta + 列表归属」。
- 修复「工作区删不掉」：移除是软删除（标记 hidden），但任何切换（在首页
  点击该项目旧会话等）都会把它自动复活。现在常规切换保留 hidden 状态，
  恢复入口集中到工作区管理页新增的「已移除的工作区」分区（`zhuye_set_workspace`
  新增可选 `unhide` 参数）；移除改按规范化路径匹配所有变体（相对/绝对/
  符号链接），并顺手清理 `/`、`.` 等占位条目；管理页可见卡片补上「移除」按钮。
- 修复「plan 未在界面右侧渲染」三层根因：① 上游压缩摘要产生中置 System
  消息被严格 provider（Spark-2）400 拒绝，回合失败 plan 根本产不出
  （`893faa95` 已随 submodule 接入）；② Inspector「计划」tab 此前只显示
  TodoWrite 清单、`plan_draft_updated` 事件被 reducer 丢弃 —— 现在终稿
  （`plan_ready`，含已批准/已拒绝徽标）与实时草稿都会渲染，会话重放经
  最后一条 `plan_ready` 记录恢复终稿；③ 「计划」与「Git」两个 tab 按钮
  缺 `onClick`，现版本根本点不开 —— 已补齐。
- 修复 plan 审批可靠性四缺陷（上游 `56f88360`，审查「agent 卡死在
  plan 模式无法写代码」的 Codex 式故障面后落地）：① plan 审批弹窗
  待决时按停止/中断此前完全唤不醒等待（turn 悬挂、TurnAborted 不发）
  —— blocking 审批等待改听回合级取消令牌；② 手动切换工作模式后，
  迟到的审批决策会二次翻转模式覆盖用户设置 —— 手动切模式作废全部
  在途 plan 审批，前端同步清掉悬挂弹窗；③ 审批批准的模式切换不落盘，
  重开会话「幽灵复活」为 Plan 模式 —— 补持久化；④ headless
  `zhuye exec --plan-mode` 无人应答审批会无限挂死 —— PlanReady 自动
  「批准+中断收尾」、PlanRequest 自动 Revise。交互式 GUI 本就不存在
  永久卡死（模式切换器永远可逃逸；工具定义走请求级 `tools` 参数、
  plan 指引在 system 块，长会话压缩均不可触及）。
- 提示词选择器支持默认、智能和手动方案，可保存共享默认并查看生效文案。

## 0.0.6 — 2026-11-18

### 变更 — 三段工作模式 + 审批策略跟随

- 工作模式快捷段恢复三档:Plan(只读规划)/ Ask(每工具询问)/
  默认(auto,自动批准文件编辑,其余按规则放行、高危仍确认)——
  accept_edits / bubble / bypass / deny 旧档弃用,仅旧会话回显兼容。
- 审批策略下拉新增「跟随模式」(auto)并设为默认:由当前工作模式
  决定审批行为;请求批准 / 帮我批准 / 完全访问 三档保持可选。
- 安全修复:Ask 与 Deny 模式压过只读 bash 自动放行(此前 `printf`
  类纯读命令在询问/禁止模式下静默执行)。
- submodule 指针升级到 `1239806`(ZhuYe develop):含上述核心语义、
  M5a SQLite 记忆、Windows 侧编译债清零与 `os_sandbox` 测试修复。
- 视觉基线:macOS / Linux / Windows 三平台同镜像基线入库
  (visual-baselines 工作流生成);interrupt e2e 用例按本意重排。

### 新增 — 图标一键生成

- `scripts/gen-icons.sh`（`pnpm icons`）：以仓库根 `logo.png` 为唯一源图，一次产出
  `src-tauri/icons/` 全部 8 个文件（32x32 / 128x128 / 128x128@2x / 256x256 / icon.png /
  icon.icns / icon.ico / icon32.png）与 `public/tauri-icon.png` favicon，并按
  `tauri.conf.json` 的 `bundle.icon` 逐项核对。优先用 `tauri icon`，CLI 不可用时退到
  `python3 + Pillow`（macOS 上 `.icns` 经 `iconutil`，其他平台内置 icns 写入器）；
  非正方形源图自动按短边居中裁切，SVG 源图经 `rsvg-convert` 栅格化。
  `tauri icon` 顺带产出的无消费方资产（UWP `Square*Logo.png`、`StoreLogo.png`、
  `64x64.png`、`android/`、`ios/`）在落盘时清除。
- `pnpm icons:check`（`--check`）：门禁式校验——文件齐全、PNG 尺寸正确、`.icns`/`.ico`
  魔数有效、`icon32.png` 保留透明底（该文件被 `src-tauri/src/tray.rs` 以 template 图片
  编进托盘，实心方块会在菜单栏糊成一块黑）、无白名单外残留、且不比源图旧。
- 支持 `--dry-run`（只生成到临时目录并打印清单）、`--local`（强制本地工具链）、
  `--tray-keep`（保留现有 `icon32.png`）、`--no-web`（不动 favicon）。
- 默认源图恒为 ZhuYe-Desktop 仓库根 `logo.png`（经 `cd -P` 解析脚本所在仓库，与调用
  目录无关，运行时会打印"仓库默认源图"或"命令行指定"表明来源）；
  `ZHUYE_ICON_SOURCE` / `ZHUYE_ICONS_DIR` / `ZHUYE_PUBLIC_ICON` 可覆盖这三条默认路径。
- `scripts/build.sh` 打包前跑一次 `--check`：`src-tauri/icons/` 落后于 `logo.png`
  时打 WARN 提示先跑 `pnpm icons`，不改文件也不阻断构建。
- `tests/static/gen-icons.test.sh` 自测（静态门禁自动纳管）：默认源图解析、产物缺项、
  白名单外残留、源图更新未重生成、托盘图标失去透明底、`--dry-run` 只读，
  以及 bash 3.2 下"变量名紧跟多字节字符"的展开陷阱。
- 采用更新后的 `logo.png`（金鸡望月 + 莲花火焰，1254×1254）重生成全部应用图标。

### 修复

- 隔离 cron 重绑定测试，避免测试任务写入用户定时任务。
- 新会话立即显示在侧边栏；回合结束后刷新会话列表。
- 显示控制条中未列出的实际权限模式，并在关闭底部面板时保留终端状态。
- 自动压缩按实际调用模型和上下文窗口选择阈值；中断后不自动发送排队消息。
- 支持从侧边栏移除项目并保留文件和会话；底部面板使用系统 shell 的交互式伪终端。
- 将会话工作模式与审批策略分开，按会话提供请求批准、帮我批准和完全访问。
- 思考强度按实际模型与端点自动适配：只展示可用档位，模型明确不支持的档位不发出；
  能力未知时先按所选强度发送，被服务端拒绝后自动逐级降档并缓存结论。
- 修复流式响应中途断开（如 `SSE_PARSE_ERROR`）后会话一直停在「运行中」：
  异常结束现在必定补发回合终态事件，已输出的部分内容会保留。
- 流式请求改为 `Accept-Encoding: identity`，避免本地网关压缩 SSE 导致
  `error decoding response body`；仅在思考阶段断开时自动整轮重试。

## 0.0.5 — 2026-11-15

### 新增 — v1.11 功能对齐(feature-gap-report)

- **锁定发送**(桌面#4):设置 > 显示 > 编辑器新增「Enter 发送」开关
  (默认开启 = 旧行为)。关闭后 Enter 只换行,发送需 ⌘/Ctrl+Enter 或
  点发送按钮;composer 键位提示随开关切换(`composer.sendHintLocked`)。
  持久化在 `zhuye.uiprefs.v1`。
- **复杂度路由说明**(桌面#3):设置 > 模型路由组描述文案新增
  `[routing.main.complexity]` 复杂度分级路由说明(effort 档位映射模型)
  与「切换模型使 provider prompt cache 失效」的缓存提示;上游引擎侧
  `model_call` 已按映射自动选模型(submodule 同步后生效)。
- **Skill 市场**(桌面#1):技能面板市场行支持 `owner/repo` 输入一键安装
  (`zhuye_install_skill`),装完自动重扫,装好的技能立即可见;
  空输入禁用、失败 toast 化可重试。
- **插件市场 UI**(桌面#2):插件面板支持市场内浏览
  (`zhuye_browse_marketplace`,含版本/描述/标签)与一键安装
  (`zhuye_install_from_marketplace`,依赖 DFS 后序解析);未注册
  市场 / 缓存缺失显性报错,兼容 Claude Code marketplace manifest 格式。
- **多目录综合工作区**(桌面#5):`zhuye_set_workspace_dirs` /
  `zhuye_current_workspace_dirs` 两命令 + 工作区页附加目录增删 UI;
  附加目录拼进 `sandbox_writable`,文件类工具沙箱边界对其放行
  (主工作区仍是规范根)。
- **SSH 远端执行**(基建#7):终端输入 `ssh <host> <cmd>` 前缀路由到远端
  (`BatchMode=yes` + `ConnectTimeout=10`,免交互防挂死),会话标注
  `ssh:<host>` 区分本地/远端;命令整体作为单参数由远端 shell 分词。
- **远程状态页**(基建#12):内建 `GET /status` 只读诊断 JSON 服务器
  (`zhuye_status_server_start/state/stop`),tailnet 设备浏览器可达;
  `remote_config.auth_token` 非空时端点强制 token 校验(401/200)。
- **外部 Agent 会话导入**(D9):`/import` 路由全链 —— Claude Code /
  Codex 两 adapter(`zhuye_import_discover` /
  `zhuye_import_sessions`),支持 dry-run 预演、成功/失败逐条展示,
  导入的会话在会话列表照常可开。
- **编辑历史消息**(F7+D6):消息列表每轮 hover 编辑入口
  (`Op::Rewind` 截断 + composer 预填原文的组合,零协议改动)—— 改完
  重发即从该点重新生成;第 0 轮编辑即清空重发。
- **HTML 产物预览**(D1 轻):`/preview` 路由,workspace 内 HTML 文件
  srcDoc 静态预览(sandbox 禁脚本);非 HTML 文件原文兜底,越界路径
  显性报错。
- **apps 收口**(D10):移除 vscode/jetbrains 假数据,apps 视图改为
  coming soon 占位(与 mobile 同口径),防止用户误读为可用功能。

## 0.0.4 — 2026-11-14

### 重设计 — v2 工作台(壳层改版)

界面框架按工作区壳层参考实现整体改版(布局按其实测口径):

- **主题**:设计 token 全量重写为 Zai Dark / Zai Light 实测色板
  (neutral-900/950/800 + sky 品牌色),token 名不变,组件零改动换肤;
  深浅双主题 + 跟随系统。
- **框架**:48px 窄 rail(高频入口平铺 + 「更多」三组浮层,全部视图可达)
  + 264px 侧栏 + 对话 frame(12px 圆角 / 0.5px 描边)+ 底部三分屏
  (终端 / 浏览器 / 预览)+ 状态栏;响应式断点 ≤1180 收右栏、
  ≤920 收侧栏、≤640 收 rail,四档宽度实测零横向溢出。
- **轨迹主视图**(view-ring:对话 | 轨迹):三泳道 Timing 总览
  (输入 / 模型 / 工具)+ 密排事件账本(轮次边界打点、工具行
  args → 输出摘要、思考紫 / 工具琥珀 / 助手青角色色,取自参考设计
  trajectory-role 实测值)+ 记录检查器(层级 / 状态 / 参数 / 结果 /
  计时);数据源为既有 store turns + compactions 推导,零新增 IPC。
- **交互接管**:工具 / Hook 审批、agent 提问、自由输入以 composer
  座位接管卡呈现(DeepSeek ui-approval / ui-user-questions 口径),
  处理完成交还 composer;全局 ModalStack 支持 suppress 避免双 UI。
- **dock 状态行**:计划(agent TodoWrite 三态清单 + 进度条)、目标
  (goal 快照)、排队消息(移除 / 立即发送)三个 chip,各带 popover。
- **检查器**:右栏在 概览 / 文件 / 改动 基础上新增 计划 与 Git
  (分支 / 变更 / 最近提交)两 tab。
- **会话头**:标题 + git 变更摘要(+N −N)+ 分叉 / 导出 Markdown /
  终端 / 右栏 / 主题 / 设置快捷入口。

### 测试

- 新增 `tests/session-shell.test.tsx`(10 用例:dock chips、审批接管卡
  决策链、轨迹账本推导与折叠、检查器联动)。
- 既有套件同步:AppShell testid 断言、审批断言切接管卡、侧栏标题
  断言范围化、view-ring tablist a11y(aria-required-children)。
- 门禁:vitest 128 文件 / 1546 用例全绿;tsc 零错误;cargo
  fmt/clippy/check/test 全绿;static 26 用例全绿。

## 0.0.3 — 2026-11-14

### 修复 — 审查修正：命令重复注册、讨论失败路径泄漏、autopilot 停机不收口

- `zhuye_cancel_discussions` 此前在 `generate_handler` 中重复注册两次，删除
  Side-channel 分组处的冗余条目（clippy 门禁会阻断）。
- 讨论 `build_context` 失败路径不再泄漏 20ms 轮询任务，且补发
  `collab_finished(failed)` 终态事件，前端会话不再停留在 `running`。
- Autopilot 驱动停机/重绑定时，在飞回合接入取消令牌并以 `failed` 收口，
  不再挂住已替换的事件流。
- Pipeline shell 节点参数解析失败时记录 `warn` 日志，不再静默丢节点。
- `ipc_discussion_cancel` 测试超时死线移出循环，事件流静默时不再可无限挂起。

### 修复 — 后端集成测试目标静默漏跑

后端门禁核对所有桌面集成测试目标均已由 Cargo 启动；缺失目标会写入失败
结果，不能因 Cargo 成功退出而显示为绿。

### 修复 — 窗口模型替身按当前回合响应

模型替身只根据当前用户回合选择场景和工具结果，避免历史内容串入后续
回合；中断测试确认首轮请求已到达，并使用独立的恢复消息验证下一轮。

### 新增 — 真窗口问答与密文输入链路

本地模型发起问题和密文输入，真窗口完成单选、多选、自定义答案或填写，经真实 IPC 将答案
返回模型并验证续答；模型替身对错误答案明确拒绝。

### 修复 — 真窗口斜杠命令交互稳定性

真窗口测试通过键盘收起斜杠候选并提交命令，避免候选浮层遮挡发送按钮；
当前子模块 Linux 复验仍暴露上游 Landlock 写入失败。

### 修复 — 窗口门禁固定连接本次驱动

真窗口测试客户端固定使用门禁启动的本机 WebDriver 地址，避免继承外部
`TAURI_DRIVER_URL` 导致测试连接到其他应用或驱动。

### 修复 — 发布产物必须完整且经过审查

发布流水线逐项核验构建矩阵要求的产物类型和唯一性，产物审查的跳过项
阻断发布；上传只收集当前目标中经过审查的安装包。

### 修复 — 视觉基线生成不能放行发布

严格环境缺少视觉基线时失败；生成基线的运行记录为未比较，严格门禁
不放行。手动基线更新只上传基线，不构建或发布安装包；发布附件仅由
版本标签推送触发。

### 修复 — 并发发布门禁结果互相覆盖

门禁总入口独占结果目录；同目录并发运行会明确失败，不同目录仍可并行。

### 修复 — 发布报告标注测试工作区状态

发布报告记录运行前后的 Git 工作区状态与子模块完整状态，避免未提交
修改参与测试时被误认为只验证了 HEAD。

### 修复 — 实模型场景遗漏不再通过门禁

实模型矩阵对筛选和配额耗尽的场景逐项记录跳过；汇总时校验场景表中
每项恰好有一条结果，防止场景漏跑或重复上报被视为完整演练。

### 修复 — 后端门禁报告忽略的 Rust 测试

后端门禁将 libtest 的忽略项纳入报告，已知回归或新增忽略项在严格模式下
阻断发布；实模型入口及上游独立外网演练明确记录为可选项。

### 变更 — 扩展真实窗口的运行态集成覆盖

- 新增聊天、会话、设置、技能、终端、遥测与会话生命周期的跨进程/真实 IPC
  回归：新进程回放并续接聊天上下文，重命名/分叉/归档/删除状态持久保持，
  token 预算在新进程生效，会话笔记与人工输入文件按各自语义恢复，
  两个真实 shell 会话独立执行并回收，技能经审批加载后正文返回模型，
  模型回合生成 activity / trace / span，关闭 telemetry 后不写审计。
- 新增文件搜索与媒体资产的变更可见性回归，产物安装覆盖升级、已安装二进制
  启动冒烟，以及 Linux ARM64 真窗口的会话切换、流中中断与后续恢复、
  Goal 控制器挂载/清除、压缩请求回执和状态栏 token 用量断言。
- 新增权限规则运行态回归：保存用户级 deny 规则后无需重启，下一次模型
  发起的 bash 调用立即被拒绝，副作用不写入工作区，拒绝原因返回模型。
- 新增 `zhuye_steer` 运行态回归：真实模型回合运行中提交抢占输入，
  验证该输入进入后续模型请求，而非仅验证命令参数可反序列化。
- 桌面接入 Autopilot 后台驱动：到期任务提交当前 AgentThread，按回合
  终态回填历史；本地模型回归验证到期触发、成功回填与禁用后不触发。
  界面更新执行状态并定期刷新历史。
- Autopilot 会随会话重绑定继续提交当前线程；全部模型凭证耗尽时立即
  将运行历史回填为失败，避免停留在进行中。
- Autopilot 运行中的回合被用户中断时，历史记录同样回填为失败并标注
  `autopilot turn aborted`。
- 桌面 Autopilot 使用跨进程独占租约；异常退出后新驱动将遗留运行标为失败，
  释放并发名额并继续调度，活跃进程的运行不受另一个桌面进程影响。
- 定时任务接入上游原子持久化；跨进程重启回归验证同一任务可读回，
  启用任务的下次触发时间按重启后的当前时间重算。
- 多 Agent 讨论运行后写入绑定会话的 transcript，并为未落盘会话补写
  SessionMeta；回归验证回放和按 discussion id 查询都能命中。
- 流水线 shell 节点由桌面适配层透传自定义输入到命令模板，复用上游
  BashTool 执行语义；真实 IPC 回归覆盖模板渲染和失败传播。
- 完成能力矩阵 `d063a5f → 5f45f0ac` 复审：按协议、运行时安全、Provider、
  工具、导入/插件、Rollout/编排和 CLI/SDK 分族登记桌面接线状态。
- L6 实模型演练使用免费池实时发现的模型，验证主回合和真实工具调用；
  工具审批及后续场景因上游限流按设计跳过。
- 新增团队流水线真实 IPC 回归：本地模型驱动 plan/prd/exec/verify 四阶段，
  验证节点顺序、产出和四次模型请求。
- 新增嵌套子代理真实 IPC 回归：本地模型驱动父→子→孙三级执行，验证
  五次模型请求、孙代理结果回到子代理、子代理结果回到父代理。
- Autopilot 的可选 agent 选择真实生效：下拉框读取 agent 定义，到期任务
  经引擎 side-channel 加载指定定义执行，终态精确回填对应历史记录。
- Autopilot 只将成功回合记为成功；迭代上限、停止及 token 预算耗尽
  回填失败，避免把未完成任务显示为成功。
- 桌面线程构造时应用迭代上限和会话 token 预算，保存预算时同步当前线程；
  真实 IPC 测试覆盖模型触达迭代上限后自动任务历史回填失败。
- 新增模型调用 LSP 的真实 IPC 回归，验证审批、hover 请求及工具结果返回模型。
- LSP 子进程意外断线时移除失效服务并向界面发送失败事件；真实 IPC 回归验证重新启用。
- 文件视图关闭 LSP 时，在后端确认关闭后清理共享服务状态；失败时保留原状态。
- Side-channel 前端补强 finished 事件的运行态断言：running 行即时变为
  done、隐藏取消按钮并显示耗时。
- 桌面线程补齐 `load_skill` / `read_skill_resource` 注册；此前技能目录可见，
  但模型调用会得到 `tool not found`。真实 IPC 回归验证重扫后模型加载技能、
  审批执行，并将 Skill 正文回传到下一轮模型请求。
- 桌面 AgentThread 默认挂载 telemetry sink，模型回合会生成按会话关联的
  model-io trace 与 turn/model span；`[telemetry] enabled = false` 时不再
  启动 activity 订阅或提前创建审计文件。
- 安装脚本现在会创建自定义二进制前缀；产物门禁在隔离 HOME 中执行两次安装，
  验证二进制和 `.app` 的覆盖升级不会残留旧 bundle 文件，并运行已安装二进制
  的启动冒烟。
- 讨论运行态补上取消链路：后端登记运行中讨论令牌并级联取消参与者，
  Collaboration 显示取消按钮；真实 IPC 回归验证模型挂起时停止并发出
  `collab_finished { outcome: "cancelled" }`。
- 子代理 Inspector 增加运行态取消按钮；`zhuye_interrupt` 可透传
  `child_id` 定向取消子代理，真实 IPC 回归确认父回合继续。
- 桌面讨论适配层实时转发消息路由、把模型失败映射为协作终态，并在
  无筛选历史中排除没有讨论记录的普通会话；真实 IPC 回归覆盖三条路径。
- 新增真实回退回归：本地模型完成两轮对话后回退第一轮，断言事件、
  截断记录数与回放结果一致删除目标轮及其后续轮。
- 新增真实手动压缩回归：32 轮对话后触发压缩，断言事件 token 收缩，
  且下一条模型请求保留首轮与近期尾部、移除旧中段上下文。
- 补齐前端提交协议的 9 种操作类型，并加入 Rust、两个 TypeScript 联合与
  样本表的变体一致性门禁及自测；样本经真实协议反序列化和往返检查。
- 修复桌面子代理运行态注册表未接线导致状态查询为空和定向中断失效的问题；
  本地模型驱动真实委派、结果回传、状态查询与定向取消回归。
- 修复任务工具虽注册却被会话工具过滤器隐藏的问题；模型驱动回归验证
  任务创建、笔记写入与错误处理、下一回合注入及会话隔离。任务板可按会话
  选择 Agent 默认任务列表，并在打开期间定期刷新。
- 真后端集成测试覆盖模型经审批调用本地 MCP 服务并接收结果，以及服务配置更新和注销；
  本地 LSP 服务的文件预热、诊断、hover 和重启；以及旁路代理经本地模型完成
  和运行中取消。定时任务测试使用真实 driver 验证会话重绑定后的触发与禁用；
  Unix 目标模式测试验证模型判定与验证命令的组合结果。
- 后端门禁隔离 macOS 的 HOME、固定测试 Git 默认分支并定位快照工作区根，
  防止测试环境导致沙箱、Git 与快照误报；隔离 npm 缓存并启用离线模式，
  阻止测试夹具下载远程包；清除继承的人工输入、回滚、配额路径及模型凭证；
  隔离目录创建失败时直接终止测试；可选覆盖率报告可显式关闭。
- 修复 LSP 握手期间关闭或重开时旧服务仍上报启动事件的问题，并串行化并发
  启停；旧服务握手结束后会被关闭。新增真实子进程的竞态回归测试。
- 桌面 Agent 改用上游共享内置工具注册表，补齐问答等工具；结构化问题弹窗
  按协议传递单选、多选和自定义答案，敏感自由文本输入以掩码显示，并增加
  真实模型替身往返测试。外部答案或回合中断后清理对应的失效弹窗。
- 修复进入计划模式时使用任务文本代替计划 ID 的审批错误，区分进入请求与
  已完成计划的审批，并展示计划正文；真实后端覆盖进入、修改及批准流程。
- 修复流水线错误要求 shell 节点绑定同名团队的问题；真实 IPC 测试覆盖多节点
  执行、文件产出及上游失败后跳过依赖节点；另有回归暴露上游 shell 模板
  未接收自定义输入，当前后端门禁保留失败直到上游修复。
- 修复多 Agent 讨论中同名工具覆盖导致发言身份串用的问题；本地模型驱动
  顺序和并发讨论，验证两名参与者的记录及协作事件；未连接模型时界面
  明确提示讨论未由模型运行。历史列表混入普通会话的回归保留为失败，
  讨论中途消息延迟和出错后缺少终态事件的真实 IPC 回归也保留为失败，
  待上游修复接入；前端已识别失败和取消终态。
- 真窗口验证工具批准和拒绝、第二次模型请求、终端命令的实际输出和退出码、
  文件编辑保存、Git 暂存与提交、记忆持久化与删除、任务创建及状态持久化，并遍历路由矩阵检查
  渲染错误边界；覆盖缺口见 `tests/RUNTIME_COVERAGE.md`。
- 修复活动栏「更多」浮层在窗口顶部被裁切的问题，并在真窗口验证浮层边界。
- 视觉基线比较解码后的 RGBA 像素，仍保持零容差；不同 PNG 压缩或元数据
  不再被误判为视觉差异，比较器有独立自测。
- 静态门禁核对能力矩阵的最近完整审计版本，避免仅因文档其他位置提及
  当前子模块版本而误判矩阵已复审。

### 变更 — Agent 测试链路与门禁结果校验

- 真窗口冒烟新增本机 SSE 模型替身，覆盖用户输入经真实 IPC、AgentThread
  和事件通道返回界面的聊天回路；每次检查调试二进制是否需要重建。
- 后端测试隔离 HOME 和 `ZHUYE_HOME`；移除旧的隐式真实模型测试，实模型
  统一由 L6 显式开启。协议桥与降级测试使用隔离夹具。
- 门禁校验 runner 退出码、结果状态和用例计数；部分套件报告明确标注范围。
  可选覆盖率工具缺失不再触发严格门禁失败；强制 E2E 缺依赖时失败。
- 实模型日志识别 libtest 前缀，拒绝未知结果状态，检查两个测试二进制和
  主回合结果；场景筛选记录为跳过。新增对应门禁脚本自测。

### 变更 — 测试链路收口:事件面契约三层落地 + 门禁假绿修复 + 九视图行为测试

参考 submodule v0.1.12 测试提交(`5f45f0ac` 能力覆盖层收口)的「全量收口 +
字段级断言 + 覆盖矩阵」纪律,对桌面六层门禁做同向收口:

- **事件面跨运行时契约**(此前命令面有 payloads.json 双端契约、事件面零锁定):
  `tests/contracts/events.json` 收录协议 `EventMsg` **全部 50 个变体**的最小
  合法样本;L3 `ipc_event_contract.rs` 驱动真协议 serde 反序列化 + wire
  roundtrip + 未知 type / 缺必填字段探测器;L2 `ipc.event-contract` 经真实
  bus → reducer 断言不落 unknown 分支;L1 `event-parity.mjs` 做 Rust enum ↔
  TS 联合 ↔ 样本表三方奇偶(submodule 升级新增/改名事件时逐个点名)。
  **实测抓到 3 处真实漂移并修复**:reducer 缺 `tool_call_args_delta` 显式
  case(穷尽性守卫漏网);TS `ContextCompactedPayload.strategy` 写的
  `llm_summarize` 与 wire `ll_m_summarize` 不符;`EventMsg::AskUserInput`
  上游 discriminant(`ask_user`)与 wire tag(`ask_user_input`)不一致
  (契约锚定 wire,上游待统一,记 COVERAGE 已知特征)。
- **门禁假绿修复**:artifact 层 5 处「缺工具 → return 0 → 记 PASS」改 tskip;
  e2e 视觉层编排失败此前丢弃返回值照常记过;视觉基线缺失在 CI
  (`E2E_REQUIRED=1`)下判失败 + 基线集合 ↔ 路由矩阵完整性校验;
  `run_all.sh` 报告新增「层内跳过明细」段,`GATE_STRICT=1`(release 流水线
  已接)把整层/层内跳过升级为失败;tcase PASS 落输出末行为 reason。
- **门禁自测**:新增 `lib.test.sh`(tcase/tfinish/suite_absorb/
  run_with_timeout 状态分类)、`run_all.test.sh`(未知套件/报告结构/
  GATE_STRICT 无跳过不误报)、`live-fold.test.sh`(LIVE_CASE 折叠,与
  `live/run.sh` 消费同一份 `fold_live_cases.awk`)—— L1 自测编排扩到 7 个。
- **九视图行为测试** `tests/views.untested-slices.test.tsx`(11 用例):
  home 会话导航、models 的 set_model/set_effort 线格式、skills 的
  `mcp__` 分组、prompts 模板经 store.submit、debug 状态镜像、dictation
  jsdom 空态、about ping 版本面、apps 本地翻转、mobile 零后端调用。
- **L3/L6**:cargo test 加 `--no-fail-fast`(失败报告要全貌);修复
  `grep -c || echo 0` 的 "0\n0" 计数缺陷。

### 变更 — submodule 接线 main `54c8a001` → `5f45f0ac`(v0.1.12)

上游 6 个提交:版本 bump **v0.1.12** 四处同步;SDK 文档门禁接入 CI、
Op 类型层补齐协议全集(`sdks/` 发布面,协议 crate 本体零变更)、README
精简下沉、注释纠偏、上游能力覆盖层收口。运行时新增 `[prompt_guard]`
配置段(opt-in 提示注入检测,默认关)与 `zhuye-sanitize` 内部依赖——
根清单镜像键无增删,`Cargo.lock` 自动跟随。桌面适配一处:
zhuye-llm `ChatEvent` 新增 `AgentMessage` 变体(非流式 provider 整段
消息形态),`e2e_chat.rs` 穷举 match 补分支;前端协议面零变更。

### 变更 — submodule 目录统一为 `zhuye-agent`

- 本仓库内的 submodule 路径与注册名统一为 `zhuye-agent`（`.gitmodules` 段名 + path、
  gitlink、本地 config 经 `git mv` + `git submodule sync` 一致迁移）；上游仓库
  （`Asketisch/ZhuYe`）不变，升级流程见 `SUBMODULE.md`。
- 全量同步引用面：根 `Cargo.toml` 的 50+ 处 path 依赖、测试（`tests/static/run.sh`
  的 submodule 状态/指针检查、`submodule-status.test.sh` 的 mock、`run_all.sh`
  banner）、CI 注释、`scripts/dump-ts-types.sh`、`docs/*` 与源码注释。
  依赖别名与包别名**不受影响**（对应上游包 `zhuye-agent-def` 等，别名机制
  与目录名无关）。
- `docs/changelog.md` 历史条目保持原样（历史记录不回写）。

### 变更 — submodule develop 重叠收敛（app-core 九模块切换上游单一事实源）

submodule 升级到 develop（`0220677`，相对原 pin `d063a5f` 前进 41 个提交）后，上游把一批桌面自研领域逻辑收编进框架本体（多份提交自述「收编自 ZhuYe-Desktop …」）。本轮把重叠面全部切到上游实现，桌面侧只保留真正的装配层（media / stats / tailscale / traces / discussion / pipeline）：

- **删除并切换**（7 个全重叠模块）：`paths` → `zhuye_config::paths`（12 个消费文件机械重命名）；`actor` → `zhuye_task::Actor`（Actor 下沉 protocol）；`squad` → `zhuye_task::squad`（上游顺带修复 created_at 丢失 / NotFound 映射两个 bug）；`autopilot` → `zhuye_stream::autopilot`（上游补真实 cron 到期判定 + `fire_if_due` 闭环）；`pricing` → `zhuye_llm::providers` 公开费率表（桌面"合成用量反解"hack 退役）；`kms` → `zhuye_kms`（API 逐字一致）；`side_channel` → `zhuye_core::side_channel` 引擎原生（见下）。
- **收缩为垫片**（2 个部分重叠）：`activity` 再导出 `zhuye_telemetry::activity`（上游连 `map_event`/`pump_events` 都是桌面实现的移植版），桌面保留 `ActivityLog` 句柄支撑 Inbox「清空」；`sandbox` 解析/优先级走 `zhuye_sandbox::os_sandbox`，桌面只留协议映射与配置归一两块胶水。
- **Side-channel 引擎原生执行**（capability 升级）：`thread_factory` 构造 `SideChannelDriver` 注入 `AgentConfig` —— 旁路 agent 从此真的会跑（此前只有 registry 记账,执行从未接线）。registry 为进程级 Arc 共享,跨会话 rebind 存活;四个命令 wire 形状不变,内部改走协议 `Op::Start|Cancel|QuerySideChannels` 并等待配对应答事件。
- **主仓 workspace 适配**：根 `Cargo.toml` 补齐 develop 新增的 workspace.dependencies 继承键（`zhuye-fs/git/kms/import/computer-use/shell/git-tools/exec/cli/py` + `rusqlite`），`pyo3` 0.23 → 0.30（与核心 workspace 对齐,pyo3-ffi 在 Python 3.14 下硬校验版本上限）。
- **前端**：`side_channel_started/finished/status` 三个事件变体进类型联合 + reducer（`sideChannels` 进程级投影）；SideChannelView 订阅生命周期事件即时刷新（原来只能 5s 轮询）。
- **桌面侧随 upstream 收编的两处行为差异**：markdown 导出标题统一为上游 `# ZhuYe session`（渲染器切 `zhuye-rollout::export` 单一事实源,写盘仍保留桌面"替换 symlink"语义）；终端 shell 会话 id 从 UUID v4 改为上游池分配的 `sh-<8hex>`（执行与缓冲收编 `zhuye-shell`,Tauri 事件形状与逐行推送语义不变）。
- **文档**：`docs/protocol-bridge.md` 补 side-channel 三 Op + 三事件（§3.13）；`docs/capabilities.md` 增 §3.25/§3.26 并刷新矩阵。

### 测试 — submodule 接线修复的配套测试面（含一处接线缺口修复）

- **发现并修复接线缺口**：引擎 `SideChannelDriver` 的运行终态（Done /
  Cancelled / Error）只推进进程内 registry,不发协议事件
  （`SideChannelFinished` 仅覆盖启动失败路径）—— 前端此前只能等下一次
  快照查询才看到旁路 agent 完成。新增
  `state/side_channel_forwarder.rs` 订阅共享 registry 广播,把终态以
  `EVENT_ID_NONE` 信封补发到 `zhuye_event`（`Started` 不补发避免双计）;
  install 与能力覆盖层夹具各 spawn 一份,与 `forward_agent_events` 同待遇。
- **L1 静态门禁新增「submodule 清单奇偶一致」**
  （`tests/static/manifest-parity.mjs` + 自测 `manifest-parity.test.sh`）：
  子模块 `[workspace.dependencies]` 的每个继承键都必须在根清单镜像 ——
  本轮升级正是栽在缺 `zhuye-fs` 上（整个工作区解析失败）。升级 submodule
  后缺键会在编译前被逐个点名,不再撞 `cargo metadata` 报错。
- **L3 新增 `cargo metadata` 解析冒烟**（放 fmt/clippy 之前,秒级）：
  跨 workspace 继承键完整性的权威校验 —— 这里断了后面全无意义。
- **side-channel 真 IPC 测试按真实引擎语义重写并加事件信封断言**
  （`ipc_domains.rs`）：引擎原生实现下旁路 agent 真的会跑（夹具无
  provider,毫秒级到终态）,旧测试"启动后永远 running"的假设是 app-core
  空壳时代的产物。新断言：启动返回 id + 列表/单条快照走
  `Op::QuerySideChannels` 配对、终态语义（done/error + durationMs）、
  终态通道取消返回 `false`、未知 id 行为、`side_channel_started` 信封
  （submission id 配对）与 `side_channel_finished` 终态补发信封
  （外层 id 为空串）—— 后者是终态补发器的真 IPC 证据。
- **sidecar 原子写单元测试**（`sessions/sidecar.rs`）：`_titles/<id>.title`
  复数目录落点、覆盖重写无临时文件残渣、目标为链接时拒绝且外部文件
  原样保留、`_titles` 目录本身为链接时拒绝。
- **前端控制器订阅测试**（`SideChannelView.test.tsx`）：bus 上收到
  `side_channel_finished` 立即失效查询缓存（不等 5s 轮询）、无关事件
  不触发重取;顺带把"侧通道执行尚未接入"的过时文案改为真实能力描述。
- **forwarder 映射单元测试**：Started 跳过 / Done / Cancelled / Error
  字段逐字搬运 / registry 广播 → 协议事件端到端冒烟。

### 修复 — 会话标题 sidecar 写入跟随核心演进

develop 把 `zhuye_rollout::index::write_session_sidecar` 从核心移除（标题生成本就是桌面特性）。`_titles/<id>.title` 落盘改为桌面自有实现：链接位预检（拒绝 symlink/重解析点,防止写工作区外）+ 同目录临时文件 + rename 原子替换 —— 半截文件与链接写穿两个窗口都不存在。

### 修复 — 思考型模型下会话标题生成必空

标题生成 `max_tokens: 64` 只够非思考模型;思考型模型(如 Qwen3 系,局域网
vLLM 网关实测)会先烧光预算在 reasoning 段,正文为零 → `model returned an
empty title`。放宽到 2048,标题仍经 `derive_title` 清洗截断(≤48 字符),
非思考模型行为不变。由 L6 实模型演练(局域网网关实测)首次捕获。

### 修复 — 会话标题生成对纯推理型模型恒报「empty title」

免费模型池实测（L6 session-title 场景）复现：Cohere 系模型把正文全部写进
`delta.reasoning`（`content` 恒为 `null`，curl 探针证实），而
`zhuye_generate_session_title` 只收集 `ChatEvent::ContentDelta`，得到空串后
误报 `model returned an empty title`。`src-tauri/src/commands/sessions.rs` 现在
同时收集 `ThinkingDelta`，正文为空时以思考文本派生标题（标题走同一
`derive_title` 清洗：折叠空白 + ≤48 字符）。

### 修复 — L6 能力矩阵两处假阳性(审批漏答 + prompt 模式跨场景泄漏)

`src-tauri/tests/ipc_live_capabilities.rs`:

- **tool-approval** 原来只批准第一条 `approval_request` —— prompt 模式下模型
  每次工具调用都要审批,第二条起回合卡在无人应答的审批门上,表现为
  「批准后等待终态超时」的假阳性。现在逐条批准直到终态,并对病理性工具
  循环设 12 条上限(触顶先 `zhuye_interrupt` 收摊、不污染后续场景,
  已发生的批准-执行链照常断言)。
- **场景隔离**:矩阵主循环每个场景前把权限模式复位到 `bubble`(自动批准)
  —— tool-approval 留在 `prompt` 会让 goal-mode「无事件」、subagent
  「超时」,全是环境串扰而非产品缺陷。
- **goal-mode 补首轮 submit**:`Op::EnterGoalMode` 只挂载自校验控制器、
  不启动 turn(与 GUI `/goal` 的「先 arm 再发消息」同形,见
  `dispatchSubmission.ts`)。原场景单跑时循环永不开始;早前全矩阵里的
  PASS 是蹭了 plan-mode 收尾回合的 `turn_complete`,属假阳性。现在场景
  与 GUI 同形(enter → submit),自动续作不泄漏给后续场景(每个场景前
  复位权限模式兜底,`exit_goal_mode` 在通过路径收尾)。

### 发现(上游,待修) — 空工具结果触发 Cohere 路线 400

`zhuye-discussion` 的 `read_messages` 在邮箱为空时返回 `text: ""`,经
`zhuye-llm` OpenAI 序列化发出 `"content": ""` —— Kilo 网关 Cohere 路线直接
400(`all elements in tool_results must have the 'outputs' property
specified`;curl 探针证实同参换非空串即 200)。L6 discussion 场景稳定复现。
修复归上游(ZhuYe 仓库):工具层空结果用占位文本,或序列化层对空 content
归一化;之后按 `SUBMODULE.md` 升级。

### 变更 — submodule 接线 main（`0220677` → `321cb825`,v0.1.10 + 5）

submodule 跟踪分支显式化为 **main**（`.gitmodules` 补 `branch = main`,
与 `SUBMODULE.md` 的声明口径一致）并把 pin 前移 75 个提交（含合并;
`git rev-list --count` 口径）到 `321cb825`（v0.1.10 + 5;原 pin 是 main
的祖先,纯快进无回退）。

- **主仓 workspace 适配**：根 `Cargo.toml` 镜像 8 个新继承键
  （`zhuye-audit` / `zhuye-secrets` / `zhuye-wasm` + `sha2` / `aes-gcm` /
  `hkdf` / `wasmtime` / `wasmtime-wasi`,版本与上游逐字对齐 —— wasmtime
  锁 `=30.0.1`,与 guest 侧 wit-bindgen 0.40 同代）。
- **上游 API 断裂跟随**：`RolloutRecorder` 错误类型化（`RolloutError`,
  去 anyhow 批次）→ `recorder_guard` 两个 impl 与会话搜索回放改签名,
  gate 关闭语义不变;`build_default_m4` 不可失败化（提示词扫描失败上游
  内部降级为日志）→ `thread_factory` 主线程与 side-channel 工厂去掉
  `Result` 解包;`PermissionRule` 新增 `resource_glob` 资源维度 → 命令
  输入透传（serde default,旧线缆兼容）。
- **新能力接线**：`Op::RescanExtensions` 桥接为 `zhuye_rescan_extensions`
  命令（四方一致 + `extensions_rescanned` 事件进前端类型联合 + reducer
  toast,skills 改动不重启即生效;GUI 触发按钮待接）;思考档位 `max` /
  `ultra` 全 UI 面（`parse_effort` / Composer / `/effort` slash /
  Models 视图 / i18n;超出模型支持上限时由上游 `zhuye_llm` 能力表在发送
  前钳制,桌面只放宽档位面）;`ThinkingDelta.kind` additive 字段进前端
  payload 类型。
- **文档**:`docs/protocol-bridge.md` 补 `zhuye_rescan_extensions` 行 +
  `extensions_rescanned` 事件（§3.11）+ `thinking_delta.kind`;
  `docs/capabilities.md` 增 §3.27 审计（覆盖矩阵含 🟡 半接线项）。

### 修复 — 接线 main 的三处门禁与视觉收尾

- **lints 跨 workspace 继承**：submodule crate 的 `[lints] workspace = true`
  与 dependencies 同机制解析到**本仓库根** —— 上游新把 clippy 宽松清单
  （collapsible_if / derivable_impls 等 11 条 allow）搬进其
  `[workspace.lints]` 后，根清单只有 `all = "deny"` 基线，上游存量代码在
  L3 clippy 上误报 10+ 条。根清单镜像上游 allow 清单（deny 级性能纪律
  不继承 —— 上游 CI 自查）；`app-core` 顺手清掉 3 处 `map().unwrap_or`
  存量（`media.rs` ×2 / `tailscale.rs` ×1）。
- **Models 视图 effort 分段溢出**：5 档 × 说明文案以 flex 项内容最小
  宽度撑破容器，`ultra` 被挤出裁切。`SegmentedControl` stacked 模式允许
  换行（`min-width: 0` + `white-space: normal`），新档位文案收紧。
- **L1 静态门禁新增「lints 奇偶一致」**：子模块 `[workspace.lints.clippy]`
  的每条 allow 级键必须在根清单同名同级别镜像（`manifest-parity.mjs`
  扩展 + 自测 2 例）—— 与依赖键奇偶同款「编译前点名」。
- **视觉基线整体重生成**：chromium 缓存 11/5 重新下载 + macOS 26.5 字体
  渲染度量漂移，38 路由 × dark/light 逐字节比对全量过期（About 等纯文本
  宽度差逐像素审查确认非布局回归;Models 页差异来自上述溢出修复）。按
  「删除 `__baselines__/` 重跑、人工审查后入库」政策重生成。
- **side-channel startedAtMs 时敏断言去 flaky**：上游对同一逻辑属性
  双重打点（registry 句柄 stamp vs 协议 Started 应答重新取 `now_ms()`，
  `submission_loop.rs:1190`），毫秒翻边时差 1ms 使 L3 ipc_domains 严格
  相等断言偶发失败。测试改身份字段严格断言 + 时间戳 ≤5ms 容差，上游
  发现记入 `tests/COVERAGE.md`「上游待修」。

### 优化 — 技能驱动的三面体检（react-best-practices / rust-best-practices / code-review）

安装三个高口碑 agent skill（vercel-labs react-best-practices 878K 安装、
mattpocock code-review 862K、apollographql rust-best-practices 22K）并对
全仓跑了一遍审计,落地项:

- **Rust 性能纪律对齐上游**（Apollo 手册 + clippy perf 组）：桌面自有
  crate 与测试清零 `map().unwrap_or*`（22 处 → `map_or`/`map_or_else`）、
  冗余克隆（10 处:含 `workspace()`/`current_model()` 已返回 owned 的
  二次克隆、闭包内局部多余 clone、`json!` 改 `as_str` 借用）、多余
  `collect`（改 `any` 短路）。现在桌面代码在 `-D perf -D redundant_clone
  -D needless_collect -D map_unwrap_or` 下与上游同纪律零告警。
- **code-review 双轴发现修复**（Standards 轴）：
  `protocol-bridge.md` 的 `zhuye_get_effort` 行更新真实位置与档位;
  `SUBMODULE.md` 过时的 `app-core/src/paths.rs` 表述改为
  `zhuye_config::paths`;`thread_factory` side-driver 处重复的
  registry lock+expect 改复用同函数已取的 Arc;`strip_exit_marker`
  被外层 guard 蕴含的不可达死分支删除;`list_shell_sessions` 中间人
  转发删除(与其余 shell 命令同款直通 `shell_sessions`)。
- **code-review 双轴发现修复**（Spec 轴）：CHANGELOG/CAPABILITIES 的
  pin 前移数字 44 → 实测 75(`rev-list` 含合并口径);effort 档位条目
  注明钳制发生在上游 `zhuye_llm` 能力表(桌面只放宽档位面)。
- **Speculative Generality 清理**（smell 基线）：store 的
  `sideChannels.lastSnapshot/revision` 投影无生产消费方(唯一视图
  SideChannelView 走 agentEventBus + react-query),字段、reducer case
  写入与空态全部删除;reducer 保留三个 case 返回空 patch 维护穷尽性
  守卫,测试改为断言「事件不写状态」。
- **React 审计结论**（vercel 规则 70 条）：窄 selector、无内联组件、
  无非被动滚动监听、惰性初始化齐备 —— 无高价值低风险剩余项,不为改
  而改;`@/utils/commands` 兼容桶导入仅 3 处且 ESM 生产构建摇树消除,
  仓库标准已定为兼容形态,保持。

### 优化 — Rust + Tauri 技能落地（dchuk tauri 39 技能系列 / ecc rust-testing）

第二轮技能发现:tauri 侧选定 dchuk/claude-code-tauri-skills（36 星但
39 技能的完整 Tauri v2 系列,远超同领域其它候选）与 affaan-m/ecc
（29.9 万星,活跃维护）的 rust-testing;低信誉候选（nodnarbnitram 17 星
等）按 find-skills 质量门跳过。github.com:443 中断期间改走
api.github.com 手工落盘（与 CLI 同布局）。落地项:

- **macOS 签名授权**（tauri-macos-distribution 技能）:新增
  `src-tauri/Entitlements.plist` 并接入 `tauri.conf.json`。刻意**不启
  用** App Store 沙箱（终端 spawn 任意用户进程是产品核心能力）、不加
  JIT/库校验例外（WKWebView JIT 在 Apple 签名的独立进程）—— 文件内
  注释逐条说明取舍。产物门禁同步补强:codesign 校验新增**授权已嵌入
  签名**断言（此前只验封印,授权缺失验不出 —— code-review Spec 轴
  抓出的证据缺口）,重新打包后产物层 8/8（含启动冒烟）通过。
- **属性测试**（rust-testing 技能,`proptest` 进 dev 依赖）:两个桌面
  自有纯函数 + 一个上游函数的消费契约,锁无穷输入面 ——
  `strip_exit_marker`（追加一行标记必精确还原 + 任意输出不 panic;
  **幂等性经论证不属契约**:强剥多行会吞用户 echo 的形似标记行,注释
  留证）、`build_snippet`（任意字符边界不 panic + 折叠语义）、
  `derive_title` 消费契约（单行/≤48+`…`/无首尾空白/空白输入必 None;
  实现在上游,桌面只锁消费端可见形状）。策略用 `any::<String>()` 全域
  生成（含换行/控制字符）—— 正则 `".*"` 的 `.` 不匹配换行,「任意」
  会名不符实（code-review 双轴复核抓出后修正）。lib 测试含属性用例
  全绿,并以 `PROPTEST_CASES=2048` 加压复跑通过。
- **CSP / capabilities 差距审计**（tauri-csp / tauri-capabilities 技能
  对照）:现有 CSP 与技能推荐形态逐项一致,`main.json` 权能已是最小
  显式集 —— 无需改动,M1.1 的安全基线仍然成立。
- **tauri-testing 技能对照**:WebDriver 平台表与仓库 L5 实现逐字一致
  （macOS 无 WKWebView 桥是官方口径）;mockIPC 弱于自建 fakeBackend
  （188 命令 + 线格式契约样本），不引入。

### 测试 — 技能批次全量验证 + 双轴复核修复

以全部在案技能跑完整门禁（L1–L6 全开,含启动冒烟与实模型）,并用
code-review 双轴子代理复核技能批次自身。落地修复:

- **属性测试策略修正**（Standards 轴）:proptest 正则 `".*"` 的 `.`
  不匹配换行 —— 「任意 UTF-8/CRLF」名不符实。三处策略改
  `any::<String>()` 全域生成,`PROPTEST_CASES=1024/2048` 加压复跑通过;
  块注释与实现同步（性质条数、幂等否决自证不再矛盾）。
- **产物门禁补授权断言**（Spec 轴证据缺口）:`check_codesign` 新增
  `codesign -d --entitlements` 断言 —— 此前只验封印完整性,Entitlements
  接线缺失要等到公证/上架才炸;现在签名里没授权 blob 直接判失败
  （本地 8/8 复跑通过）。
- **L6 tool-call 预算内不收敛分类**（实测新形态）:免费模型 6 次工具
  调用全部配对、输出到达,但回合在预算内不收口 —— 机械健康的证据
  齐全时应判模型行为（与 tool-approval 12 条上限同教义）:中断收摊 +
  Skipped 带证据摘要;无配对证据的超时仍 Fail。
- **CHANGELOG 措辞对齐实际**:「三个桌面自有纯函数」→「两个自有 +
  上游 derive_title 消费契约」;codesign 验证由流程声称改为门禁固化。

### 测试 — 技能驱动的门禁脚本补强（rust-testing / tauri-testing 落地）

对**测试脚本本身**（分层门禁 shell）按技能补强,四处:

- **自测编排缺口闭合**（最大一处）:`manifest-parity` /
  `submodule-status` / `analyzer-status` 三个 `*.test.sh` 此前只有文档
  提及、**从无执行入口**。L1 新增「门禁自测脚本」用例全量执行,目录内
  新增自测自动纳管。首跑即抓出**无限递归**:analyzer-status /
  submodule-status 内部会再跑一遍 run.sh（受控夹具）→ 自测块 → 再跑
  run.sh 套娃卡死。护栏:执行自测时注入 `RUN_SELFTESTS=0`,子进程
  run.sh 跳过自测用例 —— 按构造消除,未来自测内嵌 run.sh 也安全。
- **codesign 授权断言抽 lib + 自测**（L4 8→9 用例):断言抽到
  `artifact/lib.sh`,新增 `codesign-entitlements.test.sh` 用 PATH 垫片
  伪造 codesign 四形态(嵌入/无授权/空输出/目标缺失)—— 自测跑生产
  同一份函数,与 L3 夹具驱动生产命令表同一道理。
- **doc-test 绊网**（L3 4→6 用例之一):`cargo test --workspace --doc`
  —— `--all-targets` 不含 doctest(cargo 行为),`///` 示例从没人跑;
  当前基线 0 例,写了示例门禁自动开始验。
- **llvm-cov 行覆盖报告**（rust-testing Test Coverage;报告型无门槛):
  装了 `cargo-llvm-cov` 才跑,数字进审查报告。首测**行覆盖 86.55%**
  (83,046 行;技能基准 General code 80%+)。
- CI 对照(tauri-testing CI Integration):仓库 CI 已含 tauri-driver /
  xvfb / E2E_REQUIRED 全套,无缺口。

验证:L1 23 ✓(含自测编排) · L3 6 ✓(3342 用例 + doc-test + 覆盖报告)
· L4 9 ✓(含 codesign 自测,启动冒烟)。

### 变更 — submodule 接线 main `321cb825` → `54c8a001`(v0.1.11)

上游 7 个提交(含合并):版本 bump **v0.1.11** 四处同步;上游同步落地
proptest / 覆盖率基线(桌面此前两轮已先行,本轮消费其 `proptest` 继承
键——parity 门禁在编译前点名,补到根清单);协议/运行时 API 零变化,
桌面无适配。bump 后全量门禁(L1–L6,含启动冒烟 + 实模型)复跑:
L1–L5 全绿(能力矩阵新鲜度棘轮按设计拦下未更新的 §3.27 sha,补
§3.28 后过);L6 实模型 14 passed / 2 failed / 2 skipped ——
discussion 为预记录上游缺陷(Cohere 400);tool-approval 本轮出现
批准后不收敛变体,按 tool-call 同教义补分类:至少一条批准-执行链
已验证 → 中断收摊 + Skipped,零批准超时仍 Fail。

### 修复 — Windows 平台批次（编辑器/终端/Git 面板首次全链路可用）

- **引擎 submodule 接线 v0.1.13 正式版**：上游 safe_write 原子改名改走 NT 层
  `NtSetInformationFile`（Win32 封装层整体拒绝非 NULL RootDirectory，code 87
  真根因），并按 Windows「不能替换仍有打开句柄的文件」约束在改名前释放旧
  目标句柄 —— 写入/编辑/plan 落盘与 GUI 文件保存在 Windows 上自此修通。
- **文件树路径分隔符**：FileTree 的 basename/parentDir 只按 `/` 切分，Windows
  上 `\` 分隔路径导致目录树整体退化成平铺、data-testid 带盘符全路径；改为双
  分隔符取最右。FilesView 同名 basename（加载态文件名）一并修。
- **e2e（Windows）**：显式关闭 OS 沙箱并打开基座文档化的不可信豁免口
  （仅 e2e 进程）—— e2e 验「审批 → 执行 → 落盘」链而非沙箱本身；编辑器保存
  断言改为轮询磁盘内容 + 失败取证（截图 + body 转储）。Windows 真窗口 e2e
  自引入起首次全绿。
- **依赖**：quinn-udp 0.5.15 → 0.5.16（RUSTSEC-2026-0538）。
- **保存链路加固**：atomic_write 的替换改名在 Windows 上对 ERROR_ACCESS_DENIED
  做短窗口重试（杀毒实时扫描/索引器短暂持有目标的竞态）。

## 0.0.2 — 2026-11-03

跨平台安装包修复版：macOS DMG 里的 app 自 v0.0.1 起缺 bundle 封印，
Gatekeeper 对下载的包直接判「已损坏」。同时首批应用 logo（金鸡望月 +
莲花烛火）随包分发。

### 修复 — 窗口冒烟驱动启动竞态

- v0.0.1 tag 门禁实测翻车：`tauri-driver` 后台启动后 `run.sh` 没有任何就绪等待，vitest 首连撞上端口绑定窗口直接 `ECONNREFUSED`（此前多轮全绿纯属运气）。现在启动后轮询 4444 端口（`/dev/tcp` 探测，零外部依赖），最多 30 秒；驱动进程死掉立即短路；未就绪时判失败并回显驱动日志。三种路径（未监听 / 进程死 / 已监听）本地实测。

### 修复 — DMG 内 .app 无 bundle 封印，下载后 Gatekeeper 判「已损坏」

v0.0.1 的 macOS 安装包挂载后，包内 `ZhuYe.app` 的签名状态是
`flags=adhoc,linker-signed / Info.plist=not bound / Sealed Resources=none`
—— bundle 级封印（`_CodeSignature/CodeResources`）完全缺失，`codesign --verify
--deep --strict` 报 "code has no resources but signature indicates they must be
present"。下载的 app 带隔离标记，Gatekeeper 对封印无效的包直接判
**「已损坏，无法打开，移到废纸篓」**。三处叠加导致：

- **封印时序错误（根因）**：`tauri build --bundles app,dmg` 一次调用里 DMG
  由**当时的** `.app` 打出；build.sh 的 `codesign --force --deep --sign -`
  兜底循环跑在构建结束之后 —— 只救了散装 `.app`，永远救不了已打好的 DMG。
  现改为 `tauri.conf.json` 的 `bundle.macOS.signingIdentity: "-"`，bundler
  在打包期（DMG 创建之前）封印，宿主与交叉构建同路径。
- **产物审查放水**：L4 的签名检查用 `codesign -dv`（显示动词，主二进制有
  链接器 ad-hoc 签名即过）且只审散装 `.app`。现改用 `codesign --verify
  --deep --strict` 验封印有效性，并新增挂载 DMG 验包内 `.app` 封印的用例
  —— 审「真正发出去的形态」。
- **README 补安装说明**：ad-hoc 包无开发者身份，Gatekeeper 的「已损坏」
  提示是系统策略，`xattr -cr /Applications/ZhuYe.app` 后即可正常打开。

### 变更 — 采用 logo.png 作为跨平台统一应用 logo

- 以仓库根 `logo.png`（1254×1254，金鸡望月 + 莲花烛火）为唯一源图，`pnpm tauri icon` 全量重生成 `src-tauri/icons/`：`icon.icns`（macOS Dock/Finder——此前缺失，bundle 图标表里没有任何 `.icns` 项）、`icon.ico`（Windows）、`32x32/128x128/128x128@2x/256x256/icon.png`（Linux hicolor / AppImage）。`bundle.icon` 补 `icon.icns` 与 `128x128@2x.png` 两项。
- 托盘 `icon32.png` 改为从 logo 派生的模板 glyph：按亮度抠掉深底生成 alpha + 反预乘恢复色彩 + 紧裁剪，`icon_as_template(true)` 下菜单栏随深/亮色主题自动着色（路径不变，`include_bytes!` 零代码改动）。
- 前端 favicon 落地：`index.html` 一直引用 `/tauri-icon.png` 但该文件从不存在（无 `public/` 目录），新增 `public/tauri-icon.png`（512×512）补上悬空引用。
- 清理 `tauri icon` 顺带产出的无消费方资产（UWP `Square*Logo.png`/`StoreLogo.png`、`android/`、`ios/`、未引用的 `64x64.png`）——本仓库打包目标只有 app/dmg/msi/deb/appimage。

## 0.0.1 — 2026-11-02

首个 tag 发布（`v0.0.1`），跨平台安装包由 GitHub Actions 自动构建：
macOS arm64 / x86_64（.dmg）、Linux（.deb / .AppImage）、Windows（.msi）。
发布流水线（`release.yml`）在构建前先跑完整发布门禁（L1 静态审查 + L2 前端 +
L3 真后端 + L5 真窗口 e2e），产物审查通过才出包，审查报告随发布附件。

### 修复 — GitHub CI 全线失败（submodule 指针回退 / Node 20 / 缓存路径）

- **submodule 指针回退**：路径安全批次（`53d62c1f`，14 个 commit）此前只存在于本地分支、从未推到上游，随后一次 GUI git 工具提交把指针退回上游 `main`（`ff2c51e`），桌面侧 `title_commit.rs` 依赖的 `zhuye_rollout::index::write_session_sidecar` 随之消失，clippy / test 三平台全部编译失败。现把该批次 rebase 到上游 `main`（0.1.8，`4deeeea3`）之上（零冲突，`cargo metadata --locked` 通过）并推到上游，submodule 钉住 `d063a5f`——CI 从此能拉到它。
- **前端测试 worker 启动即崩**：npm audit 修复把 `jsdom` 升到 30，其依赖 `undici@8` 要求 Node ≥ 22.19（`decompress.js` 用到 zstd zlib API），CI 的 Node 20（2026-04 已 EOL）上 125 个 fork worker 全部启动失败。`ci.yml` / `release.yml` 统一升到 Node 24（与本地开发一致），`package.json` 补 `engines.node >= 22.19.0` 让需求显式化。
- **static-audit 假失败**：该 job 配了 `cache: pnpm` 却从不 `pnpm install`，pnpm store 不存在时 `setup-node` 的 post 步骤以 "Path Validation Error" 判失败，把 21/21 通过的审查结果拖成红色。静态层只用 node 内置模块，去掉 pnpm 与缓存配置。
- **升级适配 — `[active] bundled_skills`**：上游 0.1.8 把 15 个内置编码 skill 改为**默认关闭**（`m4_bootstrap` 只在开关为 true 时 `merge_bundled`）。`zhuye_list_skills` 同按此开关决定是否列出内置技能，否则 GUI 会列出 agent 根本没加载、`load_skill` 也激活不了的技能；设置页 `[active]` 节补对应布尔开关（含 zh-CN / en 文案）。
- `docs/capabilities.md` 审计基线更新为 `d063a5f`。

### 修复 — release.yml 全平台打包从未跑通的两个潜在 bug

`release.yml`（macOS arm64 / x86_64 + Linux deb / AppImage + Windows msi）此前从未被触发过，静态审查与首次真跑发现四处一旦跑必失败的问题：

- **`webkit2gtk-driver` 在 ubuntu-latest 上消失**（首次触发实测）：ubuntu-latest 自 2026-10-19 起迁到 Ubuntu 26，L5 真窗口冒烟依赖的 `webkit2gtk-driver` 在 26 里已无安装候选，gate 的 apt 步骤退出 100。gate job 固定为 `ubuntu-24.04`（noble 仍有该包），发布门禁用可复现的已知环境。
- **e2e 层依赖缺失**（第二次首跑实测，`E2E_REQUIRED=1` 如实判死）：视觉回归的 Playwright 浏览器二进制从未安装（playwright-core 免 postinstall 下载）——gate 补 `playwright-core install --with-deps chromium`（必须走仓库内 playwright-core，浏览器 revision 与驱动绑定）；窗口冒烟的 `selenium-webdriver` 从未声明进 `package.json`（该测试在任何机器上都从未真正跑过：macOS 设计上跳过，Linux 首跑即 import 失败）——补进 devDependencies（4.52.0）。
- **窗口冒烟测试对着不存在的 API 写**（第三次首跑实测，selenium 装上后即 `TypeError`）：`webdriver` 不是 selenium-webdriver 的命名导出，`Session.create` / `byCss().waitUntilVisible()` 均不存在——从未有机器真正运行过它（tsconfig 只含 `src`，typecheck 也罩不到 tests/）。按真实 4.x API 重写（`Builder().usingServer().withCapabilities().build()` / `By` / `until.elementLocated` / `driver.takeScreenshot`），并补 `@types/selenium-webdriver`。
- **视觉基线与 runner 渲染字节级不一致**（同一轮实测，全部路由挂）：基线在 dev 机（macOS）生成，Chromium 跨平台字体栅化必然不同，字节比对跨平台无意义。`release.yml` 增加 `workflow_dispatch` 输入 `visual_update`：在 runner 上重生成全部基线并上传 `visual-baselines` artifact，人工审查后入库——基线从此以发布环境的渲染为准（74 张已重生成入库）。
- **窗口冒烟：tauri-driver 没跑在 xvfb 下**（第四轮实测，会话 60s 永远 ready 不了）：tauri-driver 派生的 WebKitWebDriver→应用需要 `DISPLAY` 开窗口，旧实现只把 vitest（HTTP 客户端，无需显示）包进 xvfb，注释与实现相反。驱动改为自身跑在 `xvfb-run` 下 + `WEBKIT_DISABLE_COMPOSITING_MODE=1`（CI 无 GPU，合成器走软件渲染）+ `setsid` 独立进程组收尾整组击杀（防孤儿 driver 占 4444 端口）；`beforeAll` 超时 60s→120s（冷启动 debug 二进制 + 软件渲染首帧偏慢）。
- **release-review artifact 永远为空**（同一轮实测）：`.test-results` 是隐藏目录，upload-artifact v4.4 起默认排除隐藏文件/目录（显式路径也不行），tag 发布时 release job 会因取不到报告而 `fail_on_unmatched_files` 失败——补 `include-hidden-files: true`。
- **窗口冒烟壳层断言竞态**（第五轮实测，会话已建立、3 用例过 2）：`body` 自 index.html 起就存在，React 首次提交前单发 `findElement` 查侧栏会竞态 `NoSuchElement`——改为 `until.elementLocated('[data-testid="shell-sidebar"]')` 等待壳层真实挂载（应用自身测试同款钩子）；窗口截图纳入 release-review artifact 便于失败诊断。
- **Linux 构建缺链接期开发库**（第七轮实测，gate 全绿后首个 build job）：`libspa-sys` 的 build.rs 要 pkg-config 找到 `libpipewire-0.3`（xcap 截屏链），release.yml 的 Linux 构建清单只有运行时依赖（deb.depends 口径）——补齐与 ci.yml clippy/test 同一批的链接期库（pipewire/alsa/gbm/drm/egl/wayland）。
- **macOS 交叉构建产物未签名**（同一轮实测：arm64 宿主构建过签名检查、x86_64 交叉构建挂）：tauri-bundler 在未配置身份时不做 bundle 级签名，宿主产物靠链接器顺手落的 ad-hoc 内嵌签名通过 `codesign -dv`，交叉编译时链接器连这个都不落。build.sh 构建后对全部 `.app` 显式 `codesign --force --deep --sign -` 封印（幂等；本机实测由 `linker-signed / Info.plist=not bound` 变为正式 bundle 封印）。正式分发（Developer ID + 公证）另行传 `SIGNING_IDENTITY`。
- **Linux 构建基线必须提到 24.04**（第八轮实测，补齐开发库后暴露下一层）：`xcap 0.9` 在 Linux 硬依赖 `pipewire 0.10`（无 feature 可关），而 `libspa 0.10` 生成的绑定要 SPA 0.3.65+ 的 API（`spa_meta_first` / `spa_meta_region_is_valid` / `spa_video_info_raw.flags`）。ubuntu-22.04 只有 pipewire 0.3.48，头文件直接编不过（7 个 E0425/E0560/E0308）；24.04 是 1.0.5，满足。Linux 构建 job 改 `ubuntu-24.04`（glibc 2.39 仍是当前主流桌面发行版基线）。
- **Linux 产物审查同样挂死**（第九轮实测，审查跑 27 分钟未归）：`.AppImage --appimage-extract` 在无 `/dev/fuse` 的 CI 上默认路径会阻塞，且输出被 `>/dev/null 2>&1` 吞掉、无超时。改为 `APPIMAGE_EXTRACT_AND_RUN=1`（强制内嵌 squashfs 离线解包，不试 FUSE）+ 180s 看门狗；失败时回显解包日志尾部（原先全静默）。
- **Windows 产物审查无限挂死**（同一轮实测，MSI 已产出、审查步骤挂 30+ 分钟后手动取消）：`msiexec /a` 管理解包在 CI 上偶发等死。`check_msi` 重构为双路径：msiexec 带看门狗（180s，`run_with_timeout`）；超时/失败自动降级为 `WindowsInstaller.Installer` COM 只读表查询（Property 表 ProductVersion + File 表确认主 exe，不执行安装序列、不碰服务、不会挂）。
- **调试二进制加载的是 WebKit 错误页**（第六轮实拍截图："Could not connect to localhost: Connection refused"）：debug 构建按 `devUrl`（localhost:5173）加载前端、没有内嵌资源，而窗口冒烟从未起过 vite——应用从未真正渲染过。run.sh 现在先起 `pnpm dev` 并轮询就绪（30s）再建会话，套件结束统一收掉 vite 进程。

- **"Locate artifacts" 四个 job 全挂**：`find target/release/bundle target/*/release/bundle` 在 `set -euo pipefail` 下，只要任一路径不存在 `find` 就以非零码退出——宿主构建没有 `target/*/release/bundle`，交叉构建没有 `target/release/bundle`，两种布局都踩。现只把**存在**的根交给 `find`，一个都没有时以 `::error::` 显式失败；顺带删掉 `-type f -name '*.app'` 这个永远匹配不到的死模式（`.app` 是目录，macOS 交付物是 `.dmg`）。
- **macos-14 runner 退役**：`macos-14` 于 2026-11-02 完全退役（actions/runner-images#13518），release.yml 两个 macOS job 触发即报「no runner available」。固定为 `macos-15`（不用会漂移到 macos-26 的 `macos-latest`，避免包内 SDK/工具链版本漂移）；arm64 → x86_64 目标交叉不受影响。
- **macos-x86_64 产物审查误判**：`tests/lib.sh` 的 `DIST_DIR` 默认 `target/release/bundle`，交叉编译产物在 `target/x86_64-apple-darwin/release/bundle`，`ARTIFACT_REQUIRED=1` 下会以「发布产物存在 FAIL」终止。"Audit release artifact" 步骤现按 `matrix.target` 传 `DIST_DIR`。

### 修复 — 核心文件工具路径竞态

- 升级 `@tanstack/react-router`，同步引入修复后的 `seroval`，清除 npm audit 报告的 1 个 critical 和 4 个 high 漏洞。
- 升级 `quinn-proto`、`rustls`、`rustls-webpki`、`webpki-root-certs`、`webpki-roots` 和 `tokio`，消除 RustSec 报告的 12 个漏洞；`cargo audit` 现在无漏洞告警，仅保留 4 个上游未维护依赖的提醒。
- 更新开发依赖并锁定受影响的传递依赖版本；`pnpm audit` 现在在依赖和开发依赖中均无已知漏洞。
- submodule 从上游 `ff2c51e` 补入本地路径安全修复：`read` 与 LSP 文档同步使用固定只读句柄，`write` / `edit` 固定父目录并经私有暂存目录原子替换。路径检查后替换目录项或符号链接不再把读写导向工作区外；预置同名临时文件无法覆盖外部文件。
- `plan_write`、`notebook_edit` 和 `image_view` 也改用固定文件/目录句柄：Plan mode 的自动写入不能通过替换 plan 目录或目标文件逃出工作区；notebook 保存使用安全替换；图片大小限制在同一句柄上执行。
- 附件图片读取在同一文件句柄上执行大小限制和内容读取；文件在检查后被追加时不会生成超大 IPC 载荷。
- Agent 定义更新和子代理 spec 保存改为原子替换，进程中断不会留下半截定义或 spec 文件。
- 记忆条目更新改为原子替换，进程中断不会截断 `MEMORY.md`；既有 expectedValue 并发保护保持不变。
- 图片处理输出先完整写入同目录临时文件并同步，再原子替换目标；编码失败不会截断已有输出。
- 会话名称和 AI 标题 sidecar 写入改用上游固定目录句柄、`O_NOFOLLOW` 临时文件和 inode 校验；检查后替换 sidecar 路径不会再写入外部文件。
- 任务列表 ID 在 TaskManager 边界统一校验；`../`、绝对路径和路径分隔符不能再让任务存储或输出文件逃出任务目录。
- 模型清单和连通性测试响应体加入大小上限，流式读取超限时立即报错；错误配置指向超大响应不再耗尽内存。
- 会话列表标题精化改为逐行读取 JSONL，并在找到首条用户消息后停止；超大历史会话不再为了派生标题整体载入内存。
- 更新检查解析前校验 release manifest 大小；错误更新源返回超大响应不再耗尽内存。
- 权限规则写入增加同目录锁文件的跨进程排他锁；GUI 与 CLI 并发追加规则不再互相覆盖。
- 任务产出读取限制为 1 MiB，并标记是否截断；超大交付物不再直接塞入模型上下文或前端 IPC 载荷。
- 终止终端会话后补发 `exit` 事件，前端不再把已杀掉的 shell 显示为仍在运行。
- 写入保留原文件的权限位、owner/group、ACL 和扩展属性；只读目标返回权限错误。写入失败保留原文件并清理本次暂存内容。`read` 在同一句柄上执行二进制嗅探、大小上限和内容读取，文件检查后增长不再绕过上限。
- 验证覆盖上游 `zhuye-tools` 单测、`read_before_edit` 端到端测试、`zhuye-lsp` 路径与目录替换单测、mock LSP server 集成测试；桌面端 `pnpm typecheck`、Rust 编译、全桌面测试和全目标 Clippy 通过。

### 变更 — 品牌更名烛夜（ZhuYe）

- 对齐上游 submodule 的更名：用户可见品牌全部改为烛夜 / ZhuYe——`productName` 改为 `ZhuYe`（bundle 产物 `ZhuYe.app` / `ZhuYe.dmg` / `ZhuYe.msi` / `zhuye.deb` / `ZhuYe.AppImage`），窗口标题与页面标题「烛夜 ZhuYe」，托盘 tooltip、i18n 文案（应用名 / 欢迎语 / 输入器占位 / 关于页 / 通知）按语言分别使用「烛夜」（zh-CN）与「ZhuYe」（en）；bundle 描述与版权、Cargo 包描述、安装/构建脚本与全部文档同步。上游 CLI 命令引用统一为 `zhuye …`（usage / traces 页与用户指南）。
- 内部标识（Tauri 命令名、crate/二进制名、环境变量、i18n key、bundle identifier）未随本轮品牌更名改动，保护既有用户数据目录。
- 联动修复：`scripts/install.sh` 安装 `ZhuYe.app`；`tests/artifact/run.sh` 的 MSI 解包检查增加 `ZhuYe*.exe` 模式；i18n 单测断言同步更新。

### 变更 — submodule 基准切到上游 main（0.1.7）

- 主仓库不再依赖本地派生的 `zhuye-paths` crate 与 `zhuye-compat` feature（上游没有这两者）。数据目录改用上游自己的口径：用户级 `$ZHUYE_HOME` > `$HOME/.zhuye`，工作区级 `<workspace>/.zhuye/`；路径解析集中在新增的 `app-core/src/paths.rs`，桌面自有状态文件与核心读写同一个根。会话归档从 `zhuye_rollout` 的 sessions 根派生（rollout 只认 `$HOME`），保证与活跃会话树同级。
- OS 沙箱的进程级逃生口改读 `ZHUYE_SANDBOX_OS_LEVEL`（核心实际使用的名字），与上游文档口径一致 —— 变量名错位会导致用户设了变量、运行时照旧，状态栏却按另一个变量的值显示。
- 上游删掉的两个 API 在桌面侧补齐等价实现：`state/permissions.rs` 的 failsafe resolver 保住「读不到规则就要求审批、用户级规则位置不可用时不自动放行」；`mcp.rs` 用 `register_if_absent_with_floor` + `get`/`Arc::ptr_eq` 实现按句柄注销，停止某个 MCP 服务不会删掉别人顶替上来的同名工具。
- `persistence::write_atomic` 成为桌面状态文件唯一的写入口：配置保存、钩子启停偏好、审批白名单、pipeline 配置都走它（原先 `config.rs` 与 `hook_store.rs` 各有一份近似实现）。只读目标现在一律报权限错误，不再被重命名静默覆盖。

### 修复 — 落盘原子性、目录沙盒与审计日志

- `zhuye_write_file` 改为同目录临时文件 + 原子替换，保留原文件权限位；写入失败清理本次临时文件，只读目标不再被静默解锁覆盖。编辑器保存中途被杀不会留下半截文件。
- `zhuye_list_dir` 与 `zhuye_search_files` 现在要求解析后的路径落在工作区内，与读写命令同一规则。此前两者接受任意绝对路径：目录列表可枚举工作区外文件名，搜索命中还会把匹配行的内容带进结果。新增 L3 用例 `listing_and_searching_outside_the_workspace_is_rejected`。
- Activity 审计日志逐条 flush：`BufWriter` 只在缓冲区满或轮转时落盘，进程退出会丢掉最近的记录（与文档所称「同步完成」不符）。轮转备份同时改用不被占用的名字，同一秒内二次轮转不再覆盖上一份。
- 审批白名单文件损坏时不再被静默当成空表：`zhuye_load_allowlist` / `zhuye_check_allowlist` 返回错误，避免下一次整体保存把用户已有规则清零。
- 用户级权限文件（`~/.zhuye/permissions.toml`）只读时，`zhuye_add_permission_rule` 返回权限错误并原样保留文件：核心 store 的临时文件替换只查目录权限，只读位拦不住它，命令层在落盘前显式确认目标可写（与 `persistence::write_atomic` 同一口径）。


### 修复 — 文件、会话与交互稳定性

- LSP 工具的路径校验走 `resolve_sandbox_path`：绝对 / 相对路径都在 canonicalize 后要求落在工作区内。
- 更新活跃 Agent 时保留其他桌面偏好；偏好文件损坏或写入失败时保留原文件和当前 Agent。
- 最近工作区历史读取失败时显示错误并保留原文件；更新历史时先写完整临时文件再替换，避免写入失败截断数据。
- 数据目录以 submodule 为准：用户级 `$ZHUYE_HOME` > `$HOME/.zhuye`，工作区级 `<workspace>/.zhuye/`。路径解析集中在 `app-core/src/paths.rs`，桌面自有状态文件（偏好 / 工作区历史 / 钩子启停 / 白名单 / agent 与子代理定义 / 技能 / 权限规则 / 导出）不再自拼目录名；会话归档从 `zhuye_rollout` 的 sessions 根派生，与活跃会话树同级。
- 协议类型生成失败时保留已有生成文件，并清理本次使用的临时文件。
- 用户权限目录不可用时仍装载配置和项目拒绝规则；其他权限状态无法确认时要求审批。
- 权限文件读取或解析失败时在设置中显示出错作用域，避免将无法读取的规则误报为没有配置。
- 审批弹窗保存永久 Bash 规则时转义 glob 元字符，不再把命令本身的通配符误作权限通配符；无法精确表达的复合命令不提供永久授权入口。保存期间禁止其他审批操作。
- 停止 MCP 服务时只移除该服务实际注册且尚未被替换的工具，保留发生名称冲突的其他工具。
- 手动重命名与会话删除、归档、恢复及标题落盘串行化，避免并发文件操作交错。
- 异步生成会话标题完成后重新检查会话和手动名称，避免会话已删除、归档或内容变化时写入过期标题。
- Fork 会话与父会话删除、归档协调，避免 fork 尾部追加记录重新创建已移走的父文件。
- 恢复归档与会话切换串行化，并阻止向同 ID 的活动会话移入未加载的历史记录。
- 删除或归档会话前停止相关录制器并等待在途写入，取消当前会话，防止旧线程重新写出已删除或归档的记录；操作失败时尝试恢复活动会话。
- 批量清空会话前强制读取最新列表，避免使用缓存中的旧列表确认和删除。
- 命令面板批量清空会话时复用单会话删除流程，清理置顶并在删除当前会话后返回新对话。
- 批量清空会话时准确报告成功数量和删除失败原因，读取列表失败不再静默；导出和配置保存错误也显示后端原因。
- JSON 和 Markdown 会话导出先完整写入临时文件再替换目标，避免写入失败截断已有导出或跟随目标符号链接；修正检查点的 Markdown 格式。
- 保存或删除知识库内容后刷新页面计数和搜索结果，避免界面继续显示旧数据。
- 编辑知识库页面时检测原内容变化或删除，并保留未保存的草稿；同一管理器中的写操作串行化。
- 知识库目录或页面读取失败时返回错误，避免列表和搜索误报为空或不完整。
- 知识库创建、删除、读取和搜索失败时显示错误原因，创建期间保护输入，保存失败时展示后端原因。
- 新建知识库页面或另存为其他名称时采用独占创建，避免覆盖同名页面。
- Unix 下替换知识库页面时限制临时文件权限，避免写入时继承的 ACL 扩大访问范围。
- Unix 下原子保存知识库页面时保留原文件所有者和组；无法保留时返回错误并保留原文件。
- Unix 下保存知识库页面前检查文件写权限，避免通过目录重命名覆盖只读页面。
- 知识库描述以安全的字符串格式保存，多行、引号、空白和其他特殊字符可在列表中完整还原。
- 动态模型发现失败后保存相同配置会重新尝试，并保留旧模型及其服务注册表供切换会话使用；切换服务地址或凭据时刷新模型清单缓存，避免沿用旧服务的模型。
- 配置重载的插件、模型发现和会话重绑错误分别保留，某一项恢复时不会掩盖其他尚未解决的问题。
- 配置保存改为先完整写入临时文件再替换，避免写入失败截断现有配置，并保留配置文件权限和符号链接目标。
- Autopilot 配置和历史无法读取或格式损坏时显示错误；追加历史不再覆盖损坏的原文件。
- Autopilot 页面明确标示自动任务执行尚未接入，避免将已保存配置误认为正在调度。
- Autopilot 配置和历史使用临时文件替换，运行记录追加在同一管理器内串行化，避免写入失败或并发追加丢失数据。
- 侧通道终态不会被迟到的回调覆盖，结束耗时保持稳定，ID 冲突不会覆盖已有记录。
- 侧通道页面说明当前只创建注册条目，实际 agent 执行尚未接入。
- 侧通道操作提示显示完整 ID，并正确展示后端返回的错误消息。
- 静态审查正确列出分析器发现的各项失败，且不再把命令包装的测试文件当成生产模块；命令面扫描改为递归，领域子目录（如 `commands/files/image.rs`）里的命令体不再被漏计。
- 发布门禁的 `VISUAL_UPDATE=1` 基线重生成此前删除的是不存在的 `tests/e2e/__baselines__` 目录，从未生效；改指真实基线目录 `tests/visual/__baselines__`，视觉基线得以随品牌更名重生成。
- 发布门禁正确解析子模块状态标记，并检查已暂存和未暂存的子模块变更。
- 重新安装调度器时保留任务 ID、启停状态和触发时间；更新无效 cron 表达式时返回解析错误。
- 定时任务页面正确报告操作错误和已删除状态，避免重复提交，并说明 UTC 计划和进程退出后的任务丢失。
- 同一秒内或并发执行的 `/dream` 会生成独立知识库页面，避免覆盖已有洞察；并发创建同名知识库只允许一次成功。
- KMS 领域层拒绝路径穿越名称，并在读写、列举和搜索时跳过或拒绝已有的外部符号链接。
- Unix 上的 KMS 页面读写使用不跟随符号链接的目录句柄，避免路径检查后目录被替换时读写外部文件。
- Unix 上的 KMS 知识库列表、页面列表及搜索通过目录句柄遍历，避免并发替换目录时读取外部内容。
- Unix 上创建和删除 KMS 知识库时使用目录句柄，避免并发替换路径使初始化或递归删除跟随外部链接。
- KMS 领域层识别 Windows 重解析点并拒绝设备名、备用数据流等特殊名称，命令层复用同一校验。
- Windows 上的 KMS 页面读写固定父目录句柄，打开页面后检查重解析点，避免检查后替换路径造成外部读写。
- Windows 上的 KMS 知识库列表、页面列表和搜索固定目录句柄，并在读取页面前检查重解析点。
- Windows 上创建和删除 KMS 知识库时固定根目录，并使用不跟随重解析点的递归删除。
- KMS 页面编辑往返保留原有 frontmatter，保存期间固定目标知识库并保留失败草稿。
- Unix 上保存 KMS 页面先写入并同步临时文件，再原子替换或独占创建，写入失败不会截断旧页面。
- Windows 上保存 KMS 页面先写入并同步临时文件，再替换或独占创建，写入失败时保留旧页面。
- macOS 上原子替换 KMS 页面时复制原文件的 ACL 和扩展属性；复制失败时保留原文件。
- Linux 上替换 KMS 页面时保留可读取的扩展属性和 POSIX ACL，并避免继承原文件没有的目录默认 ACL。
- 配置重载时插件重载或会话重绑失败后，再次保存相同配置会重试；重新绑定也会重试会话重绑。成功后只清除对应失败诊断。
- 会话重绑失败时，状态显示现有线程的实际模型；关闭后的线程不再显示为就绪，有降级原因时状态栏使用警告标记。
- 同时保存插件与模型设置时，插件重载失败不会阻止模型配置更新；多个重载失败原因会一并报告。
- 插件 ID 在挂载、状态查询和启停时按规范格式比较，大小写别名和重复配置不会造成状态错误或重复挂载。
- MCP 管理界面保留带空格和引号的启动参数，拒绝未闭合的引号；显示管理及读取错误，并在操作失败后刷新服务列表。
- 无 MCP 配置时仍初始化生命周期与工具调用事件通道；启动时排队的服务若已被修改或删除，不再按过期配置启动。
- 插件热重载期间暂停插件钩子派发；钩子禁用偏好无法恢复时卸载插件并报告错误，避免运行未恢复偏好的钩子。
- 插件面板读取当前会话的运行时快照，停用、卸载、重绑或加载失败后不再把历史加载事件显示为当前状态。
- 插件管理界面显示安装、启停、卸载及列表读取错误，操作失败后重新读取安装状态，避免部分成功时显示过期列表。
- 安装或卸载插件后刷新当前会话的插件运行时，使新安装的插件可以立即启用，卸载后的命令与钩子不再继续注册。
- 插件挂载完成后才处理首条输入和会话开始事件；会话切换时先交付旧插件的结束事件再卸载，避免遗漏或重复执行生命周期钩子。
- 任务创建、更新和完成事件转发到当前线程的 HookEngine，重绑后跟随新引擎；事件参考区区分仅通知的事件和可影响运行的决策。
- 钩子面板展示并控制当前线程实际注册的 HookEngine，而非独立的虚拟开关；禁用状态在会话重绑及插件挂载后恢复，未知钩子和写入错误会报告。已绑定会话的 hooks 配置变更会重建线程并保留会话上下文。
- 会话笔记保留文件中的原始时间，列表数量与可读内容一致；读取错误会显示，单个历史会话也可选择，面板定期刷新。
- Git 状态使用 NUL 分隔的 porcelain 输出解析文件名和重命名，保留特殊字符；同步的上游分支及含斜杠的 worktree 分支名也能正确显示；暂存操作按字面解释文件名。
- BM25 搜索结果超出请求上限时标记为已截断；子串搜索在恰好达到上限或没有匹配时不再误报截断，包括上限为零的情况。
- 文件路径校验拒绝无法解析的符号链接，防止写入通过悬空链接离开工作区；截断的大文件预览保持只读并禁止审核写回，避免覆盖未读取内容；非 UTF-8 或含 NUL 的文件不会经有损解码后写回。
- 修复工作区内已有文件路径末尾误加分隔符导致读取失败的问题。
- 文件读取会检查实际读到的数据长度，文件在大小检查后增长时不会把不完整预览当作完整内容。
- 目录列表恰好达到上限且没有更多可见条目时不再误报截断。
- 文件编辑器提供保存入口，切换视图保留未保存缓冲；保存前检查磁盘内容，保存期间继续输入不会被清除，离开视图后保存失败仍会提示。
- 拒绝编辑变更时按完整差异行顺序与末尾换行标记还原，并要求上下文唯一匹配；写回前检查磁盘内容，写入期间新增的变更继续保留待审核，切换文件后的旧恢复结果不再覆盖新文件的编辑器缓冲；接受变更时不会重置未保存的缓冲，拒绝写盘期间暂时冻结对应编辑器以防覆盖新输入。
- 会话清理时清除目标状态，并丢弃过期的异步目标快照；会话绑定按请求顺序执行，首页首条普通消息等待新会话绑定；切换会话时清除旧会话的待处理审批、提问与计划，换绑后不再转发旧线程事件；会话切换后不会执行旧确认框的回退，也不会被旧分叉操作自动带离当前视图。
- 审批和提问提交失败时保留弹窗并显示错误，用户可重试；消息提交失败时保留草稿，成功后仅清除本次提交的内容与附件；等待提交期间会话已切换或线程已关闭时拒绝操作，重新绑定同一会话可恢复已关闭的线程。
- 插件异步挂载与启用设置同步，排队中的旧会话挂载不会恢复过时的插件配置。
- 工作区切换按请求顺序执行，会话绑定等待排队中的切换完成，快速选择不同项目会话时不会由较早请求覆盖最终目录；历史会话绑定时校验其项目目录，目录不可用或不匹配时不打开到其他目录；当前工作区与会话执行目录不一致时拒绝提交，提示重新打开会话或新建对话。
- 新建、分叉、删除、归档或选择会话时，较早完成的异步操作不会覆盖用户后续的导航选择。
- 新建代理时名称输入保持可编辑，同名定义不会被覆盖；保存期间的新编辑和随后打开的草稿不会被旧保存结果清除。
- 记忆按标题条目列出并正确更新、删除；无标题或存在歧义的旧文件可按整份文档编辑，新增同名条目会提示冲突，保存期间的新输入不会丢失。切换工作区或活跃代理时刷新记忆并拒绝目标已变化的操作；编辑或删除前发现内容变化时保留较新内容及编辑草稿。未提交的编辑按工作区、代理及条目分别保存，新建表单按工作区及代理保存，切换页面或上下文后可以恢复；原条目删除后仍可查看或丢弃草稿。分段视图保留核心解析出的标题与序号，随记忆变更刷新，并区分保存的候选内容和实际注入内容。
- LSP 状态恢复和开关操作按顺序执行，失败时保留实际状态并提示用户；设置保存期间的新编辑不会被随后刷新覆盖；配置写入、热重载、会话切换与活跃 agent 切换按顺序执行，历史回放或线程重建失败时保留当前线程与上下文，热重载失败会显示降级原因，并正确按轮转顺序读取记录、报告扫描错误；归档和恢复遇到目标冲突时不覆盖现有文件，中途失败时尝试回滚已移动文件；活跃 agent 写盘失败时不再提前改变内存状态。
- 终端保留启动响应之前到达的输出与退出状态，并避免重渲染时反复重建事件订阅；关闭 stdout 的运行中进程仍可终止；终端直通保留启动响应前的输出与退出后的延迟 stderr，正确显示行与退出状态；非 UTF-8 输出不再中断读取。终端视图等待监听器就绪后再启动命令，并过滤不属于该视图的会话输出。

### 新增 — submodule v1.7 接线:目标模式快照读口 / 流式工具参数 / 跨模型降级

zhuye-agent submodule `e4bc182 → e4560bc`(60 提交,含上游 7 周归并)。
桌面端对**新增可观测面**完成接线:

- **目标模式状态快照**(上游 v1.7 补 `GoalController::snapshot()` /
  `AgentThread::goal_snapshot()` 读口,闭合 CAPABILITIES §4.1(1)):
  - 新命令 `zhuye_goal_snapshot`(`commands/agent.rs` + `lib.rs` 注册):
    直读线程快照,未进入目标模式返回 `null`。
  - IPC 包装 `zhuye_goal_snapshot()`(`src/utils/commands/goal.ts`,
    `GoalSnapshotPayload` 镜像 `GoalState`,snake_case)。
  - store 新增 `goalSnapshot` + `syncGoalSnapshot`:会话 hydrate 后与
    goal turn 收尾(`turn_complete`)拉取,**校准 `goalActive` 投影** ——
    此前投影在会话切换 / 后端 rebind 后与真实状态脱节,现在以快照为准;
    `setGoalActive(false)` 一并清快照,两者同真同假。
  - Composer 的 goal 徽标 tooltip 升级:展示轮次 / token / 状态
    (`composer.goalBadgeDetail`)。
  - L3 能力覆盖 `src-tauri/tests/ipc_goal.rs`(stub provider 配置,
    挂载 / 覆盖 / 退出全周期轮询断言);fakeBackend 补同形模拟。
- **流式工具参数事件**(`tool_call_args_delta`,v1.5 additive 变体):
  模型生成 tool_use 参数期间逐段转发(整包形态 provider 不发)。
  reducer 按 `call_id` 累积到 tool row 的 `argsStream`;ToolCell 在
  生成期间于头部直接展示已收到的片段(截断 80 字符),JSON 拼完整后
  切回结构化摘要 —— 此前 `tool_call_begin` 携带 `args: null`,用户在
  生成期间面对黑盒等待。
- **路由事件 `spec_fallback` 变体**(v1.7 R3,跨模型降级):
  `RoutingPayload.kind` / `RoutingSnapshot.kind` 补枚举值
  (同池换凭据 = `switched`;换 spec 时 `from/to` 装的是 `"provider/model"`)。

### 变更 — sandbox `os_level` 随上游 schema 简化

- 上游 `SandboxSection::os_level` 改为 `Option<bool>`(v1.7 `1a781b6`,
  正是 CAPABILITIES §3.19 建议的 schema),解析后即可区分「没写」与
  「写了 false」:桌面端的原始 TOML 嗅探 workaround
  (`sandbox_intent_from_toml` / `SandboxOsLevelIntent`)移除,
  `normalize_os_level(Option<bool>)` 直接归一(`None` → 基线开启),
  `load_config_with_sandbox_baseline` / `zhuye_save_config` 归一后
  恒写 `Some(有效值)`。env 优先级与每轮协议盖章行为不变,
  `SandboxStatus.os_level` 线上仍为 bool(前端契约不变)。
- 新增 Rust 侧 `EventMsg::ToolCallArgsDelta` 分支(`state/activity.rs`
  活动日志忽略,与其它高频 delta 同性质)。

### 修复 — 已知缺口全闭合：免 Key 端点可配 / Goal 状态可观测 / 清单回灌 / `os_level` 语义

按 `docs/capabilities.md` §4 的清单逐条闭合（此前该节剩 4 项，其中 3 项
需上游变更）。上游改动按 `SUBMODULE.md` 走「改 ZhuYe 仓库 → 升级
submodule」，桌面端**不直接改** submodule。

- **免 Key 端点（免费模型池）此前「引擎能跑、GUI 配不出来」** —— 两个硬门槛：
  1. 核心 `build_openai_pool` 在「credentials 数组空 **且** api_key 空」时
     直接**不注册** provider → 顶层形态永远用不了；
  2. `CredentialConfig.api_key` 是**必填** String，而 GUI 的 plan 编辑器在
     key 为空时**整行省略** `api_key` → 写出的 TOML 直接反序列化失败
     （整份配置保存被拒）。
  上游 `122fc3e0`：`api_key` 改 `#[serde(default)]`；显式配了 `base_url`
  就注册 provider（空 key → 不发 Authorization 头，与 `OpenAIClient` 同口径）。
  桌面端：`zhuye_list_provider_models` / `zhuye_test_provider_chat`
  接受空 key；plan 编辑器允许留空并标注「免 Key」、列表里显示「免 Key」徽标。
  连带修掉两个只因「key 为空就不显示」而藏着的问题：顶层免 Key plan 会
  **整条从列表消失**（用户看不到也删不掉）、免 Key 的 plan 永远不被选作
  failover 目标。
- **Goal 模式状态此前不可观测** —— `GoalController` 只公开 `is_active()` /
  `clear()`，`GoalState`（status / turn_count / tokens_used / 校验历史）
  **没有公开读取口**；GUI 只能靠前端投影 `goalActive` 猜「是否活跃」，
  而投影在会话切换 / 后端 rebind 后就会与真实状态脱节。
  上游 `2dc8ac3e`：`GoalController::snapshot()` + 把 controller 放进
  **会话级共享槽**（`AgentConfig.goal` 此前是普通字段，会被 clone 进
  submission loop —— enter/exit 只活在副本里，线程侧永远看不到）。
  桌面端：接线 `zhuye_goal_snapshot` 快照读口（详见下方「submodule v1.7
  接线」节），composer 徽标显示「第 N 轮 · token · 状态」。
- **todo 清单「只出不进」** —— `TodoWrite` 把清单写进 `ToolOutput.metadata`
  （输出通道），GUI 能展示，但**没有任何组件把它回灌进模型上下文** →
  LLM 写完即忘。上游 `d6213972`：`tool_exec` 把清单渲染成 `- [ ] / - [~] /
  - [x]` 紧凑文本写进**会话级**槽，`pre_loop` 注入 core prompt 的
  `## Current Todo List` 段。
- **`[sandbox].os_level` 语义差** —— 核心 schema 是 `bool` +
  `#[serde(default)]`，解析后**无法区分**「用户没写」与「用户写了 false」；
  桌面端此前只能**重新解析原始 TOML** 找 key 是否存在。上游 `1a781b6d`：
  改 `Option<bool>`（`None` = 未表态走基线，`Some(false)` = 显式关闭）。
  桌面端随之删掉整段 raw-TOML 绕行方案（`SandboxOsLevelIntent` 枚举 +
  二次 TOML 解析 + 5 条测试）。
- **上游文档漂移订正**（`3a1bab4b`）：`zhuye-task/src/lib.rs` 称 TodoWrite
  走 `ToolContext.metadata["todos"]`，实现实际写在 `ToolOutput.metadata`；
  `todo_write.rs` 称由「`zhuye-tui` 的 reducer(Phase 6)」回填
  `RenderState.todos` —— **submodule 里没有 `zhuye-tui` crate，也没有
  这样的 reducer**。
- **工具参数「整包形态」丢失（真 bug，L6 实模型演练层抓出）**：provider 投递
  工具参数有**两种形态** ——

  | 形态 | `ToolUseStart.input_json` | `ToolUseDelta` |
  |---|---|---|
  | 分片（Anthropic / OpenAI / Responses） | 空串 | 若干分片 |
  | **整包（Ollama 原生）** | **完整 JSON** | **没有** |

  核心此前**只累积 `ToolUseDelta`、把 `input_json` 整个忽略** → 整包形态的
  provider **参数全丢**：模型明明调用了工具，工具却收到 `args = null`，
  报「invalid arguments: missing 'cmd'」。**看起来像模型能力问题，实则是
  产品缺陷。** 上游 `b025f4c2`：`ToolUseStart` 用 `input_json` **播种**
  累积器，并用 `args_from_start` 标记区分两种形态（整包形态下忽略随后的
  重复 delta —— mock provider 会把同一份 args 再发一遍）。补 1 条集成
  测试，并核实它在修复前**确实失败**（`left: Null` / `right: "echo hi"`）。
  修复后 L6 的「工具调用」与「工具审批」两个场景由**跳过**转为**真断言 PASS**。
- **目标模式开不成时不再静默丢弃** —— `Op::EnterGoalMode` 拿不到 LLM 客户端
  (没配 provider / api_key 无效)时，此前只是 `warn` + `continue`：命令返回了
  submission id（调用方**看着像成功**）、GUI 的「目标模式」投影还亮着，而
  引擎里**根本没有** controller —— 校验永不发生，用户无从得知。
  上游 `afc16880` 改发一条 `GOAL_NO_CLIENT` 的 error 事件（error 是既有的
  协议面，**无新 variant**），前端据此提示「目标模式没开成」。
  桌面端的能力覆盖层补测：**目标模式没开成时状态读口必须返回 null**
  （不能有「幽灵目标」让徽标显示一个不存在的第 N 轮）。
- **「中断」会杀掉整个会话（真 bug，L6 实模型演练层抓出）** ——
  `zhuye_interrupt` 此前直接取消 **AgentThread 的会话级 cancel token**。
  那是 `Op::Shutdown` 的语义：会话令牌是所有回合令牌的**父**，取消它虽然会
  级联取消在飞回合，但**会话就此报废** —— 之后每一次提交都会被立刻取消
  （回合令牌是 `cancel.child_token()`，父已取消 → 子一出生就是取消态）。
  实测：一次中断之后，同一进程里的后续回合**全部立刻死掉**（goal 模式等
  场景随后全部超时）。
  现在改走 `Op::Interrupt`：核心按**回合**粒度取消 `active_turns` 表里的
  回合级令牌，**会话本身不受影响**。能力覆盖层补测：中断后**会话级
  cancel token 必须仍是未取消状态**。
- **「agent 正在等审批时按中断」不解除等待（真 bug）** —— 回合会**永远停在
  审批门上**（既没有 `turn_aborted` 也没有 `turn_complete`）。
  根因：审批门（`ApprovalGate`）的等待只观察**会话级**取消令牌（调用方
  `ToolContext.cancel` 传的是它），而 `Op::Interrupt` 取消的是**回合级**
  令牌 —— 两者不是一回事。
  上游 `c0377609`：`ApprovalGate` 新增可选的回合级令牌，四处等待
  （`ask_tool` / `ask_hook` / `ask_question` / `ask_user`）同时观察它；
  `submission_loop` 构造**每回合**的 gate 时挂上本回合的回合令牌。
  补 1 条单测：只取消回合令牌 → 等待立即返回，且**会话级**令牌不受影响。

### 新增 — L6 能力域矩阵：15 个场景用真模型跑完其余命令面

`src-tauri/tests/ipc_live_capabilities.rs` —— 在 L6 主回合之外，把**其余
依赖模型的命令面**用真模型逐个跑一遍：工具调用(bubble 自动批准)/ 工具审批
(prompt → 批准 → 工具真跑)/ 中断 / 压缩 / 回退 / plan 模式
(`plan_request` → `plan_ready` → `plan_approved`)/ goal 模式 / 会话标题
生成 / 任务工具 / 子代理 / 追问 / 讨论(断言 `llmBacked === true`,证明
走了真模型而非 noop 回落)/ 流水线 / 团队流水线。

纪律：**模型不配合 ≠ 产品缺陷** —— 模型没发起工具调用 / 没提问 / 没进 plan，
判**跳过**（附理由）而不是失败；这一层测的是**产品对模型输出的处理**，
不是模型听不听话。上游限流 / 地区门 / 配额耗尽同样判跳过。

**实战结果**（本机 Ollama 0.40.8 + `qwen2.5:7b`，15 个场景）：

| 结果 | 场景 |
|---|---|
| ✅ 真断言 PASS | 主回合 · 工具调用 · 工具审批 · **中断** · 压缩 · 回退 · plan 模式 · 会话标题 · **讨论**（`llmBacked=true`）· **流水线**（`status=success`）· **团队流水线**（4 节点全跑） |
| ⏭ 跳过（模型不配合） | goal 模式 · 任务工具 · 子代理 · 追问 |
| ❌ 失败 | 无 —— **所有失败要么已修、要么判为环境态 / 模型行为** |

矩阵在开发过程中**抓出了 5 个真 bug**（全部已修）：工具参数整包形态丢失、
中断杀掉整个会话、审批门不解除等待、目标模式开不成时静默丢弃、
子代理 spawn 失败不带根因 —— 详见上方各条。

编排三条（讨论 / 流水线 / 团队流水线）此前在匿名免费池上因配额耗尽报
「no result extractable」—— 换成本地模型后**全部真跑通**，证明那确实是
配额问题、不是编排缺陷；上游顺带把子代理 spawn 的错误信息补成带根因的
形态（见上）。

**跑完整矩阵建议用本地模型**：匿名免费池的额度是**全局共享**的，跑满若干
轮就会 `429 PROMOTION_MODEL_LIMIT_REACHED`；本地模型零成本、无限次、离线
可重复 —— 详见 [`docs/guides/free-model-practice.md`](../guides/free-model-practice.md)。

### 新增 — L6 实模型演练层：用**免费模型池**跑桌面端的全链路实践测试

- **背景**：`dsh-our-free-model` 提供的免费模型池（Kilo 免费池 / dsh 本地
  网关转 OpenCode 车道）此前只在 submodule 侧有 `tests/live/` 一层，桌面端
  的发布门禁只到「真后端 + 假模型」—— 真实 SSE 帧形状、真实模型的思考
  过程、真实限流（429）、真实截断续作这一格始终是空的。
- **新增 L6 层**（`tests/live/run.sh` + `src-tauri/tests/ipc_live_free_model.rs`）：
  走**生产同一条链** —— `zhuye_submit` → AgentThread → 真 provider →
  真 SSE → `zhuye_event` 通道（同一个 `generate_handler!` 注册表、同一个
  AgentThread、同一个事件通道，与 GUI 点一次「发送」同形）。
  - **模型不写死**：配置写 `model = "free"`，运行时从 provider 清单**实时
    发现**（免费集合由上游决定，写死必然腐烂）；断言解析出的是**真实
    model id**而非占位串。
  - **只断言协议形状**：turn 有终态、usage 四字段齐全且 `total_tokens > 0`、
    工具调用成对。**不断言回答文本** —— 真实模型输出不确定，逐字断言只会
    制造假失败。
  - **环境态判为跳过而非失败**：上游限流（`RATE_LIMITED` /
    `ALL_CREDENTIALS_EXHAUSTED`）、地区门（`REGION_BLOCKED`）、模型不支持
    tools —— 都是环境/配额状态，测的是配额不是代码。
  - **只用合成 prompt**，不喂真实仓库内容 / 凭据（免费池的模型卡明示
    prompt 可能被上游记录）。
  - **默认不发任何网络请求**：用例带 `#[ignore]`，运行期还要 `ZHUYE_LIVE=1`
    才放行（双保险）；门禁层默认 SKIP，不进 CI。
- **实测结论**（本机，Kilo 免费池免 Key）：模型清单 401 条里 **18 条
  `isFree: true`**（17 条支持 tools）；`model = "free"` 实时发现到
  `cohere/north-mini-code:free`，全链路一轮通过（正文 207~483B、
  token ≈3.5k、终态 `success`）；`minimax/minimax-m3.1-flash:free` /
  `nvidia/nemotron-3.5-lightning:free` / `poolside/laguna-s-2.1:free`
  同样通过。
- **L6 顺带抓出并修掉一个真 bug（上游 `zhuye-llm`）**：
  `dsh-our-free-model` 网关在地区门 / 配额用尽时，不是用非 2xx 状态码
  报错，而是在 **HTTP 200 的流里**下发一帧 `data: {"error":{...}}`。
  该帧既无 `choices` 也无 `usage`，`parse_chunk` 此前**整块丢弃** →
  上层拿到一条「成功但零内容」的流，turn 以 `success` + **0 token** 收场，
  **真实错误被静默吞掉** —— 用户只看到「助手没说话」，没有任何错误提示。
  上游提交 `ead8fb2d` 修掉：流内错误帧显式产出 Error 事件（自报限流 →
  `RateLimited`，其余 → `Provider{status: 200}`，语义对齐 HTTP 429 与
  4xx 快速失败），补 3 条单测 + 1 条 wiremock 集成测试。
  修复前后对照（同一 dsh 网关、同一模型）：
  - 修复前：`FAIL 没有任何正文/思考增量 / total_tokens = 0`
  - 修复后：`SKIP PROVIDER_ERROR: provider error: 200 server_error:
    This model is not available in your country`
- **新增文档** `docs/free-model-practice.md`：两条车道、配置模板、
  GUI 配法、已知限制与排障。**含一个关键坑**：免 Key 端点必须用
  `[[openai.credentials]]` **数组形态** —— 顶层单值 `api_key = ""` 会让
  `build_openai_pool` 直接不注册该 provider（数组空 + key 空 → `None`）。
- **设置页的「获取模型列表 / 测试连接 / 发送测试消息」也支持免 Key**：
  `zhuye_list_provider_models` / `zhuye_test_provider_chat` 此前对空
  `api_key` 直接报 `api_key is empty` —— 免 Key 的免费池在 GUI 里连清单
  都拿不到。现在空 key 不再报错、不发 Authorization 头（与
  `zhuye-llm` 的 `OpenAIClient` 同口径）；Anthropic 协议仍要求 key。
- **门禁入口**：`tests/run_all.sh` 增加 `live` 套件（五层 → 六层），
  `ZHUYE_LIVE=1 bash tests/run_all.sh live` 真跑，否则整层 SKIP。
- **`tests/lib.sh`**：`suite_absorb` 现在把 PASS/FAIL 的**原因**也落进
  `.cases`（发布审查报告里能直接看到「这轮跑的是哪个模型 / 多少
  token」），此前只落 SKIP 的原因。

### 修复 — submodule 升级接线:模型清单发现(`model = "free"`)+ `spec_fallback` + `[model_discovery]`

- **背景**：submodule 升级到 `8d65825`（`e4bc182` → `8d65825`，12 个
  提交；最后一个是 `zhuye-py` 的 pyo3 升级，纯 CI / Python SDK，GUI
  无消费面）。上游新增「运行时才知道的模型 id」`model = "free"`（运行时去
  provider 清单里挑免费模型）、`[model_discovery]` 配置段、
  `RoutingEventKind::SpecFallback`（跨模型降级）、`zhuye-llm` 的
  `model_catalog`（免费判定规则）。桌面端此前**一处没接**。
- **断点一 —— model spec 解析走同步路径（功能破损）**：桌面端全部用
  `ZhuyeConfig::resolved_model_spec()`（同步），`model = "free"` 拿到
  的是**占位串** `"provider/free"` —— 会被 routing 的 main slot 当成真
  模型发给 provider（表现为「模型不存在」），状态栏也显示一个不存在的
  模型。上游已把统一入口换成 `zhuye_config::resolve_model_spec()`
  （async，动态值走清单发现）。
  - 新增 `state/agent.rs::resolve_model_spec_with_discovery(cfg, registry)`
    —— 返回 `(spec, error)`；静态值走同步解析，动态值走清单发现，失败
    **如实上报**（绝不回落到占位串）。
  - `install_agent_thread` 改 `async`：registry 建好后解析 spec 再构造
    线程；registry **延迟到解析完成才发布**（解析期间可能 20s，期间
    `model_registry_ready()` 保持 false，避免 bind 命令用未解析的 spec
    造线程）。
  - `hot_reload_provider_stack` 返回解析错误；`[model_discovery]` 段变更
    也进入重载触发条件；解析失败**保留旧 model**（与上游
    `handle_reload` 同语义），原因进 `degraded_reason`。
  - `construct_thread` 不再自行解析 spec，只消费 `inner.model_spec`。
  - `zhuye_set_model` 返回**已解析**的 spec（`free` → 真实 id），
    解析失败报 `Err`；`zhuye_save_config` 不把解析失败报成保存失败。
- **断点二 —— `app-core` 两处上游镜像函数脱节**：`app-core/src/discussion.rs`
  与 `app-core/src/pipeline.rs` 各自镜像了一份上游 CLI 的
  `try_build_llm_orchestrator` / `build_factory`；上游已把两者改成
  async + `resolve_model_spec`，桌面端副本还是同步旧版 → 同步改为
  async + 统一解析入口。
- **断点三 —— 协议缺 `spec_fallback`**：`RoutingPayload.kind` /
  `RoutingSnapshot.kind` 的联合类型只有 4 个变体，wire 上可能送来第 5 个
  → 两个联合类型补 `spec_fallback`。
- **断点四 —— `[model_discovery]` 无 UI 消费面**：五个字段
  （`enabled` / `timeout_secs` / `prefer` / `always_free` /
  `free_id_patterns`）进结构化配置表单（新增 i18n 键）。
- **断点五 —— 模型列表不标免费**：`zhuye_list_provider_models` 返回值
  增 `is_free` / `context_window` —— 免费判定规则取自**当前生效**的
  `[model_discovery]` 段（与引擎跑 `model = "free"` 同一套规则），
  Composer 模型选项追加「免费」标记；`null` = 未知，不标。
- **顺带修 —— 数组型配置字段写回是字符串**：`config/schema.ts` 的数组
  字段此前被 `encodeScalar` 二次编码（`"a", "b"` → `"\"a\", \"b\""`），
  落到 TOML 上与后端 `Vec<String>` 不匹配（保存配置报校验错误）。改为按
  字段登记（`LIST_FIELDS`）+ 直接写数组字面量，`plugins.enabled_plugins`
  一并修好。
- **结构拆分（守 500 行预算）**：本轮改动把两个生产文件推过了预算线
  （静态审查的 `file-size-budget` 棘轮会拦），按 `AGENTS.md`
  「大文件例外说明」拆成子模块，而不是登记进基线：
  - `src-tauri/src/commands/models.rs` → 拆出
    `commands/model_catalog.rs`（条目解析 + 免费判定，纯逻辑、可单测）；
    `models.rs` 只留命令层（拼 URL / 发请求 / 连通性测试）。
  - `src/stores/agent/types.ts` → 拆出 `stores/agent/tokenTypes.ts`
    （`TokenSnapshot` / `LiveModelUsage`）；`types.ts` 重新导出，
    既有导入路径（`@/stores/agent/types`）全部保持有效，调用方零改动。
- 文档：`docs/protocol-bridge.md`（§2.0 三条命令 + §3.6 routing kinds）、
  `docs/capabilities.md`（§3.24 + 总览表新增「模型清单发现」行 + 审计
  基线更新到 submodule `8d65825`；顺带订正 Op 变体数：实为 **22**
  （此前写 24），其中 20 个有命令，另 2 个是 SDK 专用（§2 ⛔））。

### 新增 — L5 e2e 层:视觉回归 + 真窗口冒烟

- **发布门禁扩为五层**(`tests/run_all.sh` `ALL_SUITES` 加 `e2e`):
  `tests/e2e/run.sh` 是 L5 入口,含两条路径 ——
  - **视觉回归**(`tests/visual/`):`vite.config.visual.ts` 用
    `resolve.alias` 把 `@tauri-apps/api/{core,event}` 与 `@/test/setup`
    指到 `tests/visual/shims/` 浏览器替身(复刻 `setup.tsx` 的
    mockInvoke 注册表语义),`fakeBackend` 在浏览器闭环,真实前端
    **零改动**跑进无头 Chromium。Playwright(`playwright-core`)对
    38 条路由 × dark/light 截图,与 `tests/visual/__baselines__/`
    逐字节比对,布局/主题回归零容忍。确定性:冻结 `Date`
    (fakeBackend 时间戳相对 `Date.now` 播种,相对时间文案跨跑漂移)、
    `reducedMotion` + 注入 CSS 关闭动画/过渡/光标、等
    `document.fonts.ready`。基线目录为空 = 首跑写盘直接通过;
    `VISUAL_UPDATE=1` 全部重生成(人工审查 diff 后入库)。
  - **WebDriver 真窗口冒烟**(`tests/e2e/window.smoke.test.ts`):Linux
    上 `tauri-driver` + `webkit2gtk-driver`(`xvfb-run`)启动调试二进制
    真窗口,断言壳层挂载(侧栏/导航/main)与状态条非空,截图留存。
    macOS 无 WKWebView WebDriver(Tauri 官方口径),mac/Windows 上
    跳过 —— UI 面由视觉回归覆盖。
  - 依赖缺失(`tauri-driver` / playwright / 基线工具链)默认 `tskip`;
    `E2E_REQUIRED=1` 时判失败(release 门禁用);`E2E_SKIP_WINDOW=1`
    强制跳过窗口冒烟。
- 首跑 74 张基线入库;连跑 3 次零漂移确认确定性。

### 新增 — GUI 质量维度:a11y 审计 / 性能预算 / 错误边界 / 配置兼容 / 产物深度

- **axe 可访问性审计**(`tests/a11y.route-matrix.test.tsx`,与路由矩阵共享
  `helpers/routeMatrix.ts`):34 条路由逐挂 axe-core,serious/critical 违规
  为零(jsdom 无布局,`color-contrast` 留给视觉回归层)。审计直接抓出并
  修复 **7 处产品 a11y 缺陷**:
  - 无可访问名称的 `<select>` ×5 —— 设置页语言下拉、plans 的 provider /
    quotaVia、collaboration 的流水线团队、design-system 演示下拉
    (补 `aria-label`);
  - 任务视图的视图切换 SegmentedControl 选项为纯图标(lucide SVG 无名)
    —— 原语新增 `ariaLabel` 选项,调用点补齐(新增 i18n 键
    `tasks.viewList` / `tasks.viewBoard`);
  - autopilot 的最大并发数字输入无 label(补 `aria-label`)。
- **模态键盘可达性**(`tests/a11y.keyboard.test.tsx`):Tab 焦点陷阱
  (连按不逃出 dialog)、Escape 的**线上回执**(审批弹窗必须回发
  `deny{reason:"dismissed"}`、plan 弹窗必须回发 `revise` —— 关闭不是
  单纯 UI 消失,agent 在等回执)、堆叠模态只有栈顶响应。
- **性能预算(冒烟级)**:前端 `perf.budgets.test.tsx`(reduceEvent 1 万
  delta / bucketSessions 5k 会话 / 2k 记录会话水合渲染)+ 后端
  `ipc_perf_budgets.rs`(500 条 rollout 的索引 / 5k 行记录回放)。
  阈值宽(防数量级回归),`PERF_STRICT=1` 收紧供性能迭代用。
- **视图渲染错误边界(产品改动)**:此前 `src/` 没有任何 ErrorBoundary,
  任一视图 render 抛错 = 整树白屏只能重启。新增
  `ViewErrorBoundary`(类组件 + `resetKey` 路由切换复位 + Retry)包住
  `<Outlet />` —— 崩溃被限制在主内容区,侧栏/状态栏存活;
  `errors.boundary.test.tsx` 用真实视图崩溃路径(KMS `tags:null`)锁定。
- **配置向前兼容**(`ipc_config_compat.rs` + `tests/fixtures/config/`
  四份夹具):最小 / 旧版本全量 / 未知键 / 当前全量,各自以独立子进程
  全新启动(= 升级后旧配置文件)—— 已知键生效、未知键不致命、agent
  存活。实测确认:进程内直接写配置文件**不会**热重载(`get_config` 读
  内存快照),故必须走子进程路径。
- **宿主壳层单测**(`menu.rs` 内嵌):自定义菜单 id ↔ 常量表 ↔ 事件分支
  对齐自检(新增菜单项忘了接分支立即暴露,而不是落进 `_ => debug!`
  静默兜底);mock runtime 上逐 id 驱动 `handle_menu_event`,恰好发出
  对应 `menu-*` 事件。顺带移除死常量 `MENU_MINIMIZE`。dock / 全局快捷键
  为平台运行时绑定(AppKit 主线程 / 插件),无纯逻辑可单测,降级语义由
  既有 ipc 用例覆盖(见 COVERAGE §4 备案)。
- **产物审查深度扩展**(`tests/artifact/run.sh`):.deb 从「含可执行文件」
  升级为解包校验(usr/bin 可执行 + `.desktop` 含 Exec + 图标 + control
  Version == package.json);.AppImage 解包验 AppRun + .desktop;.msi 从
  「非空」升级为管理映像解包(exe 存在 + ProductVersion);新增启动冒烟
  (二进制 8-10s 内不崩,退出码 124=被超时杀=正常)—— 本机默认关
  (会弹真窗口),`CI=1` 或 `ARTIFACT_LAUNCH_SMOKE=1` 启用。
- **CI**:clippy 矩阵加入 `windows-latest`(Windows 编译面)。Rust test
  矩阵**有意**不加 Windows —— 夹具靠 HOME 隔离,Windows 的
  `dirs::home_dir()` 走 USERPROFILE,跑测试会污染真实用户目录
  (COVERAGE §4 备案)。

### 修复 — 配置兼容审计发现的线格式漂移(第 4 处)

- `zhuye_kms_list_pages`:真后端返回 `Vec<Page>` **对象数组**,前端按
  `ZhuyePage[]` 消费,而 fakeBackend 一直返回**文件名字符串** —— 即
  L2 从来没有任何测试在 /kms 点开过 wiki(一点开 `page.tags.map` 就崩,
  这次恰好成为错误边界测试的真实崩溃路径)。fake 对齐为对象数组,往返
  契约补 `kms_list_pages` 对(22 对);按实际行为对齐 `name` 带 `.md`
  后缀(app-core `Page.name` 的文档注释写「不含 .md」,与行为相悖,
  待上游修正)。

### 新增 — 假模型全链路 / 并发不变量 / 重启恢复:三个零覆盖维度闭合

- **`src-tauri/tests/ipc_mock_provider.rs`** —— 「有模型的完整一轮」首次
  在自动层确定性跑通:wiremock 在本机起假 Anthropic 网关
  (`[anthropic].base_url` 指向它,离线),真后端 + 真 AgentThread +
  真 HTTP/SSE 解析。四个场景顺序执行(共享 AgentThread,interrupt 是
  全局的):
  - 纯文本回复:delta 按 submission id 配对累积 + `token_count`
    (来自 SSE usage)+ `turn_complete`;
  - bash 工具调用:`prompt` 审批模式下的 `approval_request`(完整参数在
    `kind.args`)→ `zhuye_tool_approval` 放行 → 工具真实执行 → 第二跳
    请求携带 `tool_result` → 最终回复;断言恰好两次 HTTP 请求、自定义
    base_url 走 `Authorization: Bearer`(第三方网关兼容分支);
  - HTTP 500:`error` 事件走同一 `zhuye_event` 通道;随后提交仍被受理
    (循环不卡死;凭证进入冷却是诚实结果);
  - 流中 interrupt:25s 延迟回复被取消 —— 收尾有两条竞态路径
    (`error` code=CANCELLED 或 `turn_aborted` user_interrupt),任一即
    通过;中断后零 delta;随后提交仍被受理。
  顺带确认并记录核心的既定语义:异常取消(error/cancel)走「静默丢弃
  分支」,即 **error 之后没有 turn 终态事件**(`submission_loop.rs` 注释
  明示)—— 前端靠 `stream_error`/`error` 自行收尾,与
  `errors.resilience` 测试的口径一致。
  夹具配套:`common::set_config_before_install()`(在 AgentThread 安装前
  注入自定义 config.toml)。
- **`src-tauri/tests/ipc_concurrency.rs`** —— 并行 IPC 下的不变量:
  32 线程混合只读命令全 Ok;16 并发 submit + 交错 interrupt 全受理、
  事后 agent 仍响应;8 并发 `upsert_mcp_server`(**不持** state_lock)
  后 config.toml 仍为合法 TOML、不死锁 —— 「并发丢更新」按
  `tests/COVERAGE.md` §4 已知口径不在断言范围,盯的是写坏文件/卡死。
- **`src-tauri/tests/ipc_restart.rs`** —— 「退出 → 重启」恢复:子进程
  重执行两阶段(`current_exe --exact` + `ZHUYE_TEST_HOME` 共享同一份
  `~/.zhuye`),阶段一写配置/记忆/白名单/agent 定义/squad/任务/工作区
  后进程退出,阶段二以全新 app 逐项读回。夹具配套:
  `ZHUYE_TEST_HOME` 覆盖隔离基目录;默认 config.toml 改为**仅在不存在
  时写入**(不再覆盖阶段一留下的状态)。定时任务不在此列 ——
  `add_schedule` 当前为内存态(持久化留后续,见 `src-tauri/Cargo.toml`
  注释),重启后为空是已知口径。
- **往返契约口径修正**:effort 对移出 `roundtrips.json`(它是
  AgentConfig 内存态而非持久化状态,启动期 MCP bootstrap 完成时的重配置
  会复位它,与持久化语义无关);新增 `pollMs` 轮询选项(Op 类命令异步
  生效,紧读会竞态);config 对固定表尾(save 触发 ConfigWatcher
  热重载,会重置 agent 内存态)。

### 新增 — 跨运行时线格式契约:同一份样本,同时喂 fakeBackend 与真后端

参数形状的漂移(历史实例:allowlist 的 `entries` vs `prefixes`)此前只能靠
人眼发现 —— L2 全部前端测试跑在 fakeBackend 上,模拟层走样时测试照常全绿。

- **`tests/contracts/payloads.json`** —— 185 条注册命令逐条一份**真后端可
  反序列化**的参数样本(顶层键 camelCase,嵌套结构按各自 serde 规则;
  `${TMP}` 占位符由运行方替换)。副作用命令(截屏 / 电脑操控 / …,与
  COVERAGE §3 同源)样本同样存在,但 L3 不投喂真后端 —— 跳过清单放在
  契约文件里,避免字面量混进 `.rs` 被 L1 的覆盖棘轮误计。
- **三层消费同一份样本**:L1 新增 `payload-sample-complete`(注册表 ↔
  样本表双向无差集);L2 `tests/ipc.payload-contract.test.ts`(fakeBackend
  必须接受真后端形状、调用参数完整回放);L3
  `src-tauri/tests/ipc_payload_contract.rs`(真后端逐条反序列化 —— 业务
  错误可接受,`invalid args` 类不行;含探测器自检:历史漂移形状必须被
  识别、业务错误不得误判)。
- **`tests/contracts/roundtrips.json`** —— 21 对「写 → 读」持久化往返,
  同一份表双端跑(L2 `ipc.roundtrip-contract.test.ts` / L3
  `ipc_roundtrip_contract.rs`)。参数形状对齐只能保证「收得下」,往返保证
  「存得对」—— 一个返回固定 fixture 的无状态桩会立刻露馅。
- **fakeBackend 从无状态桩升级为有状态(14 处)**:MCP 服务器 / 权限规则 /
  子代理 spec / 流水线配置 / KMS wiki 与页面 / autopilot / 远程配置 /
  effort / 活跃 agent / 文件写读 / 按名读取(agent def / squad / team),
  以及 allowlist 完整语义(trim / 去重 / 字典序 / 前缀匹配)。
- **韧性不变量**:`ipc_events.rs` 新增「转发器在 `RecvError::Lagged` 之后
  必须存活」—— 容量 4 的 broadcast 通道 + 单线程 runtime 确定性触发
  `AGENTS.md` 明文的这条宿主不变量(慢订阅者撑爆通道后,转发器只记日志
  不退出;破了前端会静默永久收不到事件)。
- **i18n 渲染级检查**:路由矩阵 34 条路由在 zh-CN 下再挂载一遍,断言页面
  出现中文且**无裸 i18n key** —— 目录奇偶校验测不到「组件传了不存在的
  key」(`t()` 对缺失 key 的回退就是返回 key 本身)。

### 修复 — 往返契约发现的线格式生产 bug(remote / autopilot camelCase)

- 后端 `RemoteConfigSnapshot` / `TailscaleStatus` 都是
  `#[serde(rename_all = "camelCase")]`,线上字段是 `authToken` /
  `autoConnect` / `isReady` / `dnsName` / `tailnetName` / `suggestedRemoteHost`;
  而前端接口与 `RemoteView` 读的是 snake_case —— 生产环境这些字段**永远是
  undefined**(就绪徽标永不亮、autoConnect 恒显示「否」),且
  `zhuye_update_remote_config` 发出的 snake_case 键被 Tauri 当缺参
  **静默丢弃**。`RemoteView.test.tsx` 自己的 mock 用了同样的错误形状,
  所以一直是绿的。前端(`src/utils/commands/remote.ts` /
  `useRemoteController.ts` / `RemoteView.tsx` 及其测试)与 fakeBackend
  全部对齐 camelCase;`docs/protocol-bridge.md` remote 行同步修正。
- fakeBackend 的 `zhuye_get_autopilot_config` 返回 `{enabled, max_turns}`,
  而真后端(与前端 `autopilot.ts` 声明)是 camelCase 的
  `{enabled, schedule, taskTemplate, agent, maxConcurrent}` —— 同批修正。
- `zhuye_kms_create` 对重名 wiki:fake 静默覆盖、真后端报错 —— fake
  对齐为报错。`zhuye_read_file` 的 fake 补齐 `size` / `binary` 字段。

### 新增 — 发布门禁:分层严格功能测试脚本(对标 submodule 的严格测试标准)

发布阶段此前**没有**统一的功能审查入口:`pnpm test` 的后端是**模拟**的
(`tests/helpers/fakeBackend.ts` 实现了全部 IPC 命令),真后端的命令体
只在零散的单元测试里被碰到。模拟后端的 bug 会把真后端的 bug 遮住 ——
与 submodule「能力覆盖层不经过任何 SDK」是同一个道理。

本轮按 submodule `zhuye-agent/tests/` 的标准建了一套**分层发布门禁**:

- **`tests/run_all.sh`** —— 唯一门禁入口,退出码 0 = 允许发布。四个分层
  可单跑:`static` / `frontend` / `backend` / `artifact`。逐套件结果落盘
  `.test-results/`,并汇总成发布审查报告 `.test-results/release-review.md`
  (含逐用例明细与分层结论)。
- **`tests/lib.sh`** —— 公共助手:隔离环境(mktemp HOME + 独立 cwd)、
  便携超时(macOS 无 coreutils `timeout`)、断言助手、用例统计与失败汇总。
- **L1 静态审查层**(`tests/static/`)—— 源码级**全量**交叉比对(不是抽样):
  命令面四方一致(后端实现 ↔ `lib.rs` 注册表 ↔ 前端包装)、路由↔视图文件、
  i18n 命名空间↔barrel、版本号四处一致、CHANGELOG 与能力矩阵新鲜度、
  仓库卫生、调试残留、硬编码密钥、生产文件大小预算。
  两项**棘轮**检查(协议文档覆盖率 / 文件大小预算)与
  `tests/static/baseline.json` 比对 —— 新增违规立即失败,存量逐步偿还。
- **L2 前端行为层**(`tests/frontend/`)—— `tsc --noEmit` + vitest 全量。
- **L3 真后端能力覆盖层**(`tests/backend/` + `src-tauri/tests/ipc_*.rs`)——
  **本轮的关键新增**。用 `tauri::test` 的 mock runtime 建 app,挂上
  **生产同一份** `generate_handler!` 注册表,以 `InvokeRequest` 注入 JSON
  负载驱动**真实命令体**。不经前端 `invoke` 包装,不经 `fakeBackend`。
  四个文件覆盖 60+ 条命令域:核心域 / 工作区域 / 领域管理域 / Agent 生命周期
  (4 文件 / 91 个测试)。
  另新增 `src-tauri/tests/ipc_events.rs`(4 个测试)覆盖**事件回传通路** ——
  这是「UI 点一下 → 命令 → agent → 事件回前端」链路的最后一环,验的是
  `AGENTS.md` 里写死的三条协议不变量:信封 `{ id, msg }`、`msg.type` 判别子、
  生命周期事件的 `id == ""`(`EVENT_ID_NONE`)、per-turn 事件与
  `Submission.id` 的配对、以及**失败也走同一条通道**。这三条破了不会报错,
  只会让前端静默地不更新 —— 正是最该被门禁盯住的那类。
  夹具把 `HOME` 与 **cwd** 沙箱化到进程专属临时目录（数据根随之为
  `$HOME/.zhuye`）—— 不污染开发者的真实数据目录,也不往仓库里写 `.zhuye/`。
  **真后端 185 条 `zhuye_*` 命令中,能力覆盖层直接驱动 179 条(96.8%)**;
  余下 6 条(截屏 / 电脑操控 / 在文件管理器里打开目录 / 启停 tailscale
  守护进程 / cargo audit)在 `tests/COVERAGE.md` §3 逐条说明排除理由。
  该覆盖数是**棘轮**项(L1 静态审查盯住)—— 删用例而不改文档会失败。
- **L4 发布产物审查层**(`tests/artifact/`)—— 审**真要发出去的那个包**:
  `.app` 结构、`Info.plist` 必备键与版本一致性、前端资源确实嵌进了二进制、
  bundle 内无 `.DS_Store` / sourcemap / node_modules 残留、macOS 签名成立。
- **`tests/COVERAGE.md`** —— 发布审查口径:每个能力域由哪层验、后端真伪、
  以及**显式排除**的命令与逐条理由(原生对话框 / 截屏 / 电脑操控 /
  启停系统守护进程 / 需真模型的编排 / 依赖外网的 provider 探测 …)。
  排除必须有理由,不允许「没顾上」。

### 变更 — 后端命令面与 runtime 解耦(为能力覆盖层让路)

- `src-tauri/src/lib.rs` 新增 `configure<R: Runtime>()` —— 把命令注册表
  (`generate_handler!`)、托管状态、插件、窗口事件钩子收敛到**唯一入口**,
  生产 `run()` 与能力覆盖层测试**共用同一份注册表**。此前测试若自己维护
  一份命令清单,两份清单迟早分叉,「命令已接线」就成了自说自话。
- `src-tauri/src/events.rs` 的 `forward_agent_events` 同样泛型化为
  `R: Runtime` —— 它只做「读 broadcast → emit 到 app」,没有任何 Wry 专属
  行为,写死 Wry 就等于把**链路的最后一环**(agent 事件 → 前端
  `zhuye_event` 通道)排除在自动测试之外。
- 4 条命令不再把 `tauri::AppHandle` 当参数(`zhuye_set_dock_badge` /
  `zhuye_run_shell` / `zhuye_pick_workspace_folder` / `zhuye_pick_file`)。
  `AppHandle` 等于 `AppHandle<Wry>`,与 runtime 绑死 —— 那几条命令**只能**
  注册到 Wry builder 上,mock runtime 装不下整张注册表,真命令体也就驱不动。
  应用句柄改由托管状态持有(`MinimalAgent::set_app_handle` / `app_handle`),
  生产 setup 注入一次。**线格式不变**(`AppHandle` 本来就不是前端传的参数),
  无原生 runtime 时这些命令走「无句柄」分支:降级但**不崩**。
- `ping` 命令体移到 `src-tauri/src/commands/health.rs` —— 单独成模块才能
  `pub`(命令宏需 `#[macro_export]` 到 crate 根,定义在 crate 根会与导出位置冲突)。
- `.github/workflows/release.yml`:新增 **gate** job(出包前跑
  `tests/run_all.sh static frontend backend`),build job 依赖它;并在出包后
  追加**产物审查**步骤(审刚打出来的包)。顺带修了一个真 bug ——
  build job 的 checkout **漏了 `submodules: recursive`**,核心 crate 全在
  `zhuye-agent/` 里,缺了就编不过。
- `.github/workflows/ci.yml`:新增 `static-audit` job —— 每次 push/PR 都跑
  静态审查层,挡住接线漂移(秒级,不拖慢 CI)。

### 修复 — 能力覆盖层发现的问题

- `tests/helpers/fakeBackend.ts` 的 `zhuye_save_allowlist` 用 `entries` 键,
  而**真后端**用 `prefixes`(前端 `src/utils/commands/allowlist.ts` 用的是
  `prefixes`,正确)。模拟层与真后端不一致 —— 这正是能力覆盖层存在的意义。
- **10 处 clippy 拒绝项**(本仓库自有 crate,此前被 `app-core` 的编译失败
  挡住而未暴露):
  - `app-core/src/pipeline.rs` —— `let...else` 改写为 `?`;
  - `src-tauri/src/commands/mcp.rs` ×2 / `plugins.rs` —— 「同类型转换」
    (`map_err(CommandError::from)` → 直接 `?`);
  - `src-tauri/src/commands/tasks.rs` ×3 / `state/subagents.rs` —— 冗余闭包
    (`map(|x| Arc::new(x))` → `map(Arc::new)`);
  - `src-tauri/src/commands/runtime_status.rs` —— 复杂类型抽成
    `ProviderSection<'a>` 类型别名;
  - `src-tauri/src/commands/skills.rs` —— 文档列表项缩进
    (`clippy::doc_lazy_continuation`)。
  这些此前会让 `cargo clippy --workspace --all-targets` 失败 —— 也就是
  仓库自己的 CI clippy job 一直是红的。发布门禁把它显式化了。
- **测试替身漏了一条命令** —— `tests/helpers/fakeBackend.ts` 没有实现
  `zhuye_set_dock_badge`(前端 `src/utils/notify.ts` 在待办数变化时会
  调它)。之所以没人发现:契约测试提取后端命令名时只扫 `pub async fn`,
  **同步命令整个漏掉**(全仓只有 `zhuye_set_dock_badge` 一条同步命令)。
  已补上替身实现,并把提取正则改成 `pub (?:async )?fn`;L1 静态审查新增
  「测试替身实现了全部已注册命令」一项,让第四方一致性也进发布门禁。

### 修复 — 文档与产物卫生

- `docs/codebase-map.md` / `AGENTS.md` 增补发布门禁入口与分层说明。
- `tests/README.md` 重写为「发布门禁 + 应用级套件」两部分,给出分层模型、
  能力覆盖层的实现原理与运行方式。
- **门禁自身的三个漏洞**:
  - 套件**一条用例都没产出**时,原来算「通过」—— 套件自己坏了(提前退出 /
    忘了写用例)门禁也照样放行。现在判为失败。
  - 整层**跳过**(如本地没构建产物时的产物审查层)原来在报告里显示
    「✅ 通过」,读报告的人会以为审过了。现在显示「⏭ 跳过」,结论里
    明写「N 层未真正审过」;跳过**不**阻断本地跑(发布流水线里用
    `ARTIFACT_REQUIRED=1` 让它硬失败)。
  - 夹具 `harness()` 返回互斥锁守卫,攥着它再调 `invoke()` 会**死锁**
    (自己写探针时踩到)。新增 `common::listen()` 助手(内部加锁、调用即释放),
    并在 `harness()` 文档里写明这个坑。
- **发布审查报告进入发布流水线** —— `release.yml` 的 gate job 用
  `if: always()` 上传 `release-review` 报告与逐层日志(**失败时最需要看它**),
  release job 把它与安装包一起挂到 GitHub Release 上:评审者一眼能看到
  「这批包审过没有、审了什么」。

### 新增 — 核心能力覆盖审计:把「harness 基座的能力」真正在 GUI 里用起来、看起来

此前的工作止于**协议对齐**(Op/EventMsg 有对应命令与类型),但基座的
能力面远大于此 —— 大量能力在 GUI 里既用不到也看不到。本轮以
`docs/capabilities.md`(核心能力 → GUI 覆盖矩阵)为纲,闭合其中六块:

- **权限层接线(安全行为分叉修复)** —— CLI 装了三层权限 store
  (`config.toml [permissions]` > `<workspace>/.zhuye/permissions.toml` >
  `~/.zhuye/permissions.toml`),桌面端**根本没挂**
  `AgentConfig::with_permission_resolver`(`zhuye-permissions` 在
  `src-tauri/Cargo.toml` 声明却从未使用):同一份配置在 CLI 里生效的
  `deny` 规则,在桌面端被静默忽略。现按 CLI(`zhuye-exec` 的
  `apply_permission_layers`)同构装配(`state/permissions.rs`),
  并新增 `zhuye_list_permission_rules` + Settings → Permissions
  分节的「生效的权限规则」列表(只读,按匹配顺序展示)。
- **Skills 列表与运行时对齐** —— 桌面端手写的扫描器扫的是 `cwd`
  而运行时扫 `<workspace>`,且**漏掉** `merge_bundled` 的内置技能:
  GUI 列出的技能少于 agent 实际能激活的。改用核心的
  `zhuye_skills::{scan_skills_dirs, bundled_skills}`,目录与合并
  语义与运行时逐行一致;DTO 补 `bundled` / `whenPaths` / `version` /
  `body` / `pluginId`,UI 加「内置」徽标与路径自动激活条件。
- **会话笔记只读面** —— agent 经 `AddSessionNoteTool` 写进
  `<notes_home>/session-notes/<thread_id>.jsonl` 的持久结论,此前
  **只有写、没有读**。新增 `zhuye_list_session_notes` /
  `zhuye_list_note_sessions` + Memory 视图的「会话笔记」面板。
- **Span 日志(trace 树)** —— Traces 视图此前只读 model-io,从不读
  span 日志:turn → model → tool 的父子链、耗时归因、`zhuye_goal`
  事件全部不可见。新增 `app-core::traces::{list_span_logs,
  read_span_log}`(含树深度推导,父链缺失/成环均有防护)+
  `zhuye_list_span_logs` / `zhuye_read_span_log` + Traces 视图
  「Span 树」页。
- **OS 沙箱有效状态** —— 设置页有 `[sandbox].os_level` 开关,却看不到
  实际是否在 Seatbelt / Landlock 里跑。新增 `zhuye_sandbox_status`
  + 状态栏徽标。(口径后由下方「OS 沙箱开关真正生效」重做)
- **OS 沙箱开关真正生效(此前是死旋钮)** —— `[sandbox].os_level` 是 GUI 里
  唯一一个**写了不生效**的安全开关:核心的 OS 沙箱有三条来源(配置 /
  协议 `sandbox_policy` / env `ZHUYE_SANDBOX_OS_LEVEL`),桌面端此前
  **一条都没接** → `ctx.os_sandbox` 恒为 `None` → BashTool 走
  `OsSandbox::from_env()` → env 未设置时**默认开启** → 配置写 `false`
  也没用,状态栏显示的还是 env 推导值。CLI 侧同样如此(桥接只处理
  `true`,`false` 分支落空)—— 该旋钮在**两个前端**都是死的。
  - `app-core/src/sandbox.rs`(新,纯函数):原始 TOML 里
    `[sandbox].os_level` 是否显式写过 → **没表态走核心基线(开启)**,
    显式值原样;env 优先于配置(与核心 CLI 注释一致)。
  - 每轮提交时在 `Op::UserInput.thread_settings.sandbox_policy` 盖策略
    (开 → `OsSandbox`,关 → `WorkspaceOnly`;核心映射为
    `ctx.os_sandbox`)→ **前台 bash 与后台 bash 同时生效**,配置改动
    下一轮即生效。走协议通道而非改进程 env(Rust 2024 下
    `std::env::set_var` 是 `unsafe`,多线程进程改 env 有 UB 风险),
    且**无条件覆盖**客户端传来的策略(沙箱是安全设置)。
  - 状态口径重做:改用与工具同一个构造器 `OsSandbox::with_enabled`,
    新增 `enabled` / `envOverride` 字段 —— 用户用 env 覆盖时在 tooltip
    里如实标注,否则「拨开关看不到变化」会被当成 bug。
  - 上游残留建议:核心 `SandboxSection::os_level` 应为 `Option<bool>`
    (现在是 `bool` + `#[serde(default)]`,「没写」与「写了 false」在
    核心侧不可区分);桌面端已用「原始 TOML 是否含该 key」侧补齐。
- **Token 计算做深(模型级用量 + 计价可解释)** ——
  - store 侧:`TokenSnapshot` 增 `byModel`(会话内**按模型**累计)与
    `sessionTotal`(真实会话累计 —— 此前「累计 tokens」实为单次值);
    切会话时一并清空(否则 Inspector 的「按模型」挂着上个会话的行)。
  - Inspector:token 段增「模型」行 + 「按模型（会话累计）」子区块;
    「累计 tokens」改用 `sessionTotal`。
  - `/usage` 视图:新增「实时（本次会话）」与「费率」两个区块。
  - `app-core/src/pricing.rs`:用 4 次合成用量**反解**核心静态费率表
    (`price()` 对 usage 线性)得每模型输入/输出/缓存读/缓存写单价 ——
    唯一事实源仍是核心的表,桌面端不持第二份,表更新后 GUI 自动跟随。
  - 逐次压缩明细:`CompactionStats` 增 `records`(封顶 50 条),Inspector
    增可展开的明细列表(此前只有一行 hover 摘要)。
  - 提示词生效正文:`zhuye_get_effective_prompt` 返回当前模型经
    `zhuye_prompt::library().resolve(spec)` 解析后的 section 正文,
    PromptLayersModal 按需展开 —— 模型真正吃到的那段提示词。
- **活跃 agent 接线(GUI 的 Agents 视图此前是死胡同)** —— 核心按
  **名字**找 agent 定义(CLI 用 `--agent`,缺省 `"default"`),桌面端却
  **硬编码 `"desktop"`**,导致两个后果:(1) 用户在 GUI 的 Agents 视图
  创建/编辑的 agent 定义,运行时**永远不加载**;(2) 记忆文件路径由
  agent 名派生,GUI 写死固定 agent 目录、运行时读
  `agent-memory/<agent>/` —— **GUI 里编辑的记忆,agent 根本读不到**。
  修复:新增 `src-tauri/src/agent_state.rs`(活跃 agent 名存桌面端
  偏好 `~/.zhuye/desktop.json`,缺省 `"default"` 与 CLI 一致);线程
  构造改用该名;记忆路径改经**核心的 `zhuye_memory::resolve_path`**
  解析(与运行时 pre_loop 注入逐字一致);旧版固定目录的存量数据
  在启动时一次性迁移(目标存在则不覆盖);新增
  `zhuye_get_active_agent` / `zhuye_set_active_agent`(切换后
  replay 历史并强制重绑,与 provider 热重载同款语义),Agents 视图新增
  「当前活跃」卡片 + 逐条「设为活跃」按钮,Memory 视图新增提示:agent
  未声明 `memory` 作用域时写入内容不会被注入 system prompt。
  另加不变量测试:GUI 记忆路径 == 核心 `resolve_path` 结果。
- **LSP 诊断(Problems)** —— LSP 开着、文件也预热了,但编译/检查器反馈
  **一条都看不到**:诊断只进了 core 的 `DiagnosticRegistry` 被动缓存。
  新增 `zhuye_lsp_diagnostics(path)`(读 core 的
  `LspConnectionManager::diagnostics()`,与核心 `LspTool` 同款「只读被动
  缓存」语义),`LspStatus` 增诊断聚合,Files 视图编辑区下方新增
  **Problems 面板**(当前文件的诊断,随打开轮询)。
- **任务产出 / 停止 / 释放** —— 任务板此前只能看到 subject / 状态 /
  认领人,**看不到 worker 产出了什么**,也停不下卡住的 worker。新增三个
  命令,语义与核心工具**同款**(守卫在命令层):`zhuye_get_task_output`
  (读任务 `output_path`,不阻塞)、`zhuye_stop_task`(守卫
  `in_progress`,退回 pending + 清 owner)、`zhuye_release_task`
  (守卫存在 `claimed_by`,退回 pending + 清 claimed_by/claimed_at)。
  任务板行内加「详情 / 停止 / 释放」+ **详情抽屉**(描述 + 产出路径 +
  产出内容)。
- **MCP 服务管理(扩展机制的自助入口)** —— MCP 是基座最主要的扩展机制,
  但 GUI 此前**只能观测**:加一个 server 必须手改 `config.toml` 的
  `[mcp_servers.<name>]`(Collaboration 视图空态原话就是「Add an
  `[mcp_servers.<name>]` section in Settings → Advanced」)。新增 4 个命令:
  `zhuye_list_mcp_servers`(配置 + 运行状态)、`zhuye_mcp_catalog`
  (核心内置的**精选 catalog**,离线清单 + 安装提示,解决「我不知道能装
  哪些」)、`zhuye_upsert_mcp_server` / `zhuye_delete_mcp_server`
  (改内存 config → 经**核心 `mcp_server_configs()` 编译校验**(非法配置
  不落盘)→ 落盘 → 运行时起停 + 注册/反注册其工具)。运行时起停复用
  `mcp::start_one_server` / `stop_one_server`,与启动时的 `bootstrap_mcp`
  同款路径(含 `McpToolInvoked` 事件通道)。Collaboration 视图新增
  **McpManager 面板**:已配置列表(运行状态 + 失败原因 + 删除)、新增表单
  (stdio command+args / http+sse url)、精选 catalog 一键加入。
- **插件管理** —— GUI 此前只能看到插件带来的 **slash 命令**:装了什么、
  哪个加载失败、启用哪些、marketplace 有哪些全部不可见;启停只能手改
  `config.toml` 的 `[plugins] enabled_plugins`,卸载只能手改
  `installed_plugins.json`。新增 `zhuye_list_plugins`(已装 + 是否启用,
  启用态与运行时挂载集合同源)、`zhuye_list_marketplaces`、
  `zhuye_toggle_plugin`(改 config → 落盘 → 核心 `reload_plugins`
  diff 同步,挂/卸不打断会话)、`zhuye_uninstall_plugin` /
  `zhuye_install_plugin`(经核心 `PluginManager`,含 manifest 校验)。
  Collaboration 视图新增 **PluginsPanel**(启停开关 + 卸载 + marketplace
  + 本地安装表单,目录选择器复用既有的 `zhuye_pick_workspace_folder`)。
- **工具注册表补齐(agent 侧「能不能用」的关键缺口)** —— 桌面端此前只注册
  **15 个基础工具**,缺三族:① 任务工具(`zhuye_task::register_task_tools`)
  —— GUI 建的 task,agent **既看不到也改不了**,任务板对 agent 是单向的;
  ② 会话笔记工具(`AddSessionNoteTool`)—— agent 写不了笔记,本次新增的
  笔记读取面**永远是空的**;③ 子代理 `call_<role>` 工具 —— agent 无法
  委派子任务,Inspector 的子代理区块**永远是空的**。CLI 三族都注册
  (`zhuye-exec` 的 `bootstrap_m5` + `headless.rs`),两个前端能力不一致。
  新增 `state/subagents.rs`:任务工具进程级注册、笔记工具每会话注册
  (store 路径含 thread id)、子代理按 CLI 口径合并 spec(TOML >
  workspace md > home md > 硬编码 explorer)并把 `call_<role>` 补进
  always-on 可见集(否则模型请求里没有子代理 schema,LLM 永远无法委派)。
- **运行时状态可观测(S 级批量)** —— 四项基座有、GUI 完全看不到的「系统此刻
  怎么了」,补齐只读面:① **凭证池健康度**
  (`zhuye_credential_pool_status` → Inspector;核心的 cooldown 集合是私有
  字段,用 `healthy_clients()` 的健康集合反推「总数 − 健康 = 冷却中」,冷却
  **原因**在核心内不公开故不编造);② **已完成的子代理调用**
  (`zhuye_recovery_state` → Inspector;读 core 的 `SubagentRegistry` 快照,
  回答「agent 刚才派了哪些子代理、结论是什么」);③ **记忆分段**
  (`zhuye_memory_sections` → Memory 视图;用 core 的 `split_sections` 按
  `## ` 切分 + 注入预算占用 —— GUI 此前显示整份原文,而 agent 实际吃的是
  切分 + 筛选后的条目);④ **配置位置与分析健康度**
  (`zhuye_config_info` → Settings 侧栏顶部;手改 config.toml 的用户终于
  知道应用读的是哪个文件)。
  AST 语言网格**有意不接**:核心的 grammar 由 `lang-*` feature 编译,桌面端
  未启用任何 grammar → 列表恒为空,启用会把 tree-sitter 语法包拉进桌面
  构建(独立的构建决策,非接线缺口)。
- **又一批能力面** —— ① **worktree 状态**(`zhuye_list_worktrees` → Git
  视图;核心的 worktree 状态在 `ToolContext` 里读不到,但 worktree 文件系统
  可见 —— `git worktree list --porcelain` + 核心 `worktree_dirty` 判脏,
  标出 `isolated` 与 **`stranded`**(隔离 + 有未提交改动 → 改动还没落回
  主分支,丢工风险));② **MCP 资源 / prompt**
  (`zhuye_list_mcp_resources` / `_prompts` → McpManager;三大原语里此前
  只有 tools 对用户可达,现直接问 rmcp peer,与核心 `ListMcp*Tool` 同源);
  ③ **子代理 spec**(`zhuye_list/get/save/delete_subagent_spec` → Agents
  视图新增页签;与 agent 定义是两套东西,此前 `call_<role>` 工具的来源
  **无任何编辑面**,现按运行时同款口径合并(TOML > workspace md > home md
  > 硬编码 explorer),编辑器改原始 md,写前由后端 `parse_subagent_str` 校验);
  ④ **BM25 搜索**(`zhuye_search_files` 增 `rank` 参数 → Search 视图;
  复用核心 `zhuye_tools::bm25::{tokenize, rank_lines}`,`k1=1.2`/`b=0.75`
  与核心 grep 工具逐字一致);⑤ **Hook 事件类型**
  (`zhuye_list_hook_events` → Hooks 视图;此前只列 name/kind/enabled,
  用户不知道能在哪些时机挂 hook、能做什么决策,现列出 12 个事件 + 可用决策)。
- **Pipeline 配置编辑** —— 此前 GUI 只能**跑**一个已有的 TOML 文件(还得
  手写),新增拓扑只能靠「手改文件 + 跑失败才知道写错了」。新增
  `zhuye_validate_pipeline`(校验走核心 `Pipeline::from_toml`,与**实际运行
  同一条路径**;结构摘要只读顶层 `nodes` 表,不复刻核心 schema)、
  `zhuye_list_pipeline_configs` / `zhuye_save_pipeline_config`
  (落盘 `~/.zhuye/pipelines/<name>.toml`,**写前先校验,非法不落盘**)。
  Collaboration 视图新增 Pipeline 编辑器(TOML 文本框 + 防抖实时校验 +
  节点徽标 + 缺 team 提示 + 保存)。
- **安全扫描** —— 审计初稿把核心的 `zhuye_integration::security_scan`
  标为「上游 stub」,**核实后是错的**:它是**真实实现**(`cargo audit`、
  30s 超时、管道排空、IO 错误落结构化报告而非 panic)。新增
  `zhuye_run_security_scan`(阻塞调用放 `spawn_blocking`,不占住 async
  worker)+ Settings → Advanced 的「安全扫描」卡片。
- **审计结论修正**:① `zhuye-integration` 的安全扫描**不是** stub;② 核心的
  `TodoWriteTool` **工具本身是实装的**(占位的只是它的 `manager` 字段 ——
  上游注释「Phase 1 不用,仅占位避免破坏 register_all 签名」指该字段)。
- **agent 的 todo 清单(`TodoWrite`)** —— 核心把清单写进
  `ToolOutput.metadata.todos`(`{ content, status, activeForm }`,整体覆盖
  语义),此前 GUI **完全看不到**。现由 reducer 在 `tool_call_end` 分支按
  `toolName === 'TodoWrite'` 提取到 `AgentState.todos`,Inspector「概览」新增
  Todo 清单面板(完成数 / 总数徽标 + 每项状态徽标 + 已完成项删除线)。
  纯前端接线,零后端改动。
  > 注:核心 `TodoRow` 带 `rename_all = "camelCase"` → 线上字段是
  > **`activeForm`** 而非 `active_form`;reducer 同时接受两种写法。
- **能力覆盖矩阵文档** —— 新增 `docs/capabilities.md`:基座 30+ 能力族
  逐项标注 ✅ / 🟡 / ❌ / ⛔,含本轮闭合项的根因说明,以及剩余 1 项
  (**需上游变更**:todo 清单**只出不进** —— 基座无消费方,清单没回灌
  模型上下文,LLM 写完即忘)。
  缺口(按用户感知价值排序、含落点与规模估计)与 2 项需上游 API 变更的
  说明(`GoalController` 无公开 `GoalState` 读取口;todo 清单回灌需上游
  reducer)。
  > 原先并列的「`[sandbox].os_level` 语义差」已由本批次的「OS 沙箱开关
  > 真正生效」在**桌面端闭环**,不再是缺口。
- **反向审计:「有命令无界面」的三处漏网** —— 换成矩阵自己的判定标准
  (「命令存在 + 前端有消费面」两项都满足)去扫**全部** 182 个后端命令
  与 114 个前端包装,而不再只问「基座有什么没接」。
  - 扫描结论:**零死命令**;12 个前端包装无界面消费,逐个核实后分三类
    (详见 `docs/capabilities.md` §3.20 的分类表)。
  - **Markdown 转录导出有入口了** —— 命令面板新增「导出当前会话(Markdown)」
    (核心 `to_markdown` + 用量小节)。此前 GUI 只能导出 JSON 原始记录,
    核心的 `to_markdown` 能力**完全用不到**。
  - **更新检查有界面了** —— 新建 `src/features/settings/sections/UpdatesSection.tsx`
    (正是 `AGENTS.md` 同步检查表点名的路径,此前**文件不存在**):当前版本、
    点按探测、「已是最新 / 有新版 vX」徽标、发布说明、发布页链接;探测失败
    **如实展示** `error`。顺带把后端 `UpdateInfo` 的 DTO 改成 camelCase
    (桌面端出线约定,此前是 snake_case)。
  - **两条「有类型无渲染」的事件接上了** —— reducer 里 `plan_step` 与
    `plugin_loaded` 的分支原本是 `return {}`(注释写着「TODO:接入 plan
    步骤 UI」/「TODO:展示到 plugins panel」):**事件在流里,界面上什么
    都不发生**。
    - `plan_step` → reducer 按 `index` 就地更新或追加(与核心 TUI 语义
      同构),Plan 视图新增「执行进度」清单。此前 agent 执行已批准的 plan
      时**执行到哪一步完全不可见**(GUI 只在审批前展示 plan 正文)。
    - `plugin_loaded` → reducer 记 `store.loadedPlugins`(进程级),Plugins
      面板新增「运行时已挂载」列表。此前只能从**配置**反推「装了什么」,
      看不到**运行时真正挂载了什么**。
  - **协议文档过期订正** —— `docs/protocol-bridge.md` 的事件表此前漏登
    `plan_draft_updated` / `plan_step` / `plugin_loaded` 三个事件,段落
    计数停在升级前(Lifecycle 5→7、Plan 5→7,新增 §3.12 Plugin / Quota);
    能力矩阵的「43/43 EventMsg」也过期 —— 实际是 **45/45**(逐条核对)。
  - **团队可建可改可删** —— §3.20 反向审计里唯一一个还属于**基座能力**
    的缺口。核心 `TaskManager::upsert_team` / `delete_team` 早已实现
    (存储 `~/.zhuye/teams/<name>.json`,与 CLI/TUI 共享),GUI 却只能
    在列表选择器里点一下切到某个 team —— 想加团队只能**手写 JSON**。
    任务板头部新增「团队」按钮 → 团队管理面板(列出 / 新建 / 编辑 /
    删除 + 成员增删行)。口径与核心对齐:`lead_agent_id` 前端按
    `team-lead@<name>` 推导(核心会校验,不该让用户手填必然量)、名字规则
    `[a-z0-9_-]{1,64}` 与核心 `validate_team_name` 一致。顺带订正 TS 侧
    把 `created_at` / `joined_at` 标成 `number | string` 的类型错误 ——
    核心 `SystemTime` 的 JSON 形态是 `{ secs_since_epoch, nanos_since_epoch }`。
  - **「始终允许这条命令」写进核心权限层(消灭第二套真值)** —— 桌面端
    原本有一套私有的 `~/.zhuye/approval_allowlist.json`(前缀匹配),
    后端注释描述的「审批弹窗勾选 Always allow」流程**从未在 GUI 存在**。
    但核心 `zhuye-permissions` 已是同一件事的正规实现,且真值唯一
    (CLI/GUI 共用)、**写完即生效**(核心 resolver 每次评估都重读文件)、
    可见(Settings → Permissions 列表实时显示)—— 所以本轮**没有**再接
    一套机制,而是把审批弹窗的「始终允许」直接写进核心的用户级权限文件。
    授权范围刻意保守:Bash = **整条命令**精确匹配(不用「首词 + 通配」,
    那会顺带放行 `rm` / `curl|sh`);只读工具 = 整个工具;**写类工具不给
    按钮**(核心规则模型没有路径维度,放行整个写工具等于一次性打开
    AcceptEdits)。
- 审计结论(有意不接线的项):`Op::RegisterTools` /
  `Op::ToolExecutionResponse` / `EventMsg::ToolExecutionRequest` 为
  serve 模式 SDK 远程工具专用(文档已记录);`zhuye notes` 经 M4
  bootstrap 自动装配(工具面已通);CLI `doctor` / `security audit`
  为维护工具,GUI 由 health / About 覆盖。

### 新增 — submodule 能力全量接线收尾:traces / discussion / pipeline + 协议类型对齐

对照 submodule 全部 crate 能力面(protocol Op / EventMsg 全变体 + CLI
`zhuye` 子命令)审计 GUI 接线状态,补齐最后三块未接线能力与一处协议
类型漂移:

- **Traces(模型调用记录)**:新增 `zhuye_list_traces` /
  `zhuye_get_trace` 命令(`app-core/src/traces.rs` 只读包装
  `zhuye-telemetry` 的 model-io JSONL,支持前 8 字符前缀定位)+
  `/traces` 路由的 TracesView(session 摘要列表 + 逐条调用详情:
  模型 / 耗时 / 来源 / token 用量 / 脱敏请求响应)。CLI
  `zhuye traces ls / show` 的 GUI 对应。
- **多 agent 讨论**:新增 `zhuye_list_discussions` /
  `zhuye_run_discussion`(`app-core/src/discussion.rs` 重组
  `zhuye-discussion` 的 LLM 组装,provider 不可用降级 `run_noop`,
  与 CLI 同语义)。运行期间 Collab* 事件经 `event_sink` 桥进
  session broadcast —— 前端 collab_* reducer(此前为死代码路径)
  实时渲染,`agent store` 的 `collabSessions` 状态首次有了 UI 消费方。
  Collaboration 视图新增「多智能体讨论」区(历史列表 + TOML 配置
  选择 + 运行 + transcript 展示),替换原「后续阶段添加」占位卡。
- **DAG 流水线**:新增 `zhuye_run_team_pipeline` /
  `zhuye_run_pipeline`(`app-core/src/pipeline.rs`,registry 从配置
  引导、`ZHUYE_MODEL=mock` 可离线跑通)。team 预设四阶段
  (plan → prd → exec → verify)+ TOML DAG 两条入口,与 Squad 视图
  共享 `~/.zhuye/tasks|teams/` 存储。Collaboration 视图新增
  「团队流水线」区。
- **`zhuye_pick_file`**:原生文件选择框(`tauri-plugin-dialog`
  Rust API,扩展名白名单过滤),discussion / pipeline 的 TOML 配置入口。
- **协议类型对齐**:Rust `EventMsg` 的 `submission_closed` 变体补进
  TS `EventMsgType` / `EventMsgByType`(此前手动同步漂移;reducer 补
  no-op case 保穷尽性守卫)。Desktop 内嵌线程不发该事件(serve SDK
  专用),纯类型完整性修复。
- 审计结论(有意不接线的项):`Op::RegisterTools` /
  `Op::ToolExecutionResponse` / `EventMsg::ToolExecutionRequest` 为
  serve 模式 SDK 远程工具专用(文档已记录);`zhuye notes` 经 M4
  bootstrap 自动装配(工具面已通);CLI `doctor` / `security audit`
  为维护工具,GUI 由 health / About 覆盖。
- 测试:app-core 新增 traces / discussion / pipeline 单测(81 通过);
  前端新增 TracesView / CollaborationView 编排区测试 + fakeBackend
  新命令 handler + 路由矩阵条目(1009 通过);Rust 132 通过。
- 文档:`protocol-bridge.md` §2.0 命令表(七条新命令)+ §3 事件表
  (`submission_closed`)同步。

### 新增 — submodule v1.6.1 接线:提示词层 + 模型级 token 统计

submodule `af0483b → e4bc182`(12 个提交)引入 v1.6.1 提示词层外置、
模型级 token 统计与记忆访问审计。本次把这些能力接到 GUI:

- **提示词层(`/prompt`)**:`Op::PromptCommand { action }` 是新增 Op 变体
  (协议内联判别联合 `PromptAction::List` / `PromptAction::Switch`)——
  按 AGENTS.md 的「所有 Op 变体 → Tauri 命令」不变量,新增
  `zhuye_prompt_command`(`commands/prompts.rs`)+ 前端 IPC 包装
  (`utils/commands/prompts.ts`)。应答事件 `EventMsg::PromptList` /
  `EventMsg::PromptSwitched` 补进 TS `EventMsgType` / `EventMsgByType`
  + reducer(写 `store.prompt`,**进程级** —— 提示词库不随会话切换重置)。
  新增 `PromptLayersModal`(展示当前模型 / 生效层 / 可用层 + 「重新扫描」
  按钮),`/prompt` slash 展开它;重扫应答按协议约定弹「提示词已刷新」toast。
- **模型级 token 统计**:新增 `zhuye_session_stats` /
  `zhuye_all_model_usage`(`app-core/src/stats.rs` 只读包装
  `zhuye-rollout` 的 `session_stats` / `all_model_usage`,与 CLI
  `zhuye session stats` 同源,桌面端不复刻聚合)。新 `/usage` 视图
  (当前会话统计 + 按模型拆分表 + 全部会话合计),`/usage` slash 路由到
  该视图,ActivityBar 加「用量」入口。
- **`TokenCountEvent.model`**:协议新增模型级字段(本轮命中的模型 spec),
  TS `TokenCountPayload` / `TokenSnapshot` 同步(reducer 落 `model`,
  旧引擎不上报 → `null`)。
- **记忆访问审计 + 压缩 token 前后量**:协议 `RolloutRecord` 新增
  `MemoryAccess` 变体,`Compaction` 新增 `before_tokens` /
  `after_tokens`,`TokenCount` 新增 `model` / `provider`。Markdown 导出
  (`zhuye_export_session_markdown`)据此补齐:记忆读写审计行、压缩前后
  token 与节省量、文末「Usage」段(复用 `app_core::stats` 的规范聚合)。
  `SessionStats` 相应暴露 `memoryReads` / `memoryWrites` /
  `compactionTokensSaved`,在 `/usage` 视图展示。
- **`AgentDefinition.source`(v1.6)**:协议新增 `source: SystemPromptSource`
  (`custom` / `builtin_default`)—— 决定 system prompt 用用户 md 原文
  还是按模型从提示词库解析 `system.main`。前端 `ZhuyeAgentDef` 同步该
  字段;桌面端 agent 文件的 frontmatter **不写** `source`(上游 parser 对
  文件来源强制 `Custom`,写了也会被覆盖),`BuiltinDefault` 只属引擎自带
  的默认 agent。
- **编译断裂修复**:新增协议变体打破了两处穷尽匹配 —— `state/activity.rs`
  的 `EventMsg` match(补 `PromptList` / `PromptSwitched`)与
  `commands/export.rs` 的 `RolloutRecord` match(补 `MemoryAccess`)。
- **子模块指针**:`zhuye-agent` → `e4bc182`。
- 测试:app-core 新增 stats 聚合单测(3 通过);`commands/export.rs` 抽出
  纯渲染函数并补 6 条单测(记忆审计 / 压缩 token / Usage 段);前端新增
  reducer 用例(`prompt_list` / `prompt_switched` / `token_count.model`)+
  slash 用例(`/prompt` → `prompt_list`、`/usage` → `open_usage`)+
  UsageView / PromptLayersModal 视图测试 + fakeBackend 新命令 handler +
  路由矩阵 `/usage` 条目。Rust 149 通过,前端 1023 通过。
- 文档:`protocol-bridge.md` §2.0 命令表(三条新命令)+ §3.2
  (`token_count.model`)+ 新增 §3.11 提示词层事件表同步。
- 审计结论(本轮新增的有意不接线项):
  - `zhuye_protocol::bash_command`(`BASH_COMMAND_KEYS` /
    `resolve_bash_command` / `split_shell_segments`)是 BashTool 参数解析
    与 `zhuye-permissions` shell_pattern 匹配之间的**内部契约**,
    桌面端不解析 Bash 工具参数、不做 shell 权限匹配 —— 由引擎承担。
  - `zhuye_protocol::text`(`truncate_chars` 等)是 Rust 侧按字符边界
    截断的工具函数;桌面端的截断在 TS 侧(`String.slice` 本身按 UTF-16
    码元安全),不重复实现。
  - `zhuye_telemetry` 的 `list_span_log_files` / `read_span_log_file`
    (span 日志)目前**无 CLI / GUI 对应面**(CLI `zhuye traces` 只读
    model-io),桌面端 Traces 视图与 CLI 保持同口径;span 读取面留待
    后续有明确用户需求时再接。
  - `zhuye::ZhuyeBuilder::with_telemetry` 不适用 —— 桌面端内嵌
    `zhuye_core::AgentThread`(经 `MinimalAgent`),不走 `ZhuyeBuilder`。

### 新增 — 插件系统接线(v1.x):`[plugins]` 挂载 + `/plugin:*` 命令展开

子模块 `f7a8f24 → b359883`(插件运行时自 zhuye-exec 下沉为
`zhuye-plugin` 独立 crate)后,GUI 侧完成与 exec/serve 同构的接线
(`src-tauri/src/state/plugins.rs`):

- **插件挂载**:真实会话 rebind 时异步挂载 enabled 插件的五类能力
  (skills / agents / MCP servers / slash 命令 / hooks),挂载与线程同寿
  —— 每次 `construct_thread` 卸旧装新(`plugin_mount_lock` 串行化,
  后完成者赢);占位线程不挂载。插件 agents 能力经最小 `SubAgentFactory`
  (不注册内置子代理 spec)挂载;插件 MCP server 用挂载级专用 manager
  (lifecycle 事件 v1 暂不透传前端)。`PluginLoaded` 事件经 session
  broadcast 透传。
- **命令展开**:`zhuye_submit` 投递前对 `Op::UserInput` 首个 Text 条目
  做 `/plugin:ns:name args` 展开(命中 → 命令正文 + `Submission.
  source_command` 标注;未命中透传;命令文件读取失败报错给前端,消息
  不投递)。steer 与其他 Op 不展开(与 exec submit 边界一致)。
- **配置热重载**:设置保存时 `[plugins] enabled_plugins` 变更走轻量
  diff 同步(不动线程);provider 栈变更触发的 rebind 全量重挂。
- **插件 MCP lifecycle 透传**:插件 server 的 Started/Failed 复用
  `mcp::spawn_mcp_lifecycle_forwarder` 推 session broadcast,前端与
  用户 MCP 同通道可见。
- **Composer 斜杠菜单**:新增 `zhuye_list_plugin_commands` 命令 +
  `usePluginCommands` hook(Composer 挂载即重取),已挂载插件的命令
  追加进弹层候选(展示 frontmatter description);引擎对插件命令
  **直通提交**(内置命令优先,插件不可劫持内置语义),展开仍由后端
  submit 边界统一做 —— 前端保持无命令文件 IO。未挂载时与未知命令
  同路径 reject,提示真实。
- **自动受益的上游修复**(无需 GUI 改动):plan 审批信号回传
  (`plan_approved` 事件真正发出,PlanReadyModal 关闭链路打通)、
  bash seatbelt/Landlock 修复、skills always-on 修复、goal 模式 spec
  回退修复。
- 已知 v1 边界:插件管理 UI(marketplace 安装/启停)留后续批次。
- 文档:`protocol-bridge.md` §2 命令表 + §3 Submission 信封
  (`source_command`)同步。

### 变更 — zhuye-agent 子模块升级(v1.4 批次)+ steer / 子代理可观测全链路接线

子模块 `31c6e72 → f7a8f24`(本地 2 个与远端同补丁的重复提交已对齐为
上游改写后的历史,合并冲突就地消解)。升级适配与接线:

- **工作区清单**:根 `Cargo.toml` 镜像新增 `zhuye-bm25`(自
  zhuye-tools 抽离的叶 crate)、`tiktoken-rs`、`pyo3`;`reqwest` 对齐
  上游补 `gzip` feature(workspace 继承以外层声明为准,缺失会静默丢
  gzip 解压)。
- **新事件(3)**:`tool_call_output_delta`(工具输出流式增量,reducer
  no-op 保穷尽)、`subagent_progress` / `subagent_status`(子代理可观测
  双通道);前端 `src/types/protocol/event.ts` 类型补全。
- **新 Op(2)接线**:`zhuye_steer` / `zhuye_query_subagents`
  (`commands/agent.rs` + IPC 包装)。
  - **Steer 真实化**:Composer「转向」模式从「中断 + 重发」升级为
    v1.4 A2 真·转向 —— 不打断当前 run,消息经 `Op::Steer` 进转向队列,
    下一个 pre_loop 安全点注入;纯文本按 `now`(用户中途说话),带附件
    按 `attachment`(参考资料)。引擎注入不发协议事件(仅落
    recorder),`store.steer` 乐观渲染插话;steer 失败按引用回滚乐观项。
  - **子代理面板**:Inspector 概览新增子代理区块 —— `subagent_progress`
    滚动 feed(封顶 200 条)+ `subagent_status` 状态快照(角色/状态/
    迭代数/token);turn 收尾且出现过子代理活动时自动刷新快照,亦可
    手动刷新。会话切换(hydrate/clear/reset)复位。
- 文档:`protocol-bridge.md` §2 / §3.3 / §3.10 / §6 同步。

### 修复 — `/goal` 在首页输入后「什么都没发生」（未建会话、无反馈、goal 被静默丢弃）

core 的 `EnterGoalMode` 只做一件事：构造 `GoalController` 挂入当前线程
（每轮 turn 结束自校验,未完成则 steering 续作）—— **不启动 turn、不建
会话**。GUI 旧实现把它原样提交：在首页（无任何绑定会话）输入 `/goal`
时,goal 挂到 install 时的幽灵线程上 —— 无会话创建、无消息、无 toast;
切进任何会话时 rebind 重建线程,挂载的 goal 又被静默丢弃。

新契约（GUI 语义：`/goal <描述>` = **开目标会话**）：

- **会话守卫**：新增 `useEnsureSession` hook —— 无会话时
  `zhuye_create_session` + 路由切换,并轮询 `loadedSessionId` 等
  ChatView 的 bind → hydrate 序列完成（提交 op 前必须等绑定,否则 op
  落到 rebind 前的旧线程;超时 10s 显式报错而非静默挂错）。
- **立即启动循环**：arm（`enter_goal_mode`）后**以目标文本为首条消息**
  提交 —— 两个 op 经同一 mpsc 保序,首轮 turn 结束时校验器必然就位,
  agent 立刻开始朝目标工作,循环滚动直到 met/blocked/预算耗尽。
- **可见性**：启动成功 toast（含目标摘要）;Composer 控制条新增
  🎯 goal 徽标（前端投影,会话切换/`/goal clear` 后消失 —— goal 挂在
  线程上,rebind 即丢,协议层尚无 goal 事件,真实状态展示待上游）。
- 斜杠 submission `enter_goal_mode` 更名 `start_goal`（slashEngine →
  dispatchSubmission;Composer 与命令面板两条路径共用同一编排）。
  `/goal clear` 语义不变（ExitGoalMode）。

### 修复 — `[active].credential` 悬空导致每次请求报 ALL_CREDENTIALS_EXHAUSTED (0 tried)

`[active].credential` 指向不存在的凭证 label 时(配置手改 / 凭证改名后残留,
如钉着 `"default"` 而池里只有 `"MiniMax"`),model spec 显式解析链
(env > 钉住条目 > 段级)返回 None → 线程构造静默降级到 `"stub/test"` →
路由池没有 stub provider → **每次对话报
`ALL_CREDENTIALS_EXHAUSTED: all credentials exhausted (0 tried)`**,
而池里明明有可用凭证、额度充足 —— 一个可自愈的配置问题被放大成硬故障。

- **spec 兜底**（`state/agent.rs::resolve_model_spec_with_fallback`）：显式
  解析失败时回退到 active provider 下**第一个带 model 的凭证条目**，与
  `next_for` 对悬空 preferred 的「静默回落轮询」语义对齐。接入线程构造
  （install / thread_factory / 热重载）三处。
- **降级判定同口径**：`compute_degraded_reason` 改用兜底后的结果 —— 有
  可用凭证就不再挂「未配置模型」黄点；真没有任何带 model 的凭证时仍诚实
  降级。
- 彻底解法在上游 `zhuye-config::resolve_model`（悬空钉住回落首个凭证），
  待随下次 submodule 升级生效；本修复已让桌面端不再受此配置形态影响。

### 新增 — 基于历史会话 fork 出子会话（支持按轮分叉）

会话列表的 kebab 菜单新增「Fork」入口（侧边栏与 /sessions 全量视图共用）：
点击后内联输入分支名（默认 `manual`，与 CLI 一致），确认即把该会话的完整
历史复制为一个新子会话，并自动切换过去（ChatView 挂载 → bind + replay
即得全部历史，可从 fork 点继续对话）——原会话保持不变。GUI 此前完全没有
fork 入口（CLI 专有 `zhuye session fork`）。另外 ChatView 的「正在查看
会话」横幅右侧也加了 Fork 按钮 —— 查看历史对话时一键开分支（默认分支名，
成功后 toast 提示子会话 id 并切换）。

**按轮分叉**：消息流中每个已结束 turn 尾部 hover 出现「从此轮 Fork」按钮
（`turn.id` 即 rollout 的 turn_id）——例如 5 轮对话想从第 2 轮重新开始，
点第 2 轮的按钮即得只含前两轮内容的子会话；分支名自动记为 `fork@<轮次>`
（写入子会话自定义名，列表中可辨 fork 点）。流式中的 turn 不作为 fork 点。

- **后端**：新增命令 `zhuye_fork_session`（`commands/sessions.rs`），包装
  core 既有的 `rollout_index::fork_with_history`（子会话继承父 SessionMeta
  model，父文件 append `Fork` 血缘 marker；`up_to_turn_id` 截至某 turn
  含——横幅按钮全量复制传 None，按轮入口传该轮 turn_id），并把分支名写成
  子会话自定义名（`_names`，列表中直接可辨）；同步 IO 包 `spawn_blocking`。
- **前端**：`useSessions` 新增 `fork` mutation（成功后失效会话列表缓存）；
  `SessionItemMenu` 新增 fork 菜单项 + 分支名内联表单（复用 rename 表单
  模式）；`Sidebar` / `ThreadsView` 经 `onFork` 接线，fork 成功后路由切换
  到子会话；`MessageList` 新增 `onForkTurn`（每轮 hover 按钮，ChatView
  下发处理链：fork → toast → 切换子会话）。

### 新增 — 剪贴板图片附件预览 + 原生文件拖拽进对话框

- **原生文件拖拽**：此前 Composer 的拖拽走 DOM `dataTransfer.files` ——
  Tauri 的 WKWebView(macOS) 下 Finder 拖入的文件根本不进该通道，拖拽实际
  不可用。现在经 `getCurrentWebview().onDragDropEvent` 订阅原生拖拽事件
  （`src/utils/dragDrop.ts` 降级封装，非 Tauri 环境回退 DOM drop 兜底）：
  拖悬时输入卡片高亮 + 提示层；图片（png/jpg/jpeg/gif/webp/bmp）经新命令
  `zhuye_read_image_base64` 读字节转 data-URL 走 inline image 附件
  （core 的 `LocalImage` item 尚未接通，必须以字节提交），其余文件添加
  真实路径的 file mention（由 agent 的 `/read` 按需读取）。
- **图片缩略图预览**：附件条的 inline image 从文字 chip（`🖼 inline
  (image/png)`）改为真实缩略图（data-URL 直接作 `<img src>`，36px
  圆角 + mime 标签），粘贴 / 选择器 / 拖拽三条管线共用。
- **后端**：新增应用命令 `zhuye_read_image_base64`（`commands/files.rs`），
  不做工作区沙盒（拖拽来源任意），扩展名白名单 + 20 MiB 上限防 IPC
  payload 失控。

### 改进 — 工具调用与输出合并同框

工具调用和它的结果此前渲染为两个独立折叠框（调用框 + 「输出」框），视觉
碎片化且调用/结果对应关系要靠位置猜。现在 `MessageList` 把 `tool_call` 与
按 `callId` 配对的 `tool_output` 分组为单个 `ToolCell`：展开后 raw args 在
上、输出在下（带小节标签），edit/write 的 unified diff 用 DiffViewer 内嵌
且**默认展开**（沿用旧独立 diff 框的行为，流式期间 diff 后到也会自动展开）。
无配对调用的孤儿输出（回放数据缺 tool_use 块时）保持原独立折叠框渲染。

### 修复 — 工具调用渲染位置漂移 + Yolo 档切换回弹

- **流式文本分段**：一轮 turn 常含多次模型迭代（文本 → 工具调用 → 文本
  …）。此前 `upsertDelta` / `upsertThinking` 把整轮文本都向**首个**文本
  item 回溯合并，工具调用在视觉上全部被挤到对话流底部、与正文时序错位。
  现在只向**末尾**同类 item 拼接（`finalizeAssistantText` 同口径）：工具
  item 插入后新文本另起气泡，渲染顺序与事件流的真实时序一致。
  （注：历史回放仍只显示落盘的最终 assistant 消息 —— rollout 每轮只记
  `latest_content`，中途工具调用链未持久化，需上游 recorder 改进。）
- **Yolo = bubble**：core v1.3 安全基线把 `SetPermissionMode(Bypass)` 一律
  降级为 Prompt（blanket bypass 不再是合法运行时状态），GUI 的 Yolo 段
  此前仍发 `bypass`，表现为「点 Yolo 自动弹回询问、bash 照样审批」。Yolo
  段改映射 `bubble`（自动批准非高危工具 + 非阻塞气泡通知；高危操作仍强制
  人工确认）。`permission_bubble` 事件从合成 pendingApproval（会渲染成
  无法应答的阻塞 modal）改为 toast 通知。设置 → Permissions 移除 bypass
  卡片，bubble 描述文案同步修正。

### 修复 — 未配置 hooks 时内置 verification hook 污染每个会话

用户只发一句问候，模型却回复大量「收到系统提醒 / 测试失败 / 确认状态」
自检文本（如 `cargo: command not found`）：`[hooks]` 未配置时所有内置
hook 默认全开，其中 verification（Stop hook）对**每个 turn** 无条件跑
`cargo test`；桌面端 Finder 启动没有 `~/.cargo/bin`（或工作区无 Rust
项目）时命令 exit 127，被当成「测试失败」注入假提醒并**否决 turn 完成**，
强迫模型连答数轮。两层修复：

- **GUI 侧（本仓库）**：`thread_factory` 构建 hook 引擎改为**显式启用**
  语义 —— `[hooks]` 未配置 = 不挂任何内置 hook（与 headless serve 的
  `hooks_explicit_only` 同一原则）。需要 hook 的用户在 config 显式写
  `[hooks] enabled = [...]`。
- **上游（ZhuYe `31c6e72`）**：verification hook 把 exit 127 /
  spawn 失败 / 信号终止视为「无法验证」→ 放行 + warn 日志，不再与真实
  测试失败（exit ≠ 0）混为一谈；超时仍按失败处理。

### 修复 — FINAL ANSWER 标记泄漏 + 模型思考过程视觉分级

- **思考分段加固**：`splitAssistantText` 的 `<think>` 识别从"任意位置首现"
  收紧为**行首锚定 + 代码围栏感知**（围栏内的 `<think>` 字样是代码内容不
  误判），并支持 `thinking` / `thought` / `reasoning` 别名标签；行文中
  内联出现的 `<think>` 字样保持原文。三类思考路径的归属：Anthropic 原生
  thinking 块与 OpenAI 兼容端点 `reasoning_content` 字段走 ThinkingDelta
  事件（上游已支持）；标签混入正文由本模块拆分；无标签纯文本泄漏原理上
  不可检测，不处理。
- **FINAL ANSWER 标记不再渲染**：系统提示词（所有模式）与 nudge /
  auto-continue 提醒都要求模型以 `FINAL ANSWER:` 收尾，模型（尤其
  MiniMax-M3）会把标记照字面回显到答案里。渲染层在展示前剥离行首标记
  （容忍 `**` / `>` / 列表符修饰）及 `<answer>` 模板占位符行，正文数据
  原样保留。
- **上游配合（ZhuYe，随下次 submodule 升级生效）**：运行时没有任何
  代码消费该标记（turn 收尾判定 = 模型不再调工具，ReAct 本就等待自然结束），
  常驻注入系统提示词纯属输出污染 —— 已从 ephemeral 提示词移除；收敛模板
  只保留在真正需要强收口压力的边路（nudge / max-iterations force-final /
  auto-continue）。
- **`<think>` 推理折叠显示**：MiniMax M3 / DeepSeek 系模型把推理以
  `<think>…</think>` 标签混在正文流式输出（而非 Anthropic thinking 块），
  此前按正文渲染。现在渲染层把思考段拆分为独立的可折叠块（复用
  ThinkingDelta 的 thinking 折叠样式），文字用弱化色、与正文视觉分级；
  流式中标签未闭合时整段按思考显示并默认展开，正文出现后自动收起。
  新增纯函数 `splitAssistantText`（`assistantText.ts`）承载拆分逻辑，
  streaming / 定稿 / 会话回放三条路径统一生效。

### 修复 — Coding plan 拉取模型后无法选择

- 设置 → Coding Plans 的模型候选此前用 `<datalist>` 承载：macOS Tauri 的
  WKWebView 对 datalist 建议下拉支持不可靠，拉取成功后没有任何可选入口。
  改为显式 listbox（可滚动、点击即填入、当前值高亮），模型 id 等宽字体
  展示、display_name 与视觉能力标记作次要信息。

### 修复 — coding plan 切换空转 + 凭证钉住 + model 显示诚实化

同 provider 的多个 coding plan（如顶层 stepfun + 凭证 MiniMax，均未配
model）此前在 Composer 下拉切换时**空转回弹**：`zhuye_set_model` 只写
`[active].provider` + 段级 model，两个 plan 都不改任何字节 → 热重载跳过 →
选中态兜底链把下拉挤回第一个 plan；同时状态栏在未配置任何模型时展示
编造的 `anthropic/claude-3-5-sonnet-latest`（实际请求也会带着这个编造
模型名打向第三方端点）。本次随 ZhuYe `2a1ea42` 全面修复：

- **上游（ZhuYe）**：`[active]` 新增 `credential` 钉住字段，
  `CredentialConfig` 补齐 `model` 条目级字段（GUI 此前写入一直被忽略）；
  `apply_to_registry` 把钉住注册为 registry preferred label —— 钉住条目
  健康则始终优先派位，其余条目仅在其 cooldown 时 failover；
  `resolve_model`（取代 `model_for`）按 env > 钉住条目 model > 段级解析，
  **未显式配置返回 None，不再编造内置默认**；headless 对无 provider /
  无 model 分别 fail-fast 报因。
- **`zhuye_set_model(provider, model, label)`**：新增 `label` 参数写
  `[active].credential`；钉住条目时 model 写入条目自身（与 plan 编辑器
  同源），顶层隐式 plan 走段级；钉住 label 不存在时报错而非静默失效。
  同 provider 切 plan 现在真正改变请求路由。
- **选中态单一事实源**：Composer 控制条与 ModelsView 的「当前默认」判定
  改读 `[active].credential`（此前 ModelsView 两个空 model plan 会同时
  被标成默认且按钮全禁用）。
- **诚实显示**：`has_model=false` 时状态栏/Composer 不再展示 `stub/test`
  占位，显示「未配置模型」；install/热重载的降级原因区分「无 provider」
  与「有 provider 但没 model」两级并给出指引。
- 伴生修复：补齐缺失的 i18n key `composer.controls.modelCurrent`；切换到
  无 model 的 plan 时 toast 明示；切换成功后重读配置刷新 plan 列表；
  MCP adapter 接入 upstream `from_descriptor` 的 `event_tx`（工具调用
  事件经 mpsc→broadcast 推前端）；activity 映射补 `SubmissionClosed` 忽略
  分支。

### 移除 — 已完成/过时的历史设计文档

- 删除 `docs/PLAN_FAILOVER.md`：coding plan 多计划配置、默认供应商热切换与
  额度耗尽自动 failover 已全部落地（`src/features/settings/config/plans.ts`、
  `sections/PlansSection.tsx`、`src/features/models/ModelsView.tsx`、
  `src/stores/agent/planFailover.ts`、`src-tauri/src/state/{quota,reload,rebind}.rs`），
  用户可见能力并入 README「功能特性 → Coding Plan 与额度自动切换」；
  `docs/protocol-bridge.md` / `docs/codebase-map.md` 中的引用改为直接指向代码。
- 删除 `docs/zhuye-agent-token-persistence.md`：会话 token/cost 持久化 PR
  已在 ZhuYe 上游落地（`RolloutRecord::TokenCount` 变体 + `SessionInfo`
  聚合字段随 submodule 进入本仓库），PR 设计稿使命完成。
- 删除 `docs/REVIEW_LEDGER.md`：2026-07-28 的逐文件审查快照，内容已随后续
  大规模重构过时，按「文档仅保留当前有效状态」的仓库约定移除。

### 移除 — app-core 未接线的 Rust 渲染状态管线（B2 脚手架）

- 删除 `app-core/src/{reducer,protocol,state}` 三个模块（约 1.4k 行）：
  与前端 `src/stores/agent/`（AgentState / reduceEvent / submissions）平行的
  Rust 镜像实现（B2-01 RenderState / B2-08 reducer / B2-03 Op 构造器），
  自创建起从未被 `src-tauri` 接线。渲染主线确定为 TS + Tauri，Rust 镜像
  不再保留。
- app-core 定位收敛为「Tauri 命令层的 UI 无关领域服务」（activity / kms /
  media / squad / side-channel / tailscale / autopilot / actor），同步裁剪
  7 个未使用依赖（zhuye-core / llm / hooks / skills / memory /
  permissions / tools）及 uuid / anyhow，更新 crate description。
- 同步修订 AGENTS.md / SUBMODULE.md / docs/codebase-map.md /
  docs/architecture.md 中对 app-core 旧定位（reducer/state 共享层）的描述。

### 变更 — GitHub 开源铺垫批次

仓库身份与元数据：

- **仓库地址统一为 GitHub `Asketisch` 组织**：`Cargo.toml`（repository +
  homepage + rust-version 1.85）、`src-tauri/tauri.conf.json`（identifier
  `com.asketisch.zhuyedesktop`、publisher、homepage、copyright）、
  README / SUBMODULE.md / USER_GUIDE / docs 站点中的克隆与链接地址。
  ⚠️ identifier 变更后应用数据目录从
  `~/Library/Application Support/com.cnb.zhuyedesktop.app` 变为
  `~/Library/Application Support/com.asketisch.zhuyedesktop`，旧目录数据
  需手动迁移。
- **更新检查端点修正**（`commands/update.rs`）：`DEFAULT_UPDATE_URL` 指向
  `Asketisch/ZhuYe-Desktop` 的 GitHub Releases。
- **许可证口径统一为 Apache-2.0**：LICENSE 替换为完整 Apache-2.0 文本；
  README / docs 站点此前误标 MIT 的地方已更正。

开源社区与 CI 配套（对齐 ZhuYe / 上游 TUI）：

- 新增 `.github/workflows/ci.yml`（前端 typecheck+test；Rust fmt/clippy/test，
  ubuntu + macOS 矩阵，递归 checkout submodule）与 `audit.yml`（每周
  cargo-audit，结果上报 Security tab）。
- 警告拒绝策略改为成员 crate 清单级 `[lints]`（`rust.warnings = deny`、
  `clippy.all = deny`）：只约束自有 crate，submodule path 依赖的上游警告
  不阻塞本仓库 CI。
- 自有 crate 全量 `cargo fmt` + clippy 违规清零（约 60 个文件机械格式化；
  修复 deprecated `TempDir::into_path`、`sort_by` → `sort_by_key`、
  `walk_dir` 冗余参数、`Default` 实现等）。
- 新增 `.github/dependabot.yml`（cargo + github-actions 每周一）、
  `SECURITY.md`、`.editorconfig`、`.gitattributes`、`rust-toolchain.toml`。
- 新增英文版 `README.en.md`；README 徽章改为真实 CI / Release / License
  徽章并加中英切换。
- 文档脱敏：内部绝对路径（`/Users/admin/...`）规范为 `~/...`；submodule
  指针说明去除过时分支信息。

### 修复 — 全量代码 review 批次（5 路并行审查,P0/P1 全修 + 高价值 P2）

交互与弹窗：

- **ModalShell 焦点/键盘两处缺陷**：副作用依赖 `onClose`/`primaryAction`
  （调用方均传内联函数）导致每次渲染重跑,把正在输入的 textarea 焦点
  抢回 primary 按钮（AskUserModal 实际不可连续输入）;堆叠弹窗共享
  window keydown,一次 Escape 会同时否决全部待审批。改为副作用只依赖
  `open` + latest-ref 回调,模块级弹窗栈保证只有栈顶响应键盘。
- **全局 toast 队列从未被渲染**：`pushToast` 只入队 `useAgentStore.toasts`,
  全仓无宿主组件消费,git/tasks/设置/导出等失败提示全部静默丢失。
  AppShell 新增 `ToastHost` 统一渲染（`--z-toast` 层级）。
- **editorStore 在 StrictMode 下永久失聪**：cleanup 摘除事件订阅但保留
  `subscribed` 标志,第二次 mount 短路成 no-op,dev 模式下 Files 页的
  agent 编辑 review 永不出现。cleanup 现重置标志（与 agentStore 一致）。
- **提交失败后乐观 turn 永久卡 streaming**：`zhuye_submit` reject 时
  turn 无回滚,`selectIsTurnRunning` 恒真 → 队列永不排空,会话假死;
  `drainQueue` 先删队首再提交,失败即丢消息。现在失败落 turn 为
  aborted + 记录 lastError,队列消息放回队首。
- **命令面板 slash 项把字面文本发给模型**：`runSlash('/compact')` 直接
  `submit` 文本,后端不解析 slash,命令既不执行还污染会话历史。抽出
  `composer/dispatchSubmission.ts` 共享管线,面板与 Composer 走同一分发;
  顺带修复 `/rename "x"` 引号剥离。
- **KMS 编辑器永远打不开**：`editingPage` 只被赋 `null`,无法新建/编辑
  页面。「New page」现打开空白编辑器,页面卡片可点击进入编辑;删除
  Wiki 增加 `confirmDialog` 二次确认;搜索加 200ms 防抖。
- **设置页后台 refetch 覆盖未保存编辑**：`staleTime: 0` + 窗口聚焦
  refetch 会无条件覆盖 `rawToml`。增加 seed 基准 + 脏标记,只在缓冲未被
  修改（或刚保存成功）时接受服务端刷新。
- 其余：steer 等待收尾期间切会话的跨会话提交（实时路由比对守卫）、
  ChatView Retry 路径缺过期守卫、`permission_bubble` 同 turn 同工具
  气泡 id 重复（approve 误杀）、notify 的 per-turn Map 在门控拒绝/
  `turn_aborted` 路径泄漏、GitView tab 快速切换乱序覆盖 diff（单调
  请求令牌）、AppShell 快速连点会话的 `setActiveId` 竞态、命令面板
  「清空全部会话」增加二次确认、`!` 直通监听注册失败永久失聪、
  Remote 表单被后台 refetch 重置草稿、终端种子行 seq 与 stdout 冲突
  及信号退出误显示 "exit 0"、composer slash 补全对连字符命令失效、
  `clearSession` 残留上一会话的 token/压缩/路由数据。

IPC 参数契约（Tauri 2 平铺参数按 camelCase 匹配）：

- `zhuye_kill_shell`（`session_id`→`sessionId`）、
  `zhuye_start_side_channel`（`agent_name`→`agentName`）此前每次调用
  必报 `missing required key`;`zhuye_create_task` 的 `active_form`
  （→`activeForm`）被静默丢弃。相关测试/假后端已同步为新契约。

后端安全边界：

- **`resolve_under_workspace` 写路径 `..` 绕过**：目标不存在时
  canonicalize 失败退回原始 join 路径,`starts_with` 词法前缀挡不住
  `ws/../etc/x`,渲染层可借 `zhuye_write_file` 写工作区外任意文件。
  现拒绝 `..` 组件并对最深已存在祖先做 canonicalize。
- **KMS 路径穿越**：`zhuye_kms_delete/save_page` 等的名字直接
  `root.join(name)`,`name="../../x"` 可对任意目录执行 `remove_dir_all`。
  命令层新增 `validate_kms_name`（拒绝分隔符/`..`/控制字符等）。

后端正确性：

- **会话回放单一事实源**：三日快路径按「今天→昨天→前天」拼接,而写入端
  按首次写入日期分桶,跨午夜会话 replay/preload 乱序;且快路径非空即跳过
  全树兜底,跨 ≥3 天重开的会话历史静默丢失。`replay_session` 改为始终
  全树按时间序拼接;Markdown 导出此前只走快路径（旧会话导出为空稿）,
  JSON/Markdown 导出统一走 `sessions_base()` 同源回放。
- **app-core reducer turn 身份键错配**：`TurnStarted` 存储用 payload 的
  `turn_id`（独立随机 UUID）,后续 per-turn 事件按 event.id（submission id）
  查找,永远 miss → 正文/工具/完成状态全部丢失。统一为 event.id 派生键
  （与 TS 对齐）;`TurnRewound` 按索引截断（v4 UUID 不可字典序比较）;
  `SessionConfigured` 不再用硬编码默认 approval_policy 覆盖
  permission_mode（会冲掉 bind 恢复的模式）;`ContextCompacted` 不再
  写入 Turn.error。
- **shell 会话注册表泄漏**：进程自然退出后条目永不回收（只有 kill 路径
  删除）,map 单调增长、list 返回死 id。stdout reader 在进程终结后回收
  条目（与 kill 竞争幂等）。
- 其余：全局快捷键注册失败降级为日志（不再阻断启动）、tailscale 探测
  两个调用都套超时、memory project 作用域改用活动工作区（原用进程 cwd,
  打包后不可写）且 `remove` 改整行精确匹配（`## a` 不再误删 `## about`）、
  media 尺寸上限 + u64 比例计算（原 u32 乘法可溢出）+ PNG 保留透明通道 +
  组合键失败时释放修饰键（原会 OS 级卡键）、skills 扫描不跟随符号链接
  （原可无限递归 abort）、git 输出统一 `-c core.quotepath=off`
  （中文文件名不再显示为八进制转义、可正常 stage）、KMS `dream` 时间戳
  不再 `unwrap()`。

### 修复 — Coding plan 保存后无法选择/切换模型

- **「保存 Plan」写盘被后端拒绝（根因）**：`zhuye_get_config` 返回的
  TOML 由 `toml::to_string_pretty` 序列化,空凭证池被写成段内内联
  `credentials = []`;前端追加 plan 是在文件末尾加 `[[provider.credentials]]`
  块 —— TOML 不允许同一 key 既是普通数组又被数组表扩展,
  `load_from_str` 拒绝整份保存（"Cannot mutate immutable namespace"）。
  凡是配置被应用序列化过一轮的用户,添加 plan 必然失败。修复:
  追加首个块前剥离 `[provider]` 段内的内联 `credentials` 行
  （`credentials` 带 `#[serde(default)]`,删除后缺省合法;其他段的
  内联值不受牵连）。
- **「保存 Plan」只改内存不落盘**：Plans 页的保存 Plan / 删除 /
  设为默认三个操作此前只更新设置页内存中的 TOML 草稿,必须再点页面
  底部「保存到 ~/.zhuye/config.toml」才真正写盘 —— 漏点的话后端
  config 从未更新,模型选择器与 Models 页读到的永远是旧配置。
  现在三个操作即时落盘（zhuye_save_config → 后端校验 + 热重载
  provider 栈）,失败原因经设置页错误条展示。
- **Models 页「设为默认」只切 provider 不切模型**：同 provider 下的
  多个 plan(如顶层 api_key 隐式 default + 自建的 credentials 条目)
  此前全部被标成「当前默认」且按钮禁用,无法切换;且切换只写
  `[active].provider`,段级模型名不变,实际使用的模型不变。改为按
  plan 粒度判定(provider + 段级模型名一致才算默认),切换走
  `zhuye_set_model`(同时写 provider 与模型名,热重载 + 强制重绑)。
- **Composer 模型选择器切换失败静默**：`zhuye_set_model` 被后端
  拒绝时此前无任何反馈,现以 toast 展示原因。

### 修复 — 全量 diff review 发现的八处缺陷

- **Files 页 Reject 时序竞态**：单块拒绝后,`invalidateQueries` 的
  refetch 窗口期内 `value` 仍是 agent 版本,CodeMirrorEditor 的
  revision effect 会把刚恢复的缓冲整体替换回旧内容；Reject All 则
  没有任何路径把恢复值写回缓冲 —— 磁盘已恢复但编辑器显示 agent 版本。
  改为拒绝落盘成功后 `setQueryData` 直接写入恢复内容（内容已确定,
  无需等 refetch）。
- **Git staged 语义**：`zhuye_git_status` 的 `status` 是 trimmed 的
  porcelain 码,`"M "`（已暂存）与 `" M"`（仅工作区）折叠成同一个
  "M" —— GitView 新增的 staged tab 计数把未暂存修改也计入、列表里
  还混入 untracked 文件。后端 `GitStatusEntry` 新增 `staged: bool`
  （porcelain index 列推导,向后兼容字段）,前端 staged/working 分 tab
  与计数改用该字段判定（`"MM"`/`"AM"` 这类暂存后又改的条目两个 tab
  都出现）。
- **inverse-patch 纯删除 hunk 错位**：纯删除块此前按 `oldStart` 行号
  插回 —— 若先拒绝了更早的 hunk（行号整体漂移）,被删行会插到错误
  位置（静默内容损坏）。改为优先用 hunk 上下文行做内容锚定（与新增
  块同规则）,锚定失败才退化行号;另外多文件 diff 的 `---`/`+++` 文件头
  不再被吞进 hunk。
- **Coding Plans 表单保存**：编辑条目后改名 / 换 provider / 转
  topLevel 保存时,upsert 按"新位置"找不到旧块会**追加重复条目**
  （旧块残留进凭证池）—— 保存前先摘除旧位置的块。`findCredentialBlock`
  的 label 正则此前只认双引号,单引号 label 的条目删除时会 fallthrough
  **误删顶层隐式 default plan 的 api_key**。
- **TOML 往返合法性**：`[context_windows]` 手写 bare 键（`model = …`）
  与写入的 quoted 键构成 duplicate key,整份保存被后端拒绝 —— 写入前
  先删两种形式；数字形字符串（如纯数字 api_key）此前被裸写为 TOML
  整型（serde 拒绝）,`encode` 改为一律加引号；`weight` /
  `window_secs` / `max_tokens`（后端 u32/u64）非数字输入不再拼入
  （weight 回落默认 1,半截 quota 整体不声明）。
- **bind 契约对齐（测试基建）**：fakeBackend 的 `zhuye_bind_session`
  未随真实后端改为返回权限模式字符串 —— 测试环境下 ChatView 的
  `syncPermissionMode(undefined)` 会把徽标状态打成 undefined。
- **CodeMirror 语言加载竞态**：快速切换文件时,旧文件的
  `LanguageDescription.load()` 后 resolve 会把新文件的语言高亮覆盖成
  旧语言（补 stale 守卫）。

### 变更 — LSP 按工作区手动开启 + 打开文件才预热

- 此前安装时只要配置了 `[lsp_servers]` 就无条件启动全部语言服务并注入
  `lsp` tool；多项目场景下多份语言服务并发会加重系统负担。现在改为
  **按工作区手动开启**（默认关闭）：Files 页路径栏新增 LSP 开关
  chip，开启提示「agent 的代码理解（定义/引用/诊断）更准确，但会增加
  系统资源占用」；偏好按 workspace 路径持久化（localStorage），切换
  工作区自动恢复。关闭 = 反注册 `lsp` tool + 停掉全部 server——
  未开启时工具集中**不注入** LSP 工具。
- **文件预热（VSCode 式按需索引）**：开启后仅当用户在编辑器里真正
  打开代码文件时才触发 `zhuye_lsp_warmup`（`ensure_open` → didOpen，
  server 侧建索引），后续 agent 的 LSP 查询即时可用；未打开的文件
  不预热。LSP 未开启或无匹配 server 时预热静默跳过。
- 新命令 `zhuye_lsp_set_enabled` / `zhuye_lsp_status` /
  `zhuye_lsp_warmup`（`commands/lsp.rs` + `src/utils/commands/lsp.ts`）；
  `MinimalAgent` 新增 `lsp_manager` 常驻句柄，`bootstrap_lsp` 改为
  幂等（重复开启不重复起 server）。

### 新增 — CodeMirror 6 编辑器 + Cursor 式变更确认/拒绝

- **可编辑代码编辑器**：Files 页的只读 prism 预览升级为 CodeMirror 6
  编辑器（行号、历史、主流语言语法高亮经 `@codemirror/language-data`
  动态加载），程序员可直接在工作区文件上编辑。
- **Cursor 式变更 review**：agent 的 edit/write 工具每次修改文件后
  （`tool_call_end` 事件携带 before→after 的 unified diff 与目标 path，
  经 `stores/editorStore.ts` 累计为该文件的 pending 变更），编辑器内
  直接渲染变更区域——新增行绿色背景 + 左侧亮边，被删除的行以红色块
  呈现在新增区域上方（参考 Cursor / void / continue 的 review 视图），
  每块顶部挂 Accept / Reject 悬浮控件，顶栏提供「全部接受 / 全部拒绝」。
  - **Accept**：保留 agent 的修改，清除该块标记；
  - **Reject**：按内容锚定的 inverse-patch 从当前内容重建该块原文
    （`features/editor/diffHunks.ts`，容忍行号漂移；锚点歧义或写盘
    失败则保持 pending 不变并提示），经新命令 `zhuye_write_file`
    （工作区沙盒内）写回磁盘。agent 刚编辑过的文件会自动在 Files 页
    聚焦打开，编辑即可 review。

### 新增 — Plan 最大上下文/自动压缩 + 连接测试；舍弃费用展示

- **Plan 最大上下文与自动压缩**：Coding Plans 表单新增「最大上下文
  (tokens)」字段，落盘到 config.toml 官方 `[context_windows]` 段
  （key = plan 的 model 名）——runtime 会把它级联进
  `session_configured.context_window_size`（Inspector 上下文仪表与
  `get_context_remaining` 工具的既有分母），plan 卡片显示 `ctx` 徽标。
  自动压缩（`stores/agent/autoCompact.ts`）：runtime 的压缩触发只认全局
  `[compact].trigger_tokens`、不感知模型窗口，因此 GUI 侧补齐——监听
  `token_count` 事件，已上报输入 tokens 达到 plan 最大上下文的 80% 时
  自动触发 `zhuye_compact`（Op::Compact），回落 50% 以下重新武装；
  30s 节流 + 触发闩防连环压缩；Plans 页提供开关（默认开，localStorage
  `zhuye.autoCompact`）。
- **连接测试（两种）**：Plans 表单新增「连接测试」区——
  ① **测试连接**：纯 API 测试，拉一次模型列表接口（GET /models，零
  token 消耗），显示连接正常/失败；
  ② **发送测试消息**：新命令 `zhuye_test_provider_chat`
  （`commands/models.rs`）发送固定「你好」——单条 user 消息，
  **刻意无 system 提示词、无 tools 定义**，`max_tokens = 32` 压低无效
  消耗，展示模型回复或失败原因。
- **舍弃费用/价格功能**：多数 API 提供商提供缓存服务，按 API 价格推算
  的费用失真。移除 Inspector 的费用行与会话费用指标、StatusBar 费用
  片段、`TokenSnapshot.cost` 字段、`/cost` 斜杠命令、提供商表单的
  输入/输出价格配置字段及相关 i18n。token 用量统计（输入/输出/缓存/
  总量）全部保留。

### 新增 — 模型列表从接入端口拉取 + 图片附件链路修复

- **模型列表拉取**：新增 `zhuye_list_provider_models` 命令
  （`commands/models.rs` + `src/utils/commands/models.ts`）：对着
  base_url + api_key 拉取可用模型——`openai` 端口走 `GET {base}/models`
  （Bearer），`anthropic` 端口走 `GET {base}/v1/models`（`x-api-key` +
  `anthropic-version`）。两处 UI 接入：Composer 模型选择器新增拉取按钮
  （⟳），拉到的模型以「接口模型列表」分组进入下拉，选中即
  `zhuye_set_model` 切换；Coding Plans 新增/编辑表单的模型字段新增
  「拉取模型列表」按钮，结果进 datalist（保留手输自由）。
- **模型视觉能力标记**：部分兼容网关（OpenRouter 风格）在模型对象里带
  `input_modalities`，据此在下拉项标注「支持视觉 / 不支持视觉」；
  官方 API 不返回能力信息时为空、不标注，是否视觉可用由用户自行判断
  （对应「模型不支持视觉」场景的手动选择）。
- **图片附件修复**：此前 GUI 粘贴/选择/拖拽的图片以 data-URL 字符串随
  `zhuye_submit` 发送，而协议 `UserInputItem::Image.data` 是
  `Vec<u8>`（serde 要求数字数组）——提交会在后端反序列化阶段直接失败，
  图片从未真正到达模型。现在 `zhuye_submit` 在应用层把 image 条目的
  data-URL / 裸 base64 解码为字节数组再反序列化（`commands/agent.rs::
  normalize_image_data` + 手写 base64 解码器 + 单测），协议层不动。
  注：非图片文件仍以占位 chip 附件（运行时按设计跳过），不发送内容。

### 变更 — 设置页瘦身与「更多」页面翻译补全

- **设置页每个页签重复的控件**：Agent 就绪状态徽标移到「提供商」页
  （它反映的正是 provider 配置状态），权限模式快捷控件移到「权限模式」
  页，不再在每个设置页签顶部重复出现。
- **更新页暂时移除**：Settings → Updates 区块、独立的 `/update` 路由页、
  命令面板「打开更新」入口及其 i18n 文案全部移除，待更新机制稳定后
  再加回。后端更新命令与 IPC 封装保留，重新接入只需恢复 UI。
- **Coding Plans 术语**：中文界面不再译作「编码计划」，直接显示
  **Coding Plan / Token Plan**（导航、标题、Model 页区块、空态文案）；
  「供应商」在 Coding Plans 语境下改为「接入端口」，配额相关文案统一。
- **「更多」浮层内六个页面补齐翻译**：Squad（小队）、Autopilot（自动
  任务）、Remote（远程）、Media（媒体工作室）、KMS（知识库）、
  Side-channels（侧通道）此前整页硬编码英文，现已全部接入 i18n 体系
  （新增 6 个 strings 模块共 150+ 键，en 值与原硬编码逐字符一致，
  中文为完整翻译）；其余 zh-CN 与 en 相同的键均为刻意保留的专有名词
  或协议标识（Git / Hooks / MCP / 权限模式名 / 斜杠命令 / 产品名）。

### 变更 — 上下文压缩改为聚合统计,不再逐条刷屏对话流

- `context_compacted` 事件（microcompact / smart_prune / llm_summarize，
  如 `smart_prune: 0 msgs (7731 → 5344 tokens)`）此前每次触发都会在
  对话中插入一条压缩提示行，长会话里是纯噪声。现在改为聚合统计：
  AgentState 新增 `compactions`（次数 / 累计移除消息数 / 累计节省
  tokens / 最近一次明细），展示在 Inspector 概览的上下文窗口区块
  （hover 显示最近一次明细）；无变化的 noop 事件不计入。会话回放时
  历史 compaction record 同样汇入统计（rollout record 不带 token 数，
  `tokensSaved` 仅累计 live 事件）；对话流内的 compacted 行、
  `chat.compacted` 文案与对应 CSS 一并移除。

### 变更 — provider 收敛为接入端口（anthropic / openai），移除 ollama 选项

- GUI 层面的 provider 概念明确为**接入端口**（API 协议端点）：只有
  `anthropic` / `openai` 两种。多数模型供应商对两种端口都有兼容实现，
  本地 Ollama 服务走 OpenAI 兼容端口（base_url 指向
  `http://127.0.0.1:11434/v1`），因此不再作为独立的第三种 provider：
  Coding Plans 的默认供应商卡片与新增表单、提供商页 `active.provider`
  选项与 `[ollama]` 字段组、模型页供应商切换均已移除 ollama。
  跨供应商自动切换顺序相应收敛为 anthropic → openai
  （`PLAN_PROVIDERS` / `pickFailoverProvider`）。后端 `[ollama]` 段
  与 `zhuye_set_model` 的参数校验保持不变（协议稳定；手写 TOML
  仍可用，但 GUI 不再展示）。

### 新增 — Coding Plans 手动查询用量

- 设置 → 编码计划的每个 plan 卡片新增「查询用量」按钮（配置了
  `quota.check_via` 时出现）：对着厂商用量 API 实时查询用量，
  卡片内展示已用百分比 / 剩余 token / 窗口重置时间，鉴权与网络失败
  以错误文本内联展示。用量查询仅对 coding plan / token plan 订阅
  开放。查询端点与 cc-switch 一致（Kimi
  `/coding/v1/usages`、智谱 `/api/monitor/usage/quota/limit`、MiniMax
  `/coding_plan/remains`、ZenMux base_url），实现复用
  `zhuye_llm::QuotaProvider`（与运行时 failover 判定共用，不在 GUI
  重复逻辑）。新增命令 `zhuye_query_plan_quota`（`commands/config.rs`
  + `src/utils/commands/config.ts`），传显式 baseUrl/apiKey，编辑中
  未保存的表单也能直接试查。`volcengine` / `anthropic_usage` /
  `open_a_i_usage` 的查询仍需上游实现（AK/SK 签名 / OAuth），选择后
  明确报错而非静默失败。顺带修正 `QUOTA_SOURCES` 中 `openai_usage`
  的拼法 —— serde snake_case 对连续大写逐字母拆词，`OpenAIUsage`
  实际接受 `open_a_i_usage`，旧拼法会导致配置保存时
  `load_from_str` 解析失败。

### 变更 — 打开的目录与 git 分支移到对话框下方

- 目录 / 分支是当前会话的上下文（在哪个项目、哪个分支上工作），不是
  全局状态：从底部 StatusBar 移除，新增 Composer 下方的上下文条
  `ComposerContextBar`（模型/权限控制条之下）：目录显示 basename、
  hover 全路径；分支显示名称 + ↑↓ 领先/落后；非 repo 或未打开目录时
  对应段隐藏，两段皆无则整条不渲染。数据 hook
  `useGitStatusSummary`（useEffect + useState，工作区切换 / 窗口聚焦
  时重取，与 ComposerControls 同样规避 react-query 依赖）。StatusBar
  保留：模型 @ provider · 权限模式 · 上下文占比 · MCP/LSP · token ·
  会话数 · 主题。

### 修复 — 删除/归档确认在桌面端静默失效（批量删除"点了没反应"的根因）

- Tauri 的 WebView 层（wry 0.55）在 macOS WKWebView 上不实现 JS 对话框
  回调，`window.confirm()` **不弹窗且恒返回 false** —— 此前所有依赖它
  的二次确认（单条删除 / 批量删除 / 归档）点击后静默失败，多选删除
  因此"还是没办法删除"。改为应用内确认对话框：新增
  `features/modals/ConfirmDialog.tsx`（promise 式 `confirmDialog()` +
  应用根部挂载 `<ConfirmDialogHost />`，复用 ModalShell 的焦点陷阱 /
  Esc / 遮罩关闭语义），替换 Sidebar 批量删除、SessionItemMenu
  删除/归档、ThreadsView 批量删除/归档区删除共 5 处调用；ModalShell
  的 primary/secondary action 支持可选 `dataTestId`（确认框测试锚点
  `confirm-dialog-confirm` / `confirm-dialog-cancel`）。

### 修复 — 体验反馈五项：权限模式随会话 / slash 清理 / Composer 布局 / 多选删除 / 右键菜单

- **权限模式绑定会话**（此前表现为“全局”）：模式本就存于每个
  AgentThread，但 rebind 重建线程时静默落回默认 `Auto`，前端切换会话也
  不清空显示 → 徽标与实际不一致。现在 `zhuye_bind_session` 从该会话
  JSONL 审计轨迹末次 `PermissionModeChanged` 恢复初始模式
  （`with_initial_permission_mode`；`Bypass` 按 v1.3 安全基线降级
  `Prompt`），并把绑定后线程的实际模式随 bind 返回（返回 `null` →
  `string`，线格式变更见 protocol-bridge §2）；ChatView 用返回值
  `syncPermissionMode` 同步徽标/切换器；provider 热重载的强制重绑透传
  旧线程当前模式。多项目并行时各会话保留各自的 plan / auto 模式。
- **删除 /theme /vim 斜杠命令**：纯 TUI 镜像 stub（GUI 无 vim 实装，
  主题切换由 Settings → Display / StatusBar / 命令面板承担，`/vim`
  引导指向的 Settings → Keymap 页面并不存在）。从 `SLASH_COMMANDS`
  清单、engine 分支与 i18n 文案移除，Tier A 工具栏 chips 9 → 7。
- **Composer 控制条移位**：模型 / 思考深度 / 权限模式从输入卡片内部
  （textarea 与附件栏之间）移到输入卡片**下方**独立一行。
- **侧边栏会话多选删除**：头部「多选」进入 → 行首勾选框（点行 =
  切换选中，不导航）→ 选择条显示已选数 + 批量删除（逐条复用
  onDelete，含取消置顶 / 当前会话退出语义）→「完成」退出。与
  /sessions 页多选共用 i18n 文案；归档区行为不变。
- **禁用 WebView 默认右键菜单**：macOS WKWebView 右键出现的 Reload
  等浏览器项与桌面应用语义不符；`main.tsx` 全局 `contextmenu`
  preventDefault，文本编辑走应用菜单 Edit 项与 Cmd+C/V 快捷键。

### 修复 — macOS Overlay 标题栏原生窗口标题与自绘顶栏重叠

- `titleBarStyle: "Overlay"` 下 macOS 仍会把原生窗口标题文字（config
  `title: "ZhuYe-Desktop"`）绘制在顶栏位置，压在自绘 TitleBar 的侧栏切换
  按钮与视图标题上。主窗口配置增加 `"hiddenTitle": true`（Tauri 2 原生
  选项，等价 `NSWindow.titleVisibility = .hidden`），只隐藏文字绘制，
  窗口标题语义（Accessibility / Mission Control）保留；仅影响 macOS，
  Windows/Linux 原生标题栏不受影响。

### 功能 — P1 会话组织 / P2 运行时可观测性 / P3 生态补全（全面对齐成熟 agent 桌面端）

- **P1 会话组织与导航**：
  - 会话置顶：localStorage 持久化（`sessions/utils/pins.ts` 新，有序 id +
    pub/sub），侧边栏顶部「已置顶」区（会话置顶改版），会话菜单加 置顶/取消置顶，
    删除/归档自动摘除置顶；置顶会话从项目分组中上移不重复。
  - 侧边栏归档区：底部可折叠「已归档」，菜单「恢复」直走 unarchive
    （此前归档列表只在 /sessions 底部）。
  - 跨会话内容搜索：新命令 `zhuye_search_sessions`（grep 会话 JSONL 的
    user/assistant 文本，ASCII 折叠大小写不敏感，覆盖活跃树 + 归档树，
    最近 120 会话扫描上限，返回命中片段）；搜索页改「会话 / 文件」双 tab，
    会话命中点击跳转 `/chat/$id`。
  - 命令面板补全：/search /memory /tasks /schedule /agents /side-channels
    /remote /kms /autopilot /squad /media 11 个此前只能手输 URL 的路由。
- **P2 运行时可观测性（对标 Reasonix）**：
  - Inspector 改「概览 / 文件 / 改动」三 tab：概览含上下文窗口仪表
    （占比条 + 80% 压缩阈值刻度线）+ Token 构成堆叠条（提示词/缓存命中/
    缓存写入/回复）+ 会话指标（轮数/累计 token/费用）；文件 tab 复用
    FileTree（depth 2）；改动 tab 复用 DiffViewer（`zhuye_git_diff`）。
  - 主动压缩预警横幅：上下文 ≥80% 在消息流顶部出横幅 + 一键 /compact
    （此前只有 Composer 角落变色 tooltip）；占比回落自动重置，可手动关闭。
  - StatusBar 加 git 分支（含 ↑↓ ahead/behind）与上下文占比（≥80% warning 色）。
  - Composer 支持剪贴板粘贴图片/文件与拖拽投放（复用附件管线）。
- **P3 生态补全**：
  - `!` 终端直通：`! <cmd>` 经 `zhuye_run_shell` 本地执行，输出面板
    （Composer 卡片上方）流式呈现、可终止/折叠；不进 agent 循环、不写
    会话历史（`useBangShell.ts` 新，共享 `zhuye_terminal_output` 订阅）。
  - Git 操作化：新命令 `zhuye_git_stage` / `zhuye_git_unstage` /
    `zhuye_git_commit`（`git add --` / `reset HEAD --` / `commit -m`；
    push/pull 仍留给终端）；GitView 条目可勾选 + Stage/Unstage selected
    + 提交框（成功 toast 短 hash）。
  - 拉取请求：新命令 `zhuye_gh_pr_list`（shell out `gh pr list --json`，
    gh 缺失/非 repo 空态给原因）+ `/pulls` 视图（对标 Codex「拉取请求」，
    点击在系统浏览器打开）。
  - Hooks 管理 UI：`/hooks` 视图（`zhuye_list_hooks` /
    `zhuye_toggle_hook` 此前无任何 UI 消费），运行时启停 + 计数。
  - SkillsView 接入真 skills 列表（`zhuye_list_skills` 此前从未消费）：
    名称/描述/触发词/允许工具，空态提示安装路径。
  - 清理：31 个 no-op slash stub 标记 `hidden` 不再进弹层（手输仍给引导，
    engine case 保留）；删除死代码 ApprovalHistory（tsx/css/test 三件）；
    修复 SlashPopup 键盘导航（此前 node 监听收不到按键 —— 改为受控组件，
    选中态由 Composer 持有，箭头/Enter/Tab 在 textarea 键盘路径路由；
    完整输入命令名时 Enter 仍直接执行）。
- 文档：`docs/protocol-bridge.md` §2.0 命令表补 6 个新命令；
  `docs/codebase-map.md` 视图清单同步。
- 测试：Rust `search_tests`（片段窗口 4 例）；前端 pins / Sidebar 置顶与
  归档区 / Composer `!` 直通与 slash 键盘 / ContextBanner / Inspector 三 tab
  / 路由矩阵补 /pulls /hooks；fakeBackend 补全部新命令 handler。

### 功能 — 首页工作台 + 侧边栏精简（对标成熟 agent 桌面端首屏体验）

- **侧边栏默认精简（大众模式）**：左侧导航栏新增双模式
  （`uiPrefs.activityBarMode`，默认 `simple`）：
  - `simple`（默认）：只保留 新会话 / 搜索（接通原孤儿路由 `/search`）/
    「更多」浮层 / 设置 四个入口；其余 13+ 个视图（文件/Git/终端/技能/
    任务/定时/Autopilot/Agents/Squad/通知/听写/远程/知识库/媒体/并行通道/
    首页/关于）按「开发工具 / 自动化 / 更多功能」三组收进「更多」浮层，
    外点/Esc 关闭 —— 此前 17 个平铺图标对非程序员用户过于硬核。
  - `full`（开发者模式）：Settings → Display 新增「显示全部高级视图」
    开关，开启后恢复全部平铺（历史行为不删）。⌘K 命令面板不受模式影响，
    始终可达全部视图。
- **首页工作台（新对话英雄态）**：落地页 `/` 在无会话无消息时呈现
  问候语（按时段 早/午/晚）+ 副标题 + 当前工作区提示 + 居中 Composer +
  快捷模板 chips（探索代码 / 构建新功能 / 审查改动 / 修复问题，
  点击**预填**草稿不自动发送，经 `useComposerDraft` 新增的模块级 prefill
  总线）；首条消息发出后同一 Composer 实例自然落回底部常规布局。
  （欢迎页即空对话态。）
- **Composer 内联控制条**（`ComposerControls.tsx` 新）：输入框卡片内
  新增 模型选择器（选项与 Models 页的 coding plans 同源）+ 思考深度
  （low/medium/high）+ 权限模式分段（计划/询问/自动/Yolo，完整 7 段仍在
  Settings）；placeholder 提示补 `@ 文件` 语法。
- **新命令**（见 `docs/protocol-bridge.md` §2.0）：
  - `zhuye_set_model { provider, model }`：运行中切换模型 —— 协议
    `Op` 不变，改 `[active].provider` + `[<provider>].model` 后复用
    `zhuye_save_config` 的写盘 + provider 栈热重载链路，下一个 turn 生效；
  - `zhuye_get_effort`：直读线程内 `AgentConfig::current_effort()`，
    修复 Models 页 effort 控件不回读后端值（此前固定显示 medium）。
- i18n：`shell.nav.search` / `shell.nav.more` / `shell.more.*` /
  `settings.display.advancedViews*` / `chat.greeting.*` / `chat.hero.*` /
  `chat.quick.*` / `composer.controls.*`（zh/en）。
- 测试：ActivityBar 双模式与浮层、ChatView 英雄态三用例、Composer
  内联控件三用例、Settings 开关持久化；`tests/helpers/fakeBackend.ts`
  补 `zhuye_set_model` / `zhuye_get_effort` handler；测试 setup 增补
  新命令默认 mock + uiPrefs 跨用例复位。

### 功能 — Coding Plan 管理：计划配置入口 + 默认供应商切换 + 额度耗尽自动切换

- **配置模型**（无新命令/线格式变更，复用 `~/.zhuye/config.toml`）：
  - 一个 coding plan = `[[<provider>.credentials]]` 一条带 `label` 的凭证
    （`api_key` / `base_url` / `model` / `weight` / `quota`）；顶层
    `[provider].api_key` 视为隐式 `default` 计划；默认供应商 =
    `[active].provider`。功能说明见 README「Coding Plan 与额度自动切换」。
- **后端热生效闭环**（此前改配置必须重启）：
  - `src-tauri/src/state/quota.rs`（新）：按 config 中 `quota` 声明构建
    `QuotaTracker`（GLM/Kimi/MiniMax/Zenmux 用量 API），随
    `AgentConfig::with_quota_tracker` 进入每个线程（与 TUI/headless 对齐；
    此前桌面端从未接线）——额度窗口耗尽 → `quota_exhausted` 事件 + 凭证
    冷却 + 池内自动 failover。
  - `src-tauri/src/state/reload.rs`（新）：`zhuye_save_config` 检测
    provider 段（`active`/`anthropic`/`openai`/`ollama`/`routing`）变更 →
    重建 ModelRegistry + QuotaTracker → `rebind_session_forced`（新增
    `state/rebind.rs` 强制变体，跳过同 id 短路；preload 与 bind 命令同源，
    会话上下文保留）。
- **前端自动切换**：`src/stores/agent/planFailover.ts`（新）消费
  `quota_exhausted` / 耗尽特征 `error` 事件，挑选下一个有可用计划的
  供应商 → `zhuye_save_config` → toast 告知；开关（默认开，
  localStorage `zhuye.plans.autoFailover`）+ 60s 防抖；失败 turn 不自动重发。
- **UI 入口**：
  - 设置页新增「编码计划」nav（`sections/PlansSection.tsx` 新）：计划卡片
    （增删改、密钥遮罩、额度徽标）、默认供应商一键设置、自动切换开关；
    与 ConfigForm 共享 rawToml buffer、统一 Save 落盘。
  - Models 页新增编码计划列表 + 「设为默认」一键切换（默认供应商热切换）。
  - `src/features/settings/config/plans.ts`（新）：plan 解析/增删/切换/
    failover 挑选纯函数（与 schema.ts 同风格的字符串手术）。
- i18n：`settings.plans.*` / `models.plans.*`（zh/en）。
- 测试：Rust `state::{quota,reload,rebind}`；前端 `plans.test.ts` /
  `planFailover.test.ts` / `PlansSection.test.tsx`。

### 修复与体验 — 会话侧边栏打开项目 / 历史会话多选删除 / ActivityBar 溢出

- **侧边栏「打开项目…」**：会话侧边栏底部新增入口，调起系统目录选择器
  （复用 `zhuye_pick_workspace_folder` → `zhuye_set_workspace`，与
  WorkspacesView 同语义），切换后 toast 告知并刷新 workspaces / sessions /
  当前工作区缓存 —— 此前新增项目必须进 Workspaces 页。
- **历史会话多选删除**：Threads 页新增「多选」模式 —— 行首勾选框 +
  顶栏操作条（已选计数 / 删除所选 / 完成），确认后逐条走既有
  `zhuye_delete_session`（无线格式变更）；删除含当前会话时先退出会话路由。
- **ActivityBar 溢出修复**：主导航 17 项在窗口高度不足时曾溢出栏体、
  叠在底部 StatusBar 上 —— 主导航组改为占满剩余高度并内部滚动
  （细滚动条），Settings / About 固定钉在栏底部。
- 测试：ThreadsView 多选删除（确认删除 / 取消不删）、Sidebar
  「打开项目」按钮。

### 体验 — Agent 桌面应用核心交互升级（对标 CodexMonitor）

按用户旅程组织：发起任务 → 观察 agent 工作 → 运行中交互 → 回来看结果。

- **消息内 diff 渲染**（观察）：
  - edit/write 工具的结构化 `ContentBlock::Diff` 此前被压成 JSON 文本
    （live 流）或直接丢弃（历史回放）。现在 `summarizeToolOutput`
    返回 `{ text, diff, path }`（`src/stores/agent/turns.ts`），live
    （`reducer.ts::tool_call_end`）与历史（`src/stores/replay.ts`）统一
    提取 diff 块与目标路径。
  - `MessageList` 的 tool_output 带 diff 时复用 `git/DiffViewer` 渲染
    （unified 着色 + 行号 gutter，默认展开、路径为标题，可折叠）；
    ChatView 分屏 diff 面板同步替换裸 `<pre>`。无新增依赖。
- **运行状态与上下文可见性**（观察/交互）：
  - Composer 运行中显示「停止」按钮（此前只有 `/interrupt` 斜杠命令）；
  - Composer 角落新增上下文用量条（`tokens.total / contextWindowSize`，
    ≥80% 转警示色并提示 `/compact`；数据来自已有的 `token_count` /
    `session_configured` 事件，纯前端）。
- **跟进消息 Queue vs Steer**（运行中交互；纯前端，不改协议）：
  - turn 运行中发送的消息不再静默滑入后端不可见 mpsc 队列，而是进入
    前端可见队列（`queuedMessages` + `enqueue/removeQueued/updateQueued/
    drainQueue`）：消息流底部「待发送」气泡支持编辑 / 移除 / 立即发送。
  - 排空时机：`turn_complete` / `turn_aborted` 后自动逐条发出；存在
    待审批 / 待提问 / 待输入 / 待 plan 时暂停。
  - Steer 语义：Composer 运行中显示 Queue（默认）/ Steer 模式切换 +
    `Shift+Cmd/Ctrl+Enter` 单次反转；Steer = `zhuye_interrupt()` →
    等 `turn_aborted` → 立即提交（已完成工具调用保留在会话历史）。
  - 会话切换（hydrate/clear）清空队列，消息不串会话。
- **会话标题自动生成**（回来看结果；新命令，见 protocol-bridge §2）：
  - `zhuye_generate_session_title(id, force?)`：replay 取首条 User +
    Assistant 种子 → MinimalAgent 的 SharedModelRegistry one-shot 调用
    → `derive_title` 清洗 → 落盘 `~/.zhuye/sessions/_titles/<id>.title`。
  - 标题优先级升级为三级：自定义名（`_names`）> AI（`_titles`）> 首条
    消息派生；手动 rename 永不被覆盖。归档 / 删除同步搬移 / 清理 `_titles`。
  - 触发：会话首次 `turn_complete` 自动生成（后端幂等，失败静默）；
    会话菜单新增「AI 重命名」重新生成；Home / Threads 标题展示改用
    `sess.title`（此前显示 session id 前 8 位）。
- **通知与召回精细化**（回来看结果）：
  - 通知门控（对标 CodexMonitor）：仅窗口失焦时通知、运行 <60s 不通知
    （可设 30s/1m/2m/立即）、同 turn 1.5s 节流；通知正文改为 agent 最后
    一条回复（截断 200 字符），点击通知聚焦窗口并跳回当前会话。
  - 「需要你处理」通知：等待审批 / 提问 / 输入 / plan 时单独召回。
  - Dock badge 接线：后端 `zhuye_set_dock_badge` 此前无前端调用方，
    现按待处理交互数实时更新（命令体按领域约定移入
    `commands/dock.rs`；非 macOS 为 no-op）。
  - 设置项扩展（Settings → Notifications）：仅失焦通知 / 最短运行时长 /
    等待处理通知 / Dock 角标；持久化沿用 localStorage
    `zhuye.notify.options`。门控纯函数（`shouldNotifyTurnComplete`）
    独立可测。
- **Composer 草稿按会话持久化**（发起任务）：
  - `useComposerDraft`：草稿写入 localStorage `zhuye.draft.<sessionId>`，
    切换会话自动恢复各自草稿，发送后清除 —— 此前草稿是组件内 state，
    切会话即丢。
- 测试：前端新增 `turns.test.ts` / `queue.test.ts` /
  `useComposerDraft.test.ts` / `QueuedMessages.test.tsx` / notify 门控
  用例 / Composer Queue-Steer 集成用例；fakeBackend 补齐 turn 生命周期
  事件（`turn_started`/`turn_complete`）与 `zhuye_tailscale_status`
  线契约字段（修复 `RemoteView.ipv4` 偶发崩溃）、`zhuye_generate_session_title`
  与 dock badge 处理器；Rust 新增 `refine_session_titles` 三级优先级 /
  `ai_titles` / `extract_title_seed` / `truncate_seed` 用例。

### 功能 — 侧边栏按项目目录分组显示会话（可折叠 + 多项目）

- **侧边栏结构**（纯前端，无线格式变更）：
  - `Sidebar` 从时间分桶（Now/今天/…）切换为**项目目录分组**：每组头部显示
    目录名（basename，hover 显全路径）+ 会话数 + 当前工作区标记，组下为该
    项目的会话（`started_at` 倒序，标题即后端首条消息派生摘要）。
  - 分组可折叠（`aria-expanded` 组头按钮），折叠态经 localStorage 持久化；
    默认全展开，未归属分组默认折叠。搜索（标题 / session id / 项目名）时
    强制展开所有命中分组。
  - workspaces.json 中的已知项目即使无会话也显示，组头「+」可在该项目下
    新建会话（先 `zhuye_set_workspace` 再预分配 id 并导航）。
  - 未归属旧会话（v1.x 之前创建、无 `SessionMeta.workspace`）归入「未归属」
    分组，固定最后。
- **新模块**：
  - `src/features/sessions/utils/workspaceGroups.ts`：`groupSessionsByWorkspace`
    纯函数（会话按 `workspace` 归组 ∪ 已知项目合并，跳过后端 `$HOME/.` 兜底
    占位；组间最近活跃倒序，未归属组固定最后）。
  - `src/features/sessions/components/WorkspaceGroup.tsx`：可折叠项目分组组件。
  - `src/features/sessions/hooks/useCollapsedGroups.ts`：折叠态持久化 hook。
  - `useSessions` 新增 `groups` 输出（`buckets` 保留，HomeView / ThreadsView
    仍用时间分桶）。
- **行为修复**：点击其他项目的会话时，工作区跟随会话——先
  `zhuye_set_workspace(会话.workspace)`（失效 `current-workspace` /
  `agent-status` / `workspaces` 缓存）再导航，保证 `zhuye_bind_session`
  重建线程时烧入正确的 cwd（此前跨项目点选会以旧工作区续写）。
- HomeView / ThreadsView / 线程页时间分桶不受影响。

### 功能 — GUI 会话持久化：M4 recorder 接线 + 跨轮记忆修复（v1.x）

- **协议/引擎层**（zhuye-agent submodule）：
  - `SessionConfiguredEvent.session_id` 不再随机 —— `submission_loop` 在
    `SessionConfiguredEvent::new` 后覆盖为线程预分配 id（serve.rs 同），
    与 rollout 文件名 / `SessionMeta.session_id` / 前端路由 id 一致。
  - 新模块 `zhuye_core::resume::records_to_preload(&[RolloutRecord]) ->
    Vec<ChatMessage>`：rollout 记录 → LLM 历史映射（legacy String / 图文
    blocks / 工具对顺序 / compaction 摘要前置 System），`bootstrap_resume`
    与 GUI 回填共用单一实现。
  - `submission_loop` **每轮历史回填**：有 recorder 的线程在每 UserInput
    turn 前从 `recorder.replay` 重建会话历史（修复跨轮失忆 —— 旧引擎
    `AgentState::default()` 每轮新建、`preload_messages` 一次性 take，
    模型每轮只见新输入）。无 recorder 线程保留 preload-once 语义。
  - `CronScheduler::rebind_sender(Option<Sender<Submission>>)`：换绑
    投递通道（纯字段赋值；调用方须 stop + 重启 driver，job uuid 经共享
    Arc 保留）。
  - `ToolRegistry::external_tool_names()` + `pre_loop` 外部工具可见性补丁：
    `effective_tools` 增并非 `Builtin` 源工具名 —— **M4 开启后 MCP/LSP/
    Plugin 工具不再被隐藏**（此前过滤为 always_on ∪ 已激活 skill，CLI 同受益）。
- **Tauri 适配层**：
  - 新命令 `zhuye_bind_session({ id })`：replay 该 id 的 JSONL →
    `records_to_preload` → `state::rebind::rebind_session`（换绑线程：
    `construct_thread` 带 `with_session_id` + 完整 M4（`build_default_m4`，
    recorder 覆写为同 id 的 `JsonlRolloutWriter`），旧 turn `cancel_token`
    有界排空，cron driver 换 sender 重启；同 id 幂等短路；未知 id 空历史
    绑定不报错）。
  - 新模块 `state/thread_factory`：registry 构造 + `construct_thread(sid,
    preload)` 统一 install / rebind 两路径；M4 全量启用（skills / memory /
    compaction / notes），recorder base 统一到
    `zhuye_rollout::path::default_base()`。
  - **cron 修复**：install 时 `let _driver_handle = driver.start(30)` 立即
    Drop 句柄 → driver 任务被 abort → **cron 任务从未真正触发**。句柄现
    存 `inner.cron_driver`，rebind 时 stop 旧 driver 后重启。
  - **rebind 写锁自死锁修复**：`rebind_session` step 5 的
    `if let ... = cron_scheduler.write().clone()` scrutinee 临时值（写
    guard）活到 if-let 块结束，块内再对同一把锁 `write()` 因 parking_lot
    非重入自死锁 → 每次 `zhuye_bind_session` 永久挂起 IPC 线程。改为
    读锁 clone 释放 guard 后再取写锁写回。
  - **cron 换向提前**：旧 driver 的 stop 从新线程构造之后提前到旧线程
    cancel 之后立即执行 —— `CronScheduler::start` 按值捕获旧
    `sub_tx`，窗口内旧 driver 仍会把到期 job 投进已 cancel 的旧线程
    （静默丢触发）；新 driver 首个 tick 立即扫描补发，不丢触发。
  - `sessions_base()` 对齐 `default_base()`，杜绝列表/回放路径分叉。
- **前端**：`zhuye_bind_session(id)` IPC 包装；`ChatView` 加载序列改为
  **bind → replay → hydrate**（已水合同 id 也先 bind 再早退，后端幂等；
  retry 同构）—— 切换会话后续写该会话文件且 LLM 恢复上下文。
- **行为变化**（需知）：
  - GUI 会话开始落盘 `~/.zhuye/sessions/YYYY/MM/DD/<id>.jsonl`（首行
    `SessionMeta.workspace` = 归属工作区）。
  - 多轮记忆恢复（此前每轮失忆）；系统 prompt / 工具表与 CLI 同款
    （M4 全量），prompt 变长由 compactor 收敛。
  - 配置的 cron 任务开始真正按周期触发。
- **测试**：submodule 侧 `resume` 映射 6 用例 + `pre_loop` M4/回填/rewind
  3 用例 + `session_configured_reports_preallocated_session_id` +
  cron rebind 用例；GUI 侧 rebind 4 用例 + install registry/cron 句柄用例；
  前端 ChatView bind→replay 顺序 / 切会话重绑 2 用例 + fakeBackend /
  mock / contract 同步。
- **文档**：`docs/protocol-bridge.md` 补 `zhuye_bind_session` 行 +
  `SessionConfigured.session_id` 语义。

### 功能 — 工作区 ↔ 会话归属 + Composer `@` 文件弹层（v1.x）

- **协议层**（zhuye-agent submodule，serde 全兼容 —— 新字段均带
  `#[serde(default, skip_serializing_if = "Option::is_none")]`）：
  - `UserInputItem` 新增 `File { path, range? }` 变体（`FileRange { start_line, end_line }`）；
    core 侧 `user_input_items_to_messages` 展开为 `@<path>`（含行区间时
    `@<path>:L<n>-L<m>`）文本块，真实读取由 LLM `/read` 工具按需触发。
  - `Submission.workspace: Option<String>` —— 会话归属随首条 UserInput 传递，
    后端写入 `RolloutRecord::SessionMeta.workspace`（回退 `cfg.current_workspace()`）。
  - `SessionInfo.workspace: Option<String>` —— 旧 JSONL 反序列化为 `None`，
    前端按"未归属"展示。
  - `rollout_index::list_sessions_in_workspace(base, ws)` —— 精确匹配过滤；
    旧会话（`workspace = None`）在过滤视图不出现（归属创建时确定，避免误归类）。
    JSONL 路径布局不变（`<base>/YYYY/MM/DD/<id>.jsonl`）。
- **Tauri 适配层**：新命令 `zhuye_create_session -> string`（无参纯 ID
  分配，New Chat 先拿路由 id，workspace 归属经 `Submission.workspace`
  注入）；`zhuye_list_sessions` 增加可选 `workspace`
  过滤参数（老 IPC 传 `null` 兼容全量列表）。
- **前端 — 会话归属**：新 hook `useCurrentWorkspace`（30s staleTime）；
  `AppShell.handleNewChat` 改为 `zhuye_create_session()` →
  `setActiveId` → 导航；`useSessions` 支持 `workspacePath` 过滤（queryKey 含
  workspace 维度）；`zhuye_set_workspace` 成功后失效 current-workspace +
  sessions 缓存；`SessionItem` 副标题显示归属项目名（basename，hover 全路径），
  未归属显示"未归属"。
- **前端 — `@` 文件弹层**：`useComposerInput` 增 `MENTION_QUERY` 检测
  （`(^|\s)@([^@\s]*)$`）+ Escape 关闭；`MentionPicker` 切到文件源
  （`zhuye_list_dir(null, 2)` 浅层递归，跳过 node_modules/target/.git 等，
  复用 command-palette fuzzy，slice 50）；`useAttachments.addFileMention` +
  `toUserInputItems` file 映射；工具栏 `@` 按钮改为追加 `@` 并直接开弹层
  （显式 `setMentionVisible(true)` —— setState 不触发 onChange）；
  `useComposerSubmission` 透传 `workspace` 进 Submission 信封。
- **测试**：前端 7 组新增/扩展（@ 触发检测 / MentionPicker / addFileMention
  线格式 / useSessions workspace 过滤 / Composer @ 弹层集成 / AppShell New
  Chat / useCurrentWorkspace）；Rust `list_sessions_in_workspace` 过滤断言。
- **文档**：`docs/protocol-bridge.md` 补 `File` / `FileRange` /
  `Submission.workspace` / `SessionInfo.workspace` schema 与
  `zhuye_create_session` 命令行。

### 修复 — 窗口拖拽 / 项目目录 / 会话归档（GUI 三项可用性补齐）

- **窗口拖拽**：根因是 Tauri 2 的 `core:window:default` 权限集不包含
  `core:window:allow-start-dragging`，`data-tauri-drag-region` 触发的
  `plugin:window|start_dragging` IPC 被 ACL 静默拒绝，标题栏拖不动。
  - `src-tauri/capabilities/main.json` 新增 `core:window:allow-start-dragging`。
  - `src/features/shell/TitleBar.tsx` 改用 `data-tauri-drag-region="deep"`
    （Tauri drag.js 在子树内命中非交互元素即触发，整条顶栏可拖）；
    移除冗余的手写 `onMouseDown` preventDefault（drag.js 已自带）。
  - `src/render/styles/base.css` 与 `TitleBar.module.css` 移除无效的
    `-webkit-app-region: drag`（WKWebView 不识别此 CSS 属性，Tauri 拖拽是
    属性 + JS 命中 + ACL 三件套）。
- **项目目录**：WorkspacesView 接入真实历史列表 + 原生目录选择。
  - 后端 `commands/workspaces.rs`：
    - `zhuye_set_workspace` 切换即把当前项 upsert 进
      `~/.zhuye/workspaces.json`（去重 + last_used 刷新 + 截断到 20 条）。
    - `zhuye_pick_workspace_folder`：原生目录选择对话框（Rust 侧
      调 `tauri-plugin-dialog` 的 `DialogExt::pick_folder`，经 oneshot
      折回 async 返回；不走 JS IPC，无需 dialog capability）。
    - `zhuye_reveal_path`：在系统文件管理器中定位路径（macOS `open -R` /
      Windows `explorer /select,` / Linux `xdg-open`）。
  - 依赖：`src-tauri/Cargo.toml` 新增 `tauri-plugin-dialog = "2"`，
    `lib.rs` 注册 `tauri_plugin_dialog::init()`。
  - 前端 `src/features/workspaces/WorkspacesView.tsx` 重写：当前 workspace
    卡 + 「打开项目目录…」主按钮 + 「在文件管理器中显示」次按钮；最近
    项目区按 `last_used` 倒序，每条支持 reveal / use。
  - IPC 包装 `src/utils/commands/workspaces.ts` 补三个新 wrapper；
    `commands/mod.rs` 注册三个新命令 + `lib.rs::invoke_handler!` 同步。
- **会话归档 / 恢复 / 删除**：共享 `SessionItemMenu` 让侧边栏与
  ThreadsView 都能执行 rename / export / archive / delete。
  - 后端 `commands/sessions.rs`：新增 `zhuye_archive_session` /
    `zhuye_unarchive_session` / `zhuye_list_archived_sessions`。
    归档把 session 的所有文件（含轮转副本、文件名错位副本）+ 自定义名
    搬到 `~/.zhuye/sessions-archive`，相对路径不变（unarchive 沿同一
    相对路径搬回）。归档目录放在 sessions 树之外，避免被
    `rollout_index::list_sessions` 全树扫描命中。
  - 前端：抽出 `src/features/sessions/components/SessionItemMenu.tsx`
    （合并 `threads/components/ThreadItemMenu.tsx`），SessionItem 行尾
    kebab（⋯）悬停出现；`BucketGroup` / `Sidebar` / `ThreadsView` 透传
    菜单 handler；归档当前打开会话后自动回 `/chat`。
  - ThreadsView 新增「Archived」区（带 restore / 彻底删除）。
  - IPC 包装 `src/utils/commands/sessions.ts` 补三个 wrapper；
    `useSessions` hook 新增 `archive` / `unarchive` / `archived` 字段。
- **Capabilities / Tests / Docs**：
  - `tests/helpers/fakeBackend.ts` 同步四个新命令 + workspaces 线格式
    改为后端 `WorkspaceInfo`（unix 秒 + label）。
  - `tests/ipc.command-contract.test.ts` 加 archive round-trip + folder
    picker / reveal 路径断言。
  - `tests/sessions.lifecycle.test.tsx` 加侧边栏 kebab 归档 / 删除 /
    自动回 `/chat`、ThreadsView restore 归档全流程用例。
  - `tests/views.route-matrix.test.tsx` 改为校验
    `zhuye_list_workspaces` + `zhuye_agent_status`。
  - 新增 `src/features/sessions/components/SessionItemMenu.test.tsx`（6 用例）。
  - 后端 `commands/{workspaces,sessions}.rs` 加 7 个 Rust 单元测试（去重 /
    持久化 / 容量上限 / archive+restore 整树搬移），`cargo test --lib
    commands::` 48 个测试全绿。
  - `docs/protocol-bridge.md` 新增 6 个命令条目 + 归档树 / workspaces.json
    持久化约定。

### 修复 — v1.x diff 审查修复（前端）

- **MentionPicker 路径契约**：后端 `DirEntry.path` 是绝对路径，弹层原样
  透传 → 违反 `UserInputItem.File.path` 工作区相对路径契约。现按
  `listing.root` 剥离前缀（hint 展示同走相对路径）；`onPickFile` 契约
  回归用例（绝对路径 mock → 相对路径断言）。
- **MentionPicker i18n**：`Files` / `Loading files…` / `No matching files.`
  硬编码英文改 `composer.mentionPicker.*` 键；补漏的
  `composer.toolbar.mentionFile` 键（工具栏 `@` 按钮此前取不到文案）；
  清理死键 `session.workspaceBadge` / `composer.mentionPicker.placeholder`。
- **ChatView 加载 effect**：unmount / 换 session 时递增 `requestIdRef`
  使在途 replay 作废（防旧 replay 水合进全局 store 污染新会话）；
  已水合判断改读 `useAgentStore.getState()` 实时值并把
  `loadedSessionId` 移出 deps —— 水合成功后不再二次重跑
  （多余 bind + loading banner 闪断 + 双份 JSONL 读）。
- **New Chat 失败兜底**：`handleNewChat` 补 `.catch` → error toast
  （新键 `toast.newSessionFailed`）。
- **SessionItemMenu 主题**：`--rd-*` 令牌全仓不存在，暗色 hex fallback
  在亮色主题下渲染成深色面板。改 `tokens.css` 既有令牌
  （`--bg-elevated` / `--border-default` / `--text-primary` / `--accent` …）。
- **`/goal` 斜杠命令**：缺参 reject 文案混排中英，改与 engine 其余
  消息一致的英文（engine 保持纯函数，文案走 caller toast）。
- **`Submission.workspace` 线格式测试**：新增 `stores/agent/store.test.ts`
  —— 非空注入顶层字段、null/undefined 省略字段（后端回退
  `cfg.current_workspace()` 的前提）。

### 新增 — goal 模式 GUI 触发面（Op 直通 + `/goal` 斜杠命令）

- **背景**：上游 `zhuye-protocol` v1.2 P1 已有 `Op::EnterGoalMode { goal,
  verify_command?, token_budget? }` / `Op::ExitGoalMode`（core 侧
  `GoalController` 每轮 turn 结束自校验、未完成自动续作），但 Desktop GUI
  此前无触发面（i18n 标注"后续阶段"）。
- **后端**：`src-tauri/src/commands/agent.rs` 新增 `zhuye_enter_goal_mode` /
  `zhuye_exit_goal_mode` 两个薄 Op 适配（与其他 14 个 Op 命令同模式，经
  `MinimalAgent::submit_op` 投递），`lib.rs` 注册表同步。
- **前端**：新域文件 `src/utils/commands/goal.ts`（barrel 导出）；Composer
  新增 `/goal <description>` 斜杠命令（`/goal clear` 退出，与 TUI 约定一致），
  无参数时 reject 并给出引导。
- 文档：`docs/protocol-bridge.md` §2 注记 + §6 Op 联合补两个变体。
- 测试：`tests/flows.chat-plan-goal-edit.test.tsx` 覆盖 goal 多轮自动续作
  （零用户提交下多 turn 累积/状态流转/退出）；契约测试补 goal round-trip
  （可选字段缺省/完整两形态 + 状态清除）。

### 新增 — `tests/` 应用级全量测试套件（168 测试，全绿）

- **基础设施**：`tests/helpers/fakeBackend.ts` 实现 `lib.rs` 注册表中的
  全部 `zhuye_*` IPC 命令（带状态、失败注入、调用日志、线格式参数断言），
  内置 ScriptedAgent 事件编排（`emit` / 审批·提问·计划 `gate` 挂起，
  复刻真实 agent 审批停顿与提交抢占）；`tests/helpers/appHarness.tsx`
  挂载完整真实应用（真实 reducer / React Query / 路由 / 事件总线订阅）。
- **覆盖**：IPC 契约与四方对齐（后端函数 ↔ 前端包装 ↔ handler 注册 ↔
  模拟实现 + `protocol-bridge.md` 覆盖率下限）、全部 `EventMsg` 变体
  协议矩阵、聊天端到端主流程（含审批门）、**chat → plan → edit 全链路**
  （plan 草稿多次更新 → plan_ready → 三选择决策 → 编辑工具逐审批 →
  完成，含 IPC 时序断言）、**goal 模式多轮自动续作**、审批/提问/计划
  四模态全路径、会话生命周期（分桶/重放/切换）、Composer 斜杠命令/
  历史/附件、设置页配置读写、34 条路由视图矩阵、错误与韧性（流错误/
  配额/后端故障/中断）。
- 运行：`pnpm vitest run tests/`；全量 `pnpm test` 现共 77 文件 732 测试。
- 详见 `tests/README.md`。

### 修复 — zhuye-sandbox seatbelt 临时 profile 并发写竞争（上游 submodule）

- **现象**：`cargo test --workspace` 多线程下 `zhuye-sandbox` 的
  `rm_rf_root_is_blocked_in_sandbox` 必挂（stdout 为空），单线程 / 单用例
  通过。**这不是测试问题,是 `seatbelt_argv` 的真实缺陷**:临时 profile
  固定写 `zhuye-sandbox-<pid>.sb`,同一进程内并发调用(桌面应用并行
  工具执行、并行测试)在 `fs::write` 截断重写窗口内互相踩踏 ——
  `sandbox-exec` 读到半截 profile 编译失败、子进程不启动(fail-closed);
  或读到他人完整 profile,workspace 写白名单错乱。
- **修复**(ZhuYe 仓库,submodule 指针同步升级):文件名追加原子
  自增序号(`zhuye-sandbox-<pid>-<seq>.sb`),每次调用独立文件;新增
  回归测试 `seatbelt_argv_temp_profiles_are_unique_per_call`。验证:
  `--lib` 多线程 5 连跑 15/15 全绿。
- 顺带:全量测试亦确认根 workspace 经 path 依赖自动纳入全部子模块 crate
  (共 26 成员),`cargo test --workspace` 实际覆盖核心 crate 自身测试。

### 修复 — submodule 协议新增 `tool_execution_request` 变体导致编译失败

- **`app-core` reducer 编译错误（根因）**：submodule `zhuye-protocol` 新增
  `EventMsg::ToolExecutionRequest(ToolExecutionRequestEvent)`（v1.3 SDK serve
  模式远程工具执行请求）后，`app-core/src/reducer/mod.rs` 的穷尽 match 未覆盖
  该变体，`cargo check` 报 E0004、整个后端无法编译。已将其加入协议层
  no-op 分支（Desktop 内嵌 AgentThread、不注册远程工具，不会收到此事件）。
- **前端协议类型同步**：`EventMsgType` 联合此前缺 `tool_execution_request`
  （线格式 snake_case tag），已补齐类型镜像 `ToolExecutionRequestPayload`
  （`call_id` / `tool` / `args`）+ `EventMsgByType` 条目；
  `reduceEvent` 加对应 no-op case，配合穷尽性守卫保持前后端事件表一致。
- 文档：`docs/protocol-bridge.md` §3.3 工具事件表补 `tool_execution_request`
  行（标注 serve 模式语义与 Desktop no-op 决策）。

### 修复 — 全量测试发现的问题（会话归属 / 事件层前向兼容 / 删除会话）

- **session 归属按内嵌 `session_meta.session_id` 匹配（根因）**：真实数据中存在
  「文件名 ≠ 内嵌 meta id」的会话文件（如 resume 沿用旧文件名写入新线程），
  而索引 `list_sessions` 以 meta id 标识 session，按文件名定位会全部 miss。
  `src-tauri/src/commands/sessions.rs` 统一改为：文件定位先读首行 meta
  （`first_line_session_id`），无 meta 时回退文件名 stem——三处受益：
  - 标题精化 `derived_titles` 以 meta id 为 key（此前按文件名 key，
    实测 260 个会话全部停留在 JSON 脏标题 `[{"text":"…","type":"text"}]`，
    精化从未生效；修复后脏标题清零，GUI 实机复验通过）；
  - 回放/导出兜底 `session_files` 同样按 meta 命中错位文件；
  - `zhuye_delete_session` 此前删 `sessions/<id>/` 目录——真实布局是
    `YYYY/MM/DD/<id>.jsonl`，删除永远是静默 no-op；现删除该 session 的
    全部文件（含错位/轮转副本）+ `_names/<id>.name` + 旧布局目录。
- **事件层前向兼容**：
  - `reduceEvent`（`src/stores/agent/reducer.ts`）switch 无兜底分支，
    运行时遇到未知 `msg.type`（submodule 升级新增事件、前端类型未同步）
    返回 `undefined`，调用方 `Object.keys(patch)` 抛 TypeError 中断事件
    处理。新增带 `never` 穷尽性守卫的 `default` 分支：运行时安全返回空
    patch，同时保留「新增事件类型未处理时编译报错」的信号。
  - 前端协议类型镜像补齐 `plan_draft_updated`（`PlanDraftUpdatedEvent`，
    后端已有而前端联合缺失）；reducer 加对应 no-op case（GUI 决策路径
    走 `plan_ready` 弹窗，草稿正文暂不渲染）。
- 测试：sessions.rs 新增 4 个回归用例（meta 错位定位/精化、无 meta 回退、
  删除三布局）；agentStore.test.ts 新增未知事件安全 + plan_draft_updated
  用例。Rust 79 + 前端 564 用例全绿。

### 修复 — 历史会话无法显示 + 会话标题 + Composer 默认发送键

- **历史会话回放修复（根因 ×2）**：
  - 前端 `turnsFromRollout`（`src/stores/replay.ts`）此前按一个不存在的
    `{ seq, kind, payload }` 事件信封解析回放记录，而
    `zhuye_replay_session` 实际返回的是 `zhuye_protocol::RolloutRecord`
    tagged union（`{"type":"message","turn_id","role","content"}`）——
    所有记录都被丢弃，历史会话永远空白。已重写转换器：按 `turn_id` 分组，
    `content` 支持纯字符串与 `ContentBlock` 数组（text / tool_use /
    tool_result），`compaction` 记录渲染为单行 `compacted` 摘要（与 live
    `context_compacted` 一致）。
  - 后端 `zhuye_replay_session` / `zhuye_export_session` 兜底：
    submodule 的 `reader::replay` 只查「今天/昨天/前天」三日窗口，三日以上
    的历史会话拿到空结果。`src-tauri/src/commands/sessions.rs` 新增
    `replay_session()`：快路径为空时全树扫描该 session 的所有文件
    （跨日期目录 + 轮转副本 `.1`~`.3`，按时间升序拼接），导出命令同步受益。
- **会话列表标题**：
  - `SessionInfo.title`（自定义名 / 首条 user 消息派生）此前未被前端使用，
    侧边栏固定显示 session_id 前 8 字符。`displayTitle`（`buckets.ts`）
    现优先展示 `title`，无标题时回退 id 前缀；`ZhuyeSessionInfo`
    （`src/utils/types.ts`）补齐 `title` / token 字段镜像。
  - 后端标题精化（`src-tauri/src/commands/sessions.rs::refine_session_titles`）：
    submodule 派生标题对 block 数组 `content`（user 消息新格式）会退化成
    整段 JSON 字符串（`[{"text":"…","type":"text"}]`），且从不合并
    `_names/<id>.name` 自定义名。列表命令现做两级精化：自定义名优先
    （镜像 TUI 语义）→ block-aware 首条 user 消息重派生（全树单次 walk）。
  - 新会话首条消息发送后自动 invalidate 会话列表 query，派生标题立即可见
    （不再等 5min staleTime）。
- **Composer 默认发送键**：裸 Enter 现在直接发送（Shift+Enter 换行；
  ⌘/Ctrl+Enter 保持兼容；IME composition 期间的 Enter 不发送）。
  发送按钮 tooltip 文案同步更新（en/zh-CN）。

### 新增 — 前端 token usage UI 接通

后端 `token_count` 事件（`TokenCountEvent`）早已由 `model_call` 节点每轮 emit，前端
reducer 也已写入 `state.tokens`，但此前没有任何 UI 消费这些数据。本次接通展示层：

- **StatusBar**（`src/features/shell/StatusBar.tsx`）：右侧新增 token/cost 指示器，
  显示 `total` + `cost`（`testid="statusbar-tokens"`），hover tooltip 展示完整细分
  （input/output/cached/cacheWrite/total/cost）。
- **Inspector**（`src/features/shell/Inspector.tsx`）：新增 "Token Usage" section，
  镜像 MCP/LSP section 结构，展示 input / output / cached（含 "input 子集" 提示）/
  cacheWrite（>0 时显示，含 "不计入 total" 提示）/ total（强调）/ cost / provider /
  credential。空态显示 "No token data yet."
- **字段补全**：reducer 此前丢弃了 `cache_write_tokens` / `provider` /
  `credential_label`，现已对齐后端 `TokenCountEvent`；同时 `session_configured` 的
  `context_window_size` 也存入 `state.contextWindowSize`（为后续 usage 占比预留）。
- **斜杠命令引导**：`/usage` / `/cost` / `/context` / `/stats` / `/insights` /
  `/ctx_viz` 从 no-op stub 改为返回引导提示（指向 StatusBar/Inspector），保持
  `executeSlash` 纯函数契约。
- **i18n**：`inspector.*` 命名空间新增 token 相关文案（中英双语）。
- **测试**：`agentStore.test.ts` 补全 token_count + session_configured 字段断言；
  新增 `Inspector.test.tsx` / `StatusBar.test.tsx` 组件测试。
- **Tooltip 多行支持**：design-system `Tooltip` primitive 新增可选 `multiline`
  prop（CSS `white-space: pre-line`），让 StatusBar token tooltip 的
  `\n`-joined 细分真正换行渲染；默认关闭，不影响现有单行 tooltip。

> 注：未接入 `ContextRing` 圆环——后端无 token **分类**细分（仅有计费维度），硬套
> 5 段分类会制造虚假精确感；列为未来增强（需后端先提供分类 usage）。

### 新增 — Phase 3 纯本地功能批次（KMS + Autopilot + 听写接线）

补齐所有剩余的纯本地功能，不依赖云服务、SSO 或第三方 API。IM 桥接（Phase 2 第 7 项）
与多租户/SSO/云（Phase 3 第 14 项）明确跳过，因为它们依赖外部服务。

- **Phase 2 第 6 项：听写（Dictation）** — UI + hook + i18n + 路由此前已完成；
  补上缺失的 ActivityBar 入口（`/dictation`，Mic 图标）+ `shell.nav.dictation`
  i18n 键（en/zh-CN）。
- **Phase 3 第 12 项：KMS（知识管理系统）**：
  - **新 `app-core::kms` 模块**（`app-core/src/kms.rs`）：`KnowledgeManager`，提供
    基于 grep 的 wiki 存储（`~/.zhuye/kms/<name>/pages/*.md`）、frontmatter
    解析（title/tags/description）、全文搜索和 `/dream` 会话挖掘。
    6 个单元测试全部通过。
  - **后端命令**（`src-tauri/src/commands/kms.rs`）：8 个命令 —
    `zhuye_kms_list` / `zhuye_kms_create` / `zhuye_kms_delete` /
    `zhuye_kms_save_page` / `zhuye_kms_get_page` / `zhuye_kms_list_pages` /
    `zhuye_kms_search` / `zhuye_dream`。
  - **前端包装**（`src/utils/commands/kms.ts`）：8 个函数 + 4 个类型。
  - **功能 UI**（`src/features/kms/`）：`KmsView.tsx`，含 wiki 选择 tab、
    页面列表、内联编辑器和全局搜索栏。
  - **状态接线**：`MinimalAgentInner.kms_manager` + facade `kms_manager()`。
- **Phase 3 第 10 项：Autopilot**：
  - **新 `app-core::autopilot` 模块**（`app-core/src/autopilot.rs`）：
    `AutopilotManager`，基于 JSON 的配置持久化 + 运行历史。
    `AutopilotConfig`（enabled/schedule/taskTemplate/agent/maxConcurrent）+
    `AutopilotRun` + `AutopilotRunStatus`。4 个单元测试全部通过。
  - **后端命令**（`src-tauri/src/commands/autopilot.rs`）：3 个命令 —
    `zhuye_get_autopilot_config` / `zhuye_update_autopilot_config` /
    `zhuye_autopilot_history`。
  - **前端包装**（`src/utils/commands/autopilot.ts`）：3 个函数 + 2 个类型。
  - **功能 UI**（`src/features/autopilot/`）：`AutopilotView.tsx`，含配置
    编辑表单（enable/schedule/template/agent/concurrency）+ 运行历史面板。
  - **状态接线**：`MinimalAgentInner.autopilot_manager` + facade `autopilot_manager()`。
- **路由 + 导航**：注册 `/kms` + `/autopilot` 路由；
  `ActivityBar` 新增 KMS（BookOpen 图标）和 Autopilot（Zap 图标）入口；
  i18n `shell.nav.kms` + `shell.nav.autopilot`（en/zh-CN）。
- **验证**：`cargo check` ✅、`cargo test -p zhuye-app-core` ✅（42 通过）、
  `pnpm typecheck` ✅、`pnpm test` ✅（61 文件 / 524 测试）。

### 新增 — Phase 3 第 8/9/11/13 项（Squad + Activity + Actor + Media Studio）

最后一批纯本地功能：补齐 Phase 3 路线图中所有不依赖云服务、SSO、第三方 API
或未经验证的外部桌面自动化 crate 的条目。

- **Phase 3 第 8 项：多态 Actor（语义层）** —
  - `app-core/src/actor.rs`：`ActorType`（Human / Agent / System）、
    `ActorKind`（User / Lead / Member / System）、`Actor { actor_type,
    actor_id, kind, display_name, team_name }`（camelCase serde）。
  - 辅助方法：`Actor::user()` / `system()` / `agent(team, role)` /
    `from_agent_id()` + `actor_from_team_member(&TeamMemberSpec)` +
    `encode_metadata` / `decode_metadata`，用于经 `Task.metadata.actor`
    往返序列化。不重构 vendor `Task` schema。
  - 12 个单元测试覆盖 `actor_type` / `actor_kind` 序列化、lead
    角色检测、metadata 往返、默认 = user。
- **Phase 3 第 9 项：Inbox + Activity 时间线 + @提及** —
  - `app-core/src/activity.rs`：`ActivityLogger`，内存环形缓冲（上限 500）+
    JSONL 持久化到 `~/.zhuye/activity/`（1 MB 轮转）+ `record` /
    `list(filter)` / `search_mentions(q)` / `clear_memory`。
    `ActivityEvent { id, ts_ms, kind, actor, summary, task_id?, team_name?,
    level }`；`ActivityFilter` 按 kind / level / actor_id / team_name /
    since_ms 匹配。
  - `src-tauri/src/state/activity.rs`：独立的 broadcast 订阅者，
    将每条 `zhuye_protocol::Event` 映射为 `ActivityEvent`
    并经 logger 写入。与 `forward_agent_events` 并行运行
    （互不干扰）。
  - `src-tauri/src/commands/activity.rs`：4 个命令 —
    `zhuye_list_activity` / `zhuye_search_activity` /
    `zhuye_clear_activity` / `zhuye_activity_count`。
  - `src/utils/commands/activity.ts`：TypeScript 包装 + `Actor` /
    `ActivityKind` / `ActivityLevel` 类型 + `extractMentions(text)`
    辅助函数（regex `@[a-z0-9_@-]+`）。
  - `src/utils/commands/squad.ts`：re-export。
  - `src/features/notifications/useActivityController.ts`：TanStack
    Query 控制器（activity + mentions 子查询）。
  - `src/features/notifications/NotificationsView.tsx`：重构为
    经 `SegmentedControl` 切换的三个 tab — **Inbox**（既有实时
    store 派生的 pending 项）、**Activity**（带 level 过滤 + 清除
    按钮的审计时间线）、**Mentions**（`@<query>` 输入框 +
    搜索结果）。
  - `ActivityLogger` 注入 `MinimalAgentInner` +
    `subscribe_activity_logger` 在 `install_agent_thread`
    中启动（线程之后、cron 调度器之前）。
  - 12 个 activity 单元测试（环形淘汰、过滤、持久化
    往返、mention 搜索）。
- **Phase 3 第 11 项：Squad + Leader 委派** —
  - `app-core/src/squad.rs`：`SquadSpec`（name、description、
    leader_actor、members、created_at_ms）+ `SquadMember { actor,
    role, model, system_prompt, allowed_tools }` + 包装
    `Arc<zhuye_task::TaskManager>` 的 `SquadManager`。方法：
    `create_squad(spec)` 以 `TeamFile` upsert（`team-lead@<name>`
    lead + 映射后的 member spec）；`list_squads()` / `get_squad(name)` /
    `delete_squad(name)`；`delegate_next(squad_name, leader_id)`
    调用 vendor `claim_next_available`，以 per-list mutex 安全地
    原子认领首个 Pending + 已解除阻塞的任务；
    `assign_task(squad_name, task_id, assignee)` 经 vendor `TaskPatch`
    写入 `owner` + `metadata.actor`。
  - 不重构 vendor Team/Task schema；squad 通过既有的
    `~/.zhuye/teams/<name>.json` 文件存储。
  - `src-tauri/src/commands/squad.rs`：6 个命令 —
    `zhuye_list_squads` / `zhuye_create_squad` /
    `zhuye_get_squad` / `zhuye_delete_squad` /
    `zhuye_delegate_next` / `zhuye_assign_squad_task`。
  - `src/utils/commands/squad.ts`：包装 + `ZhuyeSquadSpec` /
    `ZhuyeSquadMember` 类型。
  - `src/features/squad/`：`SquadView`（master-detail：左侧 squad 列表
    + 创建表单，右侧所选 squad 的 members + tasks + "Delegate next"
    按钮 + 每任务 assignee 下拉）+ `useSquadController`（TanStack Query，
    含 create / delete / delegate / assign mutations）+ CSS module +
    barrel + 3 个测试。
  - 12 个 squad 单元测试（CRUD、validate、spec↔TeamFile 往返、
    delegate、带 actor metadata 往返的 assign）。
- **Phase 3 第 13 项：Media Studio + Computer Use（仅元数据
  脚手架）** —
  - `app-core/src/media.rs`：`MediaAsset`（path / filename /
    size_bytes / mime_type / width / height / modified_at_ms）+
    `ImageProcessSpec` / `ImageProcessResult` + `ImageFormat`
    （Png / Jpeg / Gif / WebP / Bmp）+ `scan_dir_for_assets(dir)`
    （基于 stdlib，无外部依赖）+ `BackendCapability` enum +
    `ImageBackend` / `ComputerBackend` traits +
    `ComputerUseAction`（Screenshot / MouseMove / MouseClick /
    KeyType / KeyCombo / Scroll，`#[serde(tag = "kind")]`）。
  - 默认后端：`MetadataOnlyBackend`（仅读文件头）+
    `UnavailableComputerBackend`（返回
    `MediaError::Unavailable` 并附 capability 原因）。需要真实
    `image` / `xcap` / `enigo` cargo 依赖的命令会优雅地
    返回 `MediaError::Unavailable` 而非 panic，
    因此该功能在 dev / CI / headless 下可用。
  - `src-tauri/src/commands/media.rs`：5 个命令 —
    `zhuye_list_media` / `zhuye_image_process` /
    `zhuye_screenshot`（base64 编码的 PNG 字符串）/
    `zhuye_computer_use` / `zhuye_media_capabilities`。
  - `src/utils/commands/media.ts`：包装 + 类型
    （`ZhuyeMediaAsset` / `ZhuyeImageProcessSpec` /
    `ZhuyeComputerUseAction` / `ZhuyeMediaCapabilities`）。
  - `src/features/media/`：`MediaView`（经 `SegmentedControl` 的
    2 个 tab — **Studio** 列出用户输入目录中的 asset；
    **Computer Use** 提供 screenshot / click / move / scroll /
    keytype / key combo 控制卡片，并优雅显示
    `MediaError::Unavailable`）+ `useMediaController`（TanStack
    Query）+ CSS module + barrel + 3 个测试。
  - 12 个 media 单元测试，覆盖格式检测、Asset 序列化、
    action 摘要、后端错误路径和 `scan_dir` 过滤。
  - **注**：真实的图像处理 / 截屏 / 鼠标键盘控制需要
    `image` / `xcap` / `enigo` cargo crate。本批次有意
    不将它们加入 `Cargo.toml` —— 契约是稳定的，
    把默认后端换成真实实现只是局部改动。
- **路由 + 导航**：注册 `/squad` + `/media` 路由；
  `ActivityBar` 新增 Squad（Users 图标）+ Media（Image 图标）
  入口；i18n `shell.nav.media`（en/zh-CN）。`shell.nav.squad`
  已在听写批次中加入。
- **验证**：`cargo check` ✅、`cargo test -p zhuye-app-core`
  ✅（90 通过；12 actor + 12 activity + 12 squad + 12 media + 42
  既有）、`pnpm typecheck` ✅、`pnpm test` ✅（63 文件 / 530
  测试）。

### 新增 — Phase 2 第 2 项：远程 daemon / Tailscale 助手 / iOS 配置 UI

Phase 2 首个条目：用户驱动的并发 agent 编排（相对于模型驱动的 `Task`
subagent）。每个 side-channel 在自己的 `CancelToken` 上与主 agent 并发
运行 —— 主 agent 的 `Cmd+C` 不会停止它。

- **新 `app-core::side_channel` 模块**（`app-core/src/side_channel.rs`）：
  - `SideChannelRegistry`（进程级）+ `SideChannelHandle`（每次运行）。
  - 稳定 id `side-<8hex>`，冲突时确定性 salt 重试。
  - 经 `tokio::sync::broadcast::Sender<SideChannelEvent>` 发出
    `Started` / `Done` / `Cancelled` / `Error` / `Output` 事件 —— 既有
    Tauri 事件转发器可接收，并以 `zhuye_event` 消息（标记
    `kind: side_channel_*`）呈现给前端。
  - 6 个单元测试（start 返回 id + cancel token / cancel 发出事件 /
    对已终结的取消是 noop / finish done/error 状态迁移 /
    独立 cancel / cancel 不阻塞后续 start）。
  - `app-core/Cargo.toml` 新增 `tokio-util = { workspace = true, features = ["rt"] }`
    以支持 `CancellationToken`。
- **后端接线**：
  - `MinimalAgentInner.side_channels` 持有 `SideChannelRegistry`（在
    `build_empty_inner` 中构建，故安装前即就绪）。
  - 供命令层使用的 facade `MinimalAgent::side_channels()`。
  - `src-tauri/src/commands/side_channel.rs` 新命令：
    `zhuye_start_side_channel` / `zhuye_cancel_side_channel` /
    `zhuye_list_side_channels` / `zhuye_get_side_channel`。
  - 6 个单元测试覆盖 start/get/cancel + finish 状态迁移。
- **前端包装**（`src/utils/commands/side_channel.ts`）：
  - 4 个函数 + `ZhuyeSideChannelInfo` / `ZhuyeSideChannelStatus` /
    `ZhuyeStartSideChannelResult` 类型。
  - Index barrel 新增 re-export；`commands.test.ts` 增加 3 条转发
    断言（list/get 无参数、start 转发 `{ agent_name, prompt }`、
    cancel 转发 `{ id }`）。
- **功能 UI**（`src/features/side-channel/`）：
  - `SideChannelView.tsx` — PageShell + 运行计数徽标 + Start 表单
    （agent 名 + prompt）+ 列表行（id / agent / prompt / 时长）+
    运行行上的取消按钮。
  - `useSideChannelController.ts` — TanStack Query + start/cancel
    mutations，带 toast + 5s 轮询 refetch。
  - 5 个冒烟 + 行为测试。
- **路由 + 导航**：注册 `/side-channels` 路由；`ActivityBar`
  新增 Side-channels 入口（`Workflow` 图标）；i18n
  `shell.nav.sideChannels`（en/zh-CN）。
- **范围说明**（后续计划）：真正运行 side-channel 的运行时 driver
  （把 prompt 作为 `Submission::user_input` 提交到 agent
  循环并在完成后更新注册表条目）尚未实现。
  当前视图展示注册表状态并提供 create/cancel；
  driver 是 Phase 2 下一个子项。
- **验证**：`cargo check` ✅、`cargo test commands` ✅（27 通过）、
  `pnpm typecheck` ✅、`pnpm test` ✅（60 文件 / 516 测试）。

### 新增 — Phase 2 第 2 项：远程 daemon / Tailscale 助手 / iOS 配置 UI

Phase 2 第二个条目：桌面 daemon 状态呈现 + Tailscale 网络助手
+ iOS 配置入口。为远程客户端（iOS）经 Tailscale 连接到
ZhuYe-Desktop 实例提供建设基础。

- **新 `app-core::tailscale` 模块**（`app-core/src/tailscale.rs`）：
  - `TailscaleStatus` 结构体（installed/running/dns_name/ipv4/ipv6/suggested_remote_host）。
  - `detect()` — shell 调用 `tailscale status --json=true`，解析 JSON 输出，
    任何失败（缺二进制、非零退出码、解析错误）都返回降级状态。
  - `daemon_command_preview()` — headless daemon 配置的提示字符串。
  - `derive_suggested_host()` — 优先 DNS 名（如 `node.tail.net`），回退到 IPv4。
  - 6 个单元测试（4 同步 + 2 异步）：建议 host 推导（DNS/IPv4/无）、
    降级状态形状、daemon 命令预览含默认端口、
    即使 tailscale 缺失 detect 也返回状态而不 panic。
- **远程配置状态**（`src-tauri/src/state/remote_config.rs`）：
  - `RemoteConfig`（host/port/auth_token/auto_connect）+ 返回
    `<host>:<port>` 字符串的 `endpoint()` 方法 + 检查 host 是否已设置的
    `is_ready()`。
  - `RemoteStatus`（state/message/endpoint/since_ms）用于连接跟踪。
  - 默认配置：host/port/auth_token/auto_connect 全为 null 或空。
  - 4 个单元测试：默认 endpoint 使用默认端口、设置 host 后
    is_ready 为真、host 为空时 is_ready 为假、断开状态携带 since_ms。
- **后端接线**：
  - `MinimalAgentInner.remote_config: RwLock<RemoteConfig>`（在
    `build_empty_inner` 中以默认配置构建）。
  - 供命令层使用的 facade 访问器 `MinimalAgent::remote_config()`。
  - `src-tauri/src/commands/remote.rs` 新命令：
    `zhuye_get_remote_config` / `zhuye_update_remote_config` /
    `zhuye_get_remote_status` / `zhuye_tailscale_status` /
    `zhuye_tailscale_daemon_command_preview` /
    `zhuye_tailscale_daemon_start` / `zhuye_tailscale_daemon_stop` /
    `zhuye_tailscale_daemon_status`。
  - `RemoteConfigSnapshot`（camelCase serde）携带 endpoint + is_ready 标志。
  - 3 个单元测试：snapshot endpoint/ready 标志处理、端口默认、
    更新配置往返。
- **前端包装**（`src/utils/commands/remote.ts`）：
  - 8 个函数 + `ZhuyeRemoteConfigSnapshot` / `ZhuyeRemoteStatus` /
    `ZhuyeTailscaleStatus` 类型。
  - Index barrel re-export；`commands.test.ts` 增加 8 条转发断言
    （带默认值的 config get/update、无参数的 tailscale status、
    无参数的 daemon 命令 preview/start/stop/status）。
- **功能 UI**（`src/features/remote/`）：
  - `RemoteView.tsx` — PageShell + 4 个卡片区块：iOS 配置（host/port/auth/
    auto_connect 编辑表单 + 保存）、Tailscale 检测（状态徽标 + DNS 名 +
    IPv4 显示）、Daemon 提示（命令预览 + 复制到剪贴板）、传输状态
    （断开/连接状态显示）。
  - `useRemoteController.ts` — 4 个 TanStack Query 查询（remote config、
    remote status、tailscale status、daemon 命令预览）+ update mutation
    + iOS 配置表单的草稿编辑状态。
  - `RemoteView.module.css` — 纯 token 卡片布局样式。
  - 5 个测试：页面标题、4 张卡片可见、ready 徽标 + endpoint 显示、
    tailscale 字段渲染、daemon 预览文本展示、保存转发 update。
- **路由 + 导航**：注册 `/remote` 路由；`ActivityBar`
  新增 Remote 入口（`Wifi` 图标）；i18n `shell.nav.remote`（en/zh-CN）。
- **范围说明**（后续计划）：真正的 TCP JSON-RPC daemon 二进制
  （`src-tauri/src/bin/zhuye_daemon.rs`）尚未实现 —— 需要
  独立的 workspace crate 和交叉编译目标。iOS 客户端
  应用也尚未启动。当前实现先提供桌面配置
  界面与 Tailscale 网络检测作为前置。
- **验证**：`cargo check` ✅、`cargo test -p zhuye-app-core -- tailscale`
  ✅（6 通过）、`cargo test -p zhuye-desktop -- remote` ✅（7 通过）、
  `pnpm typecheck` ✅、`pnpm test` ✅（61 文件 / 524 测试）。

### 新增 — Phase 1 第 3 项：Agent 定义管理（profile UI）

落地 Phase 1 第 3 项的最后一个切片：端到端的 agent profile 管理。
现在可以在桌面端创建 / 编辑 / 删除 agent 定义，
以 Markdown + YAML frontmatter 形式存储于 `~/.zhuye/agents/<name>.md`，
与 TUI/CLI 共享。

- **依赖**：`src-tauri/Cargo.toml` 新增
  `zhuye-agent-def = { workspace = true }` + `serde_yaml`
  （serde_yaml 用于保存时的 frontmatter 序列化；
  vendor crate 仅提供解析器）。
- **后端命令**（`src-tauri/src/commands/agents.rs`）：
  - `zhuye_list_agent_defs` / `zhuye_get_agent_def` /
    `zhuye_save_agent_def` / `zhuye_delete_agent_def` /
    `zhuye_parse_agent_md`（无副作用的预览/校验）。
  - 保存时序列化 frontmatter（YAML，省略空的 optional 字段）+ body，
    然后重新解析写入的文件做往返校验。
  - 路径安全：`path_for()` 拒绝名称中的空 / `..` / 斜杠 / 反斜杠 /
    NUL，防止越出 `~/.zhuye/agents/` 的路径穿越。
  - 错误映射：`From<AgentDefError> for CommandError`。
  - 4 个单元测试：序列化往返、minimal 省略 optional、
    路径穿越拒绝、文件名构建。
- **前端包装**（`src/utils/commands/agents.ts`）：5 个函数 +
  `ZhuyeAgentDef` / `ZhuyeMemoryScope` 类型。`index.ts` re-export；
  `commands.test.ts` 中 4 条转发断言。
- **功能 UI**（`src/features/agents/`）：
  - `AgentsView.tsx` — PageShell + 列表行（name / description / model /
    readonly / spawnable 徽标）+ New 按钮。
  - `AgentEditor.tsx` — 全字段编辑器：name / description / model /
    tools（csv）/ disallowed_tools（csv）/ spawnable / readonly /
    max_turns / max_result_chars / memory scope / system_prompt（markdown
    body）。编辑时锁定名称（重命名会改变文件）。
  - `useAgentsController.ts` — query + save/delete mutations + 草稿状态。
  - 5 个冒烟 + 行为测试。
- **路由 + 导航**：注册 `/agents` 路由；`ActivityBar` 新增
  Agents 入口（`Bot` 图标）；i18n `shell.nav.agents`（en/zh-CN）。
- **验证**：`cargo check` ✅、`cargo test commands` ✅（21 通过）、
  `pnpm typecheck` ✅、`pnpm test` ✅（59 文件 / 508 测试）。

### 新增 — Phase 1 第 2 项：Schedule（cron）命令面 + UI

端到端落地 cron 驱动的自主触发（后端 → 包装 → UI）。vendor
`zhuye-stream::cron::CronScheduler` 现已接入桌面端：
`install_agent_thread` 注入真实的 `AgentThread::submission_sender()` 并
启动 30s driver tick；到期的 job 会把其 `prompt` 作为
`Submission::user_input` 发送到 agent 循环。

- **依赖**：`src-tauri/Cargo.toml` 新增
  `zhuye-stream = { workspace = true }`。
- **状态注入**：`MinimalAgentInner.cron_scheduler:
  RwLock<Option<CronScheduler>>`（安装前为 None）。facade
  `MinimalAgent::install_cron_scheduler(sender)` 用真实 sender 构建调度器，
  迁移既有 job，启动 30s driver 并写回。
  供命令层使用的 `cron_scheduler()` 访问器。
- **后端命令**（`src-tauri/src/commands/schedule.rs`）：
  - `zhuye_list_schedules` / `zhuye_add_schedule` /
    `zhuye_update_schedule` / `zhuye_remove_schedule` /
    `zhuye_get_schedule_status`。
  - 错误映射：新增 `From<CronParseError> for CommandError`；`thiserror`
    `Display` 保留 variant 信息。
  - 3 个单元测试覆盖 create/list/update/delete 链、非法表达式
    拒绝和错误映射。
- **前端包装**（`src/utils/commands/schedule.ts`）：5 个函数 +
  `ZhuyeCronJob` / `ZhuyeScheduleStatus` 类型（snake_case vendor payload；
  camelCase 状态信封，对应 Rust `rename_all`）。`index.ts`
  新增 re-export；`commands.test.ts` 增加 4 条转发断言。
- **功能 UI**（`src/features/schedule/`）：
  - `ScheduleView.tsx` — PageShell + 状态徽标（`enabled/total active`）+
    内联创建表单 + job 行（schedule / prompt / next-fire + 开关 /
    移除）。
  - `useScheduleController.ts` — list + status 的 TanStack Query + 3 个
    mutations（add / toggle / remove），带 toast + invalidation。
  - `ScheduleView.module.css` — 仅用 design token。
  - 6 个冒烟 + 行为测试。
- **路由 + 导航**：注册 `/schedule` 路由；`ActivityBar` 新增
  Schedule 入口（`Clock` 图标）；i18n `shell.nav.schedule`（en/zh-CN）。
- **范围外（下一步）**：`run_now`（需要 vendor `pub async fn run_now(&self)`
  —— `CronScheduler::tick` 是 public 但读取私有的 `jobs` Arc；上游一行
  访问器是干净路径）、持久化（vendor 调度器是
  内存态；重启丢 job）、tick 间隔配置、一次性 `run_at`。
- **验证**：`cargo check` ✅、`cargo test commands::schedule` ✅（3/3）、
  `pnpm typecheck` ✅、`pnpm test` ✅（58 文件 / 499 测试）。

### 新增 — Phase 1 多 agent 功能 UI（Tasks 看板）

端到端补全 Phase 1 第 1 项（「Team/Task/Coordinator 命令面」）：
后端命令（上上个切片）和 IPC 包装（上个切片）现在可以在桌面功能
视图中驱动。多 agent 任务协调首次在 GUI 中可见、可操作。

- **新功能** `src/features/tasks-board/`：
  - `TasksBoardView.tsx` — 页面外壳，含 List / Board 视图切换
    （`SegmentedControl`）、活跃列表选择器（自由文本 list id + 来自
    `zhuye_list_teams` 的 team chip）和内联创建表单。
  - `useTasksBoardController.ts` — `zhuye_list_tasks` /
    `zhuye_list_teams` 的 TanStack Query + 四个 mutations（create /
    claim / advance-status / delete），带 toast + 缓存失效。沿用
    `useMemoryController` 的形状（2026-07-25 重构先例）。
  - `TaskRow.tsx` — 展示性行，含 id / subject / claimer / 状态
    徽标 + 按状态的操作（Claim / Start / Complete / Delete）。
  - `TaskCreateForm.tsx` — 内联创建表单（subject / description / owner）。
  - `TasksBoardView.module.css` — 仅用 design token 的样式（无 inline
    hex），board 视图是 3 列网格，900px 以下折叠为 1 列。
  - `index.ts` — feature barrel。
- **路由**：`tasksRoute`（`/tasks`）注册到 `src/router.tsx`。
- **导航**：`ActivityBar` PRIMARY 分组新增 Tasks 入口
  （`FolderKanban` 图标）；新增 i18n 键 `shell.nav.tasks`（en/zh-CN）。
- **测试**：`TasksBoardView.test.tsx` — 8 个冒烟 + 行为用例，覆盖
  空态、创建表单提交、board 视图切换、带操作按钮的预置行，
  以及 claim / complete / delete 转发到正确命令。
  全套：57 文件 / 489 测试通过。
- **范围外（下一步）**：Phase 1 第 2 项 —— Schedule（cron）命令面
  （后端 `commands/schedule.rs` + 包装 `commands/schedule.ts` + UI）。

### 新增 — Phase 1 多 agent IPC 包装（前端）

为上个切片落地的 Task/Team 命令提供前端 TypeScript 包装。
这 10 个后端命令现在可从
`@/utils/commands`（以及兼容 barrel `@/utils/commands` /
`@/utils/tauri`）调用。

- **新包装**：
  - `src/utils/commands/tasks.ts` — `zhuye_list_tasks` /
    `zhuye_create_task` / `zhuye_get_task` / `zhuye_update_task` /
    `zhuye_claim_task` / `zhuye_delete_task` + 类型 `ZhuyeTask`、
    `ZhuyeTaskStatus`、`ZhuyeTaskPatch`、`ZhuyeTaskUpdateResult`、
    `ZhuyeTaskStatusChange`。
  - `src/utils/commands/teams.ts` — `zhuye_list_teams` /
    `zhuye_upsert_team` / `zhuye_get_team` / `zhuye_delete_team` +
    类型 `ZhuyeTeam`、`ZhuyeTeamMember`。
- **类型保真**：`Task` / `TeamFile` / `TeamMemberSpec` 逐字对应
  vendor serde 形状（snake_case，因为 Rust 类型未
  derive `rename_all = "camelCase"`）。只有 `TaskUpdateResult` 信封是
  camelCase（对应 `commands/tasks.rs` 中的 Rust
  `#[serde(rename_all = "camelCase")]`）。`TaskPatch` 用
  `T | null | undefined` 镜像 `Option<Option<T>>`
  三态。
- **Barrel 接线**：`src/utils/commands/index.ts` re-export 两个模块
  （置于 `hooks` 之后、`git` 之前）。兼容 barrel
  （`src/utils/commands.ts`、`src/utils/tauri.ts`）经既有的
  `export * from './commands/index'` 链自动获得。
- **测试**：`src/utils/commands.test.ts` 增加 8 条转发断言，
  锁定全部 10 个新包装的命令名 + 参数键不变量
  （沿用既有 per-domain 模式）。全套：
  56 文件 / 481 测试通过。

### 新增 — Phase 1 多 agent 命令面（Task / Team）

后端 `vendor/zhuye-task` 早已实现完整的 `TaskManager` API
（Task/Team CRUD + 原子认领 + 依赖跟踪），但它既不是 Tauri 应用的
依赖也未暴露为命令。本次落地多 agent 桌面路线图的
第一个切片：把 `TaskManager` 接入 `MinimalAgentInner` 并暴露
10 个命令，让前端可以观察 / 驱动多 agent 协同。

- **依赖**：`src-tauri/Cargo.toml` 新增
  `zhuye-task = { workspace = true }`。存储复用 vendor 默认 home
  （`~/.zhuye/tasks/<list>/`、`~/.zhuye/teams/<name>.json`），与
  TUI/CLI 共享 —— 无新配置项，不改 vendor。
- **状态注入**：`MinimalAgentInner` 现持有
  `Arc<zhuye_task::TaskManager>`（Phase 0 形态：无 `hook_engine` /
  `event_sink`；它们在前端 UI 订阅任务生命周期事件时落地）。
  新增 facade 访问器 `MinimalAgent::task_manager()`。
- **命令**（`src-tauri/src/commands/tasks.rs`，注册于
  `src-tauri/src/lib.rs::invoke_handler`）：
  - Task：`zhuye_list_tasks` / `zhuye_create_task` / `zhuye_get_task` /
    `zhuye_update_task` / `zhuye_claim_task` / `zhuye_delete_task`。
  - Team：`zhuye_list_teams` / `zhuye_upsert_team` / `zhuye_get_team` /
    `zhuye_delete_team`。
- **返回类型整形**：`zhuye_update_task` 返回扁平化的
  `TaskUpdateResult { task, updatedFields, statusChange? }` 而非
  vendor `UpdateOutcome`（其 `(TaskStatus, TaskStatus)` 元组对前端
  不友好且类型缺 `Serialize`）。以 camelCase 序列化
  以匹配既有 IPC 约定。
- **错误映射**：`commands/error.rs` 新增
  `From<zhuye_task::TaskError> for CommandError`；`TaskError` 的
  `thiserror::Display` 确保不丢失
  variant 信息。
- **测试**：`commands::tasks` 覆盖 task create→get→update→list→claim→
  delete、team upsert→get→list→delete 和错误映射（3 个测试，
  全绿）。不启动 Tauri 运行时（沿用 `commands/sessions.rs` 模式）。
- **范围外（后续轮次）**：前端 IPC 包装
  （`src/utils/commands/{tasks,teams}.ts`）、功能 UI
  （`src/features/{tasks-board,agents}/`）、Task 生命周期事件的
  `hook_engine`/`event_sink` 注入、Schedule（cron）命令、Coordinator
  模式开关。

### 变更 — 结构重构（规范化实时状态文档）

结构重构后的规范化实时状态文档整理。无代码或
运行时行为变更；仅更新文档。模块布局重写为
与重构后的文件树一致。移除过时的硬编码计数（Tauri 命令
数、命名空间数等），改用「按域拆分」表述。

- **后端 `src-tauri/src/commands/`**：每个 `#[tauri::command]` 函数体现在位于
  `src-tauri/src/commands/<domain>.rs` 的按域模块中；薄壳
  `src-tauri/src/commands/mod.rs` re-export 它们。共享错误助手位于
  `src-tauri/src/commands/error.rs`（`CommandError` / `CommandResult`）。域
  模块涵盖 agent / allowlist / config / export / files / git / hooks /
  memory / search / sessions / shell / skills / update / workspaces。完整
  命令清单枚举于 `docs/protocol-bridge.md` §2.0 并注册在
  `src-tauri/src/lib.rs::invoke_handler`。

- **后端 `src-tauri/src/` 支撑模块**：从
  `state.rs` 拆出的私有助手现与其并列：`hook_store.rs`、`memory_store.rs`、
  `shell_sessions.rs` 和 `workspace_state.rs`。public 模块仍为
  `state.rs`、`events.rs`、`dock.rs`、`menu.rs`、`shortcut.rs`、`tray.rs` 和
  `mcp.rs`。

- **前端 agent store**：Zustand store 实现现为
  `src/stores/agent/` 模块（`store.ts`、`reducer.ts`、`turns.ts`、`toast.ts`、
  `servers.ts`、`types.ts`、`useAgent.ts`、`index.ts`）。`src/stores/agentStore.ts`
  保留为薄兼容 facade，re-export `useAgentStore`、
  `reduceEvent`、`useAgent` 和来自 `./agent` 的类型联合。新代码应
  直接从 `@/stores/agentStore` 导入（或从 `./agent` 获得更细
  粒度）；旧 `src/services/agent.ts` re-export 继续可用。

- **Composer 归属**：`Composer` 现由 `src/features/composer/` 持有
  （`Composer.tsx`、`SlashPopup.tsx`、`MentionPicker.tsx`、`AttachmentBar.tsx`、
  `slashCommands.ts`、`slashEngine.ts`、`useComposerInput.ts`、
  `useComposerSubmission.ts`、`useAttachments.ts`、`usePromptHistory.ts`）。原先的
  `src/features/messages/Composer.tsx` 现为薄 re-export 垫片 ——
  `export { Composer } from '@/features/composer/Composer'` —— 因此既有
  导入继续可用。

- **Settings 拆分**：`src/features/settings/` 拆为：
  - 顶层外壳 —— `SettingsView.tsx`、`ConfigForm.tsx`、`configSchema.tsx`
  - `sections/` —— `DisplaySection.tsx`、`NotificationsSection.tsx`、
    `UpdatesSection.tsx`（各自带适用的 `.ssr.test.tsx`）
  - `components/` —— `StructuredField.tsx`、`ComplexEditors.tsx`、`index.ts`
    （共享表单原子 + 复杂区块编辑器）
  - `config/` —— `schema.ts`（按 `ZhuyeConfig` 区块的 FieldSpec 目录）、
    `toml.ts`（保持未知键完整的纯读/写助手）、`index.ts`
    （barrel）、`toml.test.ts`

- **前端 IPC 包装**：按域包装现在位于
  `src/utils/commands/<domain>.ts`，由
  `src/utils/commands/index.ts` 聚合。`src/utils/tauri.ts` 和 `src/utils/commands.ts`
  保留为兼容 barrel，从 `./bridge` + `./commands`
  + `./types` re-export。`src/utils/bridge.ts` 是底层 `invoke` / `listen` + Tauri
  上下文回退层，带 `isMissingTauriInvokeError` 守卫。

- **i18n 拆分**：运行时拆为
  `src/utils/i18n/{context.tsx,locale.ts,interpolate.ts,lookup.ts,types.ts}`；
  `STRINGS` 字典在 `src/utils/i18n/strings/index.ts` 中由
  `src/utils/i18n/strings/` 下的按命名空间目录模块合并组成
  （about / app / apps / chat / collaboration / common / composer / debug /
  design / dictation / files / git / home / inspector / memory / mobile /
  modal / models / notifications / palette / permissionMode / plan / prompts /
  settings / shell / sidebar / skills / slash / terminal / threads / toast /
  update / workspaces）。`src/utils/i18n.ts` 是兼容 barrel，
  re-export 运行时 API 及合并后的 `STRINGS` / `ALL_KEYS`。

- **Modal 拆分**：`src/features/modals/` 现在每个 modal body 一个
  `.tsx` —— `ApprovalModal.tsx`、`QuestionModal.tsx`、`AskUserModal.tsx`、
  `PlanReadyModal.tsx`、`ApprovalHistory.tsx` —— 外加共享的 `ModalShell.tsx`
  和 `index.tsx` 的 `ModalStack` 编排器。

- **Terminal / memory / shell 拆分**：有状态编排抽为
  同目录的 controller：
  - `src/features/terminal/TerminalView.tsx`（展示层）+
    `src/features/terminal/useTerminalController.ts`（sessions / lines /
    run / kill / clear）
  - `src/features/memory/MemoryView.tsx`（展示层，含 `MemoryRow.tsx`
    和 `MemoryAddForm.tsx`）+ `src/features/memory/useMemoryController.ts`
    （TanStack query + mutations + 过滤/编辑/新表单状态）
  - `src/features/shell/hooks/{useCommandPaletteShortcut,usePaletteActions,useThemeCycle}.ts`
    承担 shell 层交互。

- **文档更新**：`AGENTS.md`、`README.md`、`docs/codebase-map.md`、
  `docs/architecture.md`、`docs/protocol-bridge.md` 和 `docs/changelog.md`
  重写为以重构后布局为规范的实时状态。changelog 之外无
  历史评注。所有引用路径均存在。

### 修复 — 核心 UX

- **窗口拖拽区**：TitleBar 的 `-webkit-app-region: drag` 现在真正生效。在
  `src/render/styles/base.css` 中加固 `[data-tauri-drag-region]`（`position: relative; z-index: 1;
  user-select: none`），避免 flex/transform 祖先截获拖拽。在
  `src/features/shell/TitleBar.module.css` 中对 `.bar` / `.left` / `.right` / `.title` / `.sessionStatus`
  显式声明 `-webkit-app-region: drag` 作为双保险。放宽
  `AppShell.module.css` 的 `.shell { overflow: clip }`（原为 `hidden`），让拖拽元素
  真正收到 mousedown。TitleBar 增加 `onMouseDown` 守卫，防止 webview
  抢焦点破坏原生拖拽。

- **全项目 i18n（英语 + 简体中文）**：`src/utils/i18n.ts` 从
  32 个键扩展到 **280+ 个键**、覆盖 24 个命名空间（`common`、`app`、`shell`、`sidebar`、
  `threads`、`composer`、`chat`、`settings`、`palette`、`modal`、`home`、`files`、`git`、
  `terminal`、`skills`、`workspaces`、`models`、`plan`、`prompts`、`notifications`、
  `about`、`apps`、`collaboration`、`debug`、`mobile`、`update`、`memory`、`dictation`、
  `design`、`toast`、`slash`、`permissionMode`、`inspector`）。此前硬编码英文文案的 43 个组件
  全部改为经 `useI18n()` 渲染。标题、aria-label、
  toast、命令面板条目、slash 命令、听写语言（`zh-CN` /
  `en-US`）、权限模式描述、配置 schema 字段标签与
  占位符、全部四个 modal（Approval / Question / AskUser / PlanReady）、
  ConfigForm 每个区块、每个路由视图（Home / Files / Search / Git / Terminal / Skills
  / Workspaces / Models / Plan / Prompts / Notifications / About / Apps / Collaboration
  / Debug / Mobile / Update / Memory / Dictation / DesignSystem）全部本地化。目录
  一致性由 `src/utils/i18n.test.ts` 保证（一致性 + 插值 + 复数 +
  回退）。持久化到 `localStorage` 并在切换时同步到 `<html lang>`。

- 新增持久化的英/简体中文本地化，Settings 中提供语言选择器，覆盖核心 shell、聊天、会话和设置 UI。
- 用全结构化表单取代仅覆盖 provider 的窄表单，为 `vendor/zhuye-config/src/schema.rs` 支持的每个区块渲染直接输入项：`active`、`anthropic`、`openai`、`ollama`、`compact`、`token_budget`、`sandbox`、`routing.{main,compact,subagent}`、`coordinator`、`ask_user_question`、`model`、`analytics`、`notifications`、`postgres_session`、`sse_redis`、`bridge`、`voice`、`dap`、`acp`、`sanitize`、`plugins`、`feature_flags`、`mcp_servers`、`lsp_servers`、`hooks`、`subagent_providers`、`config_version`。每个输入项就地编辑并序列化 TOML；高级 raw TOML 编辑器仍作为兜底出口。
- 会话选择现在会重放所选 rollout、替换过期聊天轮次，并显示本地化的加载、空态、重试和错误状态。通过 request id ref 做竞态保护。

### 新增

- **外观定制**：Settings → Display 现提供 system/dark/light 主题、自定义强调色、可调表面透明度、持久的本地或 URL 背景图以及背景图强度。外观偏好从既有 `zhuye.uiprefs.v1` 数据安全迁移并经共享 design token 应用；开启「减少透明度」时强制不透明表面并隐藏壁纸。
- `ConfigForm` 组件（`src/features/settings/ConfigForm.tsx`）与 `configSchema` 助手（`src/features/settings/configSchema.tsx`）。
- `src/features/messages/ChatView.test.tsx` 覆盖加载、空态、错误、重试、语言切换和会话清除流程（5 个用例）。
- 扩展 `SettingsView.test.tsx`，覆盖全部 25+ 个结构化输入和 `configSchema` 助手（5 个新用例）。

### 新增 — Batch 12（原生菜单接线 + 文档打磨）

- **原生菜单基础设施**：`src-tauri/src/menu.rs` 已提供 5 个子菜单
  （ZhuYe / Edit / Composer / View / Window），含 12 个带快捷键的菜单项：
  - ZhuYe：About / Check for Updates / Settings (Cmd+,) / Quit
  - Edit：Undo / Redo / Cut / Copy / Paste / Select All（Predefined）
  - Composer：Cycle Model (Cmd+M) / Cycle Reasoning (Cmd+R) / New Agent (Cmd+N) / Interrupt (Cmd+.)
  - View：Toggle Sidebar (Cmd+B) / Toggle Terminal (Cmd+T)
  - Window：Minimize / Zoom / Close
- **菜单事件转发**：`handle_menu_event` 向前端发出 `menu-*` 事件，覆盖
  Settings 导航、Cycle Reasoning、New Agent、Interrupt、Toggle Sidebar、Toggle Terminal。
  AppShell 增加 menu 事件监听器，经 `listen()` 处理这些事件。
- **听写 stub**：`DictationView` 显示 "Voice input coming soon"，带 Mic 图标
  及 Web Speech API / macOS Speech Recognition 路线图。
- **更新视图**：`UpdateView` 显示来自 ping 查询的当前版本、经
  `bash scripts/install.sh` 的手动更新说明，以及 tauri-plugin-updater 集成备注。
- **TitleBar ⌘K 提示**：右侧 Search 图标 + "⌘K" 键盘提示（带 tooltip），
  让 CommandPalette 更易被发现。
- **StatusBar 会话计数**：来自 `zhuye_list_sessions` 的 MessagesSquare 图标 + 会话数，
  tooltip 为 "N sessions on disk"。
- **文档**：changelog.md + protocol-bridge.md + codebase-map.md 更新覆盖
  全部 B1-B12 变更。342/342 测试全部通过；tsc 无错；cargo check 无错。

### 新增 — Batch 1 (协议层 + app-core 基础)

- **协议类型生成 (B1-01)**:给 `vendor/zhuye-protocol` 的 `EventMsg` / `Op` /
  `Submission` / `UserInputItem` / `ContentBlock` / `Question` 等所有
  协议类型加上 `schemars::JsonSchema` derive。重写 `dump_schema` example
  真正从 Rust 导出 2944 行 JSON Schema(33 EventMsg + 15 Op variants +
  所有嵌套 payload)。新增 `scripts/dump-ts-types.sh` + `pnpm run types:gen`。

- **ZhuyeEvent union 类型 (B1-02)**:用 `EventMsgByType` discriminated
  union 重写 `src/types/protocol.ts`,使 `event.msg.type` 收窄 payload 形状。
  涵盖全部 33 个 EventMsg variant + 15 个 Op variant + 完整
  `UserInputItem` / `ContentBlock` / `ReviewDecision` / `AskUserAnswer` 等。

- **Submission 构造器 (B1-03)**:新建 `src/protocol/submissions.ts`,
  导出 `userInputText` / `userInputImage` / `userInputSkill` / `compact` /
  `rewind` / `shutdown` / `toolApproval` / `hookApproval` / `planApproval` /
  `enterPlanMode` / `exitPlanMode` / `setEffort` / `setPermissionMode` /
  `cyclePermissionMode` / `askUserQuestionResponse` / `askUserInputResponse`
  等 16 个 Submission 构造器,统一 id 生成。

- **reducer 覆盖全部 33 variant (B1-04)**:重写 `agentStore.ts::reduceEvent`
  处理 `turn_rewound` / `shutdown_complete` / `token_count` / `config_reloaded` /
  `routing` / `collab_started` / `collab_message` / `collab_finished` /
  `mcp_tool_invoked` / `lsp_server_started` / `lsp_server_failed` /
  `plan_request` / `plan_ready` / `plan_approved` / `plan_rejected` /
  `permission_mode_changed` 等之前被静默丢弃的事件。新增 store 字段:
  `tokens` / `collabSessions` / `mcpInvocations` / `lastRouting` /
  `configReloadedAt`。

- **reducer 单元测试 (B1-05)**:新增 `src/stores/agentStore.test.ts` 38 个
  单元测试覆盖所有 33 个 EventMsg variant。

- **agentEventBus fan-out 服务 (B1-06)**:新建 `src/services/agentEventBus.ts`
  —— 单 Tauri `zhuye_event` 订阅 + 引用计数 + 消费者错误隔离。`agentStore`
  改用 bus 而非自开 listener;Inspector / Notifications / DevTools 可
  各自订阅同一事件流。7 个单元测试。

- **后端域管理命令 (B1-07)**:新增 12 个 Tauri 命令 + 状态方法:
  - `zhuye_list_workspaces` / `zhuye_set_workspace` / `zhuye_current_workspace`(B9-06)
  - `zhuye_list_skills`(B11-06)— 扫描 `~/.zhuye/skills/**/SKILL.md` + `<cwd>/.zhuye/skills/**/SKILL.md`
  - `zhuye_list_memory` / `zhuye_add_memory` / `zhuye_remove_memory`(B11-01)
  - `zhuye_list_hooks` / `zhuye_toggle_hook`(B11-02)
  全部 12 个命令注册到 `src-tauri/src/lib.rs::invoke_handler`;TS 包装
  在 `src/utils/commands.ts`。

### 验证

- `cargo check -p protocol` ✓(76 单元测试通过)
- `cargo check src-tauri` ✓
- `cargo test -p zhuye-desktop` ✓(5/5)
- `pnpm typecheck` ✓(0 errors)
- `pnpm test` ✓(257/257 通过)



### 修复 — 顶栏贯通 + 红绿灯避让 + drag region

- **根因**:`tauri.conf.json` 已设 `titleBarStyle: "Overlay"`(红绿灯按钮浮在
  webview 之上),但 React 树**没有任何元素为红绿灯预留避让空间**,
  `ActivityBar` 的 32px "R" logo 正好被 3 个圆点盖住。同时 `base.css` 的
  `[data-tauri-drag-region]` 规则虽然存在,**全代码库没有任何元素挂这个属性** ——
  整个窗口无法靠标题栏拖动。此外旧 `TitleBar` 只横跨主区(嵌在 `.main` 内),
  与 ActivityBar/Sidebar 视觉脱节,与「一条贯通全宽的深色顶栏」范式不符。
- **修复**:
  - `AppShell` 把 `TitleBar` 从 `.main` 内提升到 `.shell` 顶层(与 ActivityBar 同级、
    在它之前),顶栏现在横跨整个窗口宽度;`.body`(ActivityBar + Sidebar + Main + Inspector)
    全部从顶栏下方开始。
  - `TitleBar` 根元素挂 `data-tauri-drag-region`(整条顶栏可拖动窗口);内部 button/a/input
    由 `base.css` 既有规则自动 `no-drag`,sidebar/inspector toggle 仍可点击。
  - 新增 `--titlebar-height: 40px` / `--traffic-light-gutter: 80px` token;
    `TitleBar.module.css` 用 token 驱动高度 + 左 padding 为红绿灯让位。
- **回归保护**:`AppShell.test.tsx` 新增断言 TitleBar 是 `.shell` 的第一个子元素
  且挂了 `data-tauri-drag-region`。

### 修复 — 主内容区永久空白（严重回归）

- **根因**:`AppShell` 用 `children` prop 渲染主内容,但 TanStack Router v1 的
  root route component 不会收到 children —— 必须渲染 `<Outlet />` 才能把
  匹配到的子路由(HomeView / ChatView / SettingsView / …)挂到 DOM。
  现象:打开 app,ActivityBar / Sidebar / TitleBar / StatusBar 都正常,
  **唯独中间主区域永远是空白**(无论点哪个路由)。
- **修复**:`AppShell` 改用 `<Outlet />`;同步更新 `AppShell.test.tsx` +
  `app.smoke.test.tsx` 的 Outlet mock,新增回归测试断言 Outlet 内容真的挂载。
- **StatusBar 模型显示**:之前 store.session 为空时永远显示 "no model",
  哪怕后端 `zhuye_agent_status` 查询返回了真实 model —— 现在按
  store.session → statusQuery.data.has_model → "no model" 三级 fallback,
  并把 `degraded_reason` 作为 tooltip 暴露。
- **TitleBar session 文案**:`session: (waiting...)` → `(waiting…)`(排版),
  并在 statusQuery 有 model 时显示真实 model 名,而不是永远 "waiting"。

### 变更 — UI 全面重建收尾（打磨 + a11y + 测试 + 文档）

#### 功能性 bug 修复
- **`AppShell.Sidebar` 接线**:`onNewChat` 接入 → 导航 `/chat` 并清 active；`onSelect`
  同步 URL（`/chat/$sessionId`）+ 本地高亮。之前 "New chat" 按钮点击无反应。
- **`ChatView` 读 sessionId**:显示当前 viewing session banner（info 色 + monospace ID）。
- **`ActivityBar` active 边界修复**:`pathname.startsWith(prefix + '/')` 取代裸 `startsWith`,
  避免 `/git` 误匹配 `/github-webhook`。`aria-current="page"` 加到当前路由图标。

#### ModalShell 加固
- `aria-modal="true"` + `role="dialog"` + `tabIndex={-1}`。
- **焦点陷阱**:Tab/Shift+Tab 在 dialog 内循环,打开聚焦 primary,关闭还原焦点。
- **Enter 收紧**:仅当焦点在 dialog 容器自身（非 INPUT/TEXTAREA/SELECT/BUTTON）
  时触发 primary,避免输入表单时误提交。
- **响应式**:`<480px` 时 dialog 自适应到视口宽度,无溢出。
- 新增 `ModalShell.test.tsx` (7 测试:open 切换/Esc/overlay 点击/内部点击/footer
  省略/焦点还原)。

#### AppShell / 响应式 / a11y
- **响应式布局**:`<1100px` Inspector 变窄;`<900px` Sidebar+Inspector 转 absolute
  overlay;`<600px` Main 占满。
- **`MessageList` 空态优化**:从裸文字升级为 EmptyState 风格(图标 + 标题 +
  快捷键提示),加 `role="log"` + `aria-live="polite"` + `aria-label="Conversation"`。
- **`Composer` a11y**:`textarea` 加 `aria-label="Message ZhuYe"` + `autoFocus`;
  toolbar slash 按钮加 `aria-label`。
- **`Input/Textarea` a11y**:`invalid` 映射 `aria-invalid`。
- **`AppShell` a11y**:两个 `<aside>` 加 `aria-label="Sessions"|"Inspector"`。
- **WCAG AA 对比度修复**:`--text-muted` 深色 `#6b7488→#828c9f`,浅色
  `#8a93a6→#6b7488`,占位/提示文本达到 4.5:1。

#### 死代码清理 + i18n
- **删除 `SessionsView.tsx`**:死代码（Sidebar 包装,未被任何路由挂载）。从 sessions
  barrel 移除,更新 smoke test 和 README。
- **`i18n` 接入**:`DEFAULT_LOCALE` 改为 `en`(UI 主体语言),新增
  `composer.placeholder` / `chat.empty.title` / `chat.empty.hint` 三个键,中英双语
  一致。i18n 测试更新。

#### 文档同步
- **`docs/codebase-map.md`**:移除 `src/features/app/AppLayout.tsx`、`@widgets/*`、
  `(planned)` 标记;`shell/` 加入;`Composer` 路径纠正到 `features/messages/`。
- **`AGENTS.md`**:移除 `AppLayout`、`@widgets/*`、`Composer` 旧路径;`tokens.css`
  标记为 live;Hotspots 更新指向 `shell/`/`messages/`/`tokens.css`/`agentStore.ts`。
- **`docs/architecture.md`**:重写目录树(feature slice 枚举 `shell` 加入、`widgets/`
  移除);protocol-bridge 不再标 `(planned)`;State flow 图更新反映 Zustand
  single store。
- **`src/features/sessions/README.md`**:入口说明更新为 `AppShell` 渲染 Sidebar。

#### 新增测试 (38 个, 总数 170→208)
- `shell/AppShell.test.tsx` (5):初始状态/sidebar 折叠/inspector 切换/双折叠 round-trip。
- `design-system/primitives/SegmentedControl.test.tsx` (8):role/aria-checked/onChange/disabled/hint/size。
- `features/notifications/NotificationsView.test.tsx` (8):空态/错误/4 个 pending 源/MCP&LSP/plan/过滤/dismiss。
- `features/modals/ModalShell.test.tsx` (7):open 切换/Esc/overlay 点击/Enter/footer/焦点还原。
- `utils/theme.test.ts` (9):localStorage/data-theme/subscribe/getResolvedTheme/initTheme/jsdom fallback。
- `utils/i18n.test.ts` (6):DEFAULT_LOCALE=en / 双语对齐。
- 修改 `MessageList.test.tsx` (中文→英文空态文案)。
- 修改 `app.smoke.test.tsx` (移除 SessionsView barrel 断言)。
- 修改 `Button.test.tsx` / `settings/SettingsView.test.tsx`(此前阶段)。

**全套 210 测试绿,生产 build 成功(CSS 76KB / JS 627KB)。**

### 新增 — Batch 7（按工具 ToolCells + 审批历史）

- **ToolCells (B7-05)**:新增 `src/features/messages/ToolCells.tsx`,
  per-tool 渲染 `tool_call` TurnItem。`ICON_MAP` 把
  `shell`/`bash`/`read_file`/`write_file`/`create_file`/`web_fetch`/`web_search`
  映射到专属 lucide 图标(Terminal / FileText / FileEdit / FilePlus /
  Globe / Search),未知 tool fallback `Wrench`。`summarize(name, args)`
  给出短摘要(`$ command` for shell,path for read_file 等)。
  `StatusIcon`(running=Loader2 spin / done=CheckCircle2 / error=XCircle)。
  折叠 header + 原始 args 详情。
- **MessageList 集成**:`tool_call` case 改用 `<ToolCell />` 替代通用
  `Collapsible`;删掉本地 statusIcon 计算。
- **ApprovalHistory (B7-03)**:新增 `src/features/modals/ApprovalHistory.tsx`,
  按 `decidedAt` 倒序展示历史 approval 决策(approve / approve_for_session /
  deny),带专属图标(CheckCircle2 / ShieldOff / XCircle)和 time 戳;
  可配置 `limit`、空态文案。
- **vitest setup**:`afterEach(cleanup)` 加入,避免 testid 跨测试泄漏。
- **jsdom polyfill**:`Element.prototype.scrollIntoView = noop`，
  让 autoscroll 组件在测试环境不报错。

### 新增 — Batch 11（记忆管理视图）

- **MemoryView (B11-01)**: 新 `src/features/memory/MemoryView.tsx`,
  通过 `zhuye_list_memory` / `zhuye_add_memory` / `zhuye_remove_memory`
  与后端同步持久记忆。
  - Scope 过滤: All / Global / Project / Session 四个 tab,
    实时计数;`filterBar` + `addBtn` 一行完成。
  - 新增表单: scope select + key + value input + Save button,
    点击 Add 展开,Cancel 收起。
  - 内联编辑: 点击 edit → textarea + Save/Cancel; delete → Trash2。
  - 空态: "Add a key above or let the agent learn your preferences."
- **router**: 新增 `/memory` → `MemoryView` 路由。
- **测试**: MemoryView 5 个 vitest (title/filters/add toggle/form/empty state)。
  342/342 tests pass; tsc clean; cargo check clean。

### 新增 — Batch 10（CommandPalette + ⌘K 键映射 + StatusBar 会话计数）

- **CommandPalette (B10-01)**:新 `src/features/command-palette/` 目录
  - `CommandPalette.tsx`: 模态浮层 + 输入框 + 模糊匹配列表; ↑↓ 选择,
    Enter 触发,Esc 关闭; backdrop blur + 最大 30 条可见;
    支持 `to`(路由导航) / `slash`(/compact /interrupt 等) / `run`(回调)。
  - `registry.ts`: 45+ 条命令覆盖全部导航(Home/Chat/Sessions/Settings/Files/
    Models/Skills/Workspaces/Git/Terminal/Plan/Prompts/About/Update/
    Notifications/Debug/Apps/Collaboration/Dictation/Mobile/Design-system),
    Session actions(New/Clear all/Export/Save config),
    Slash actions(/compact /interrupt /clear /help /rename /export),
    Theme(cycle/dark/light/system + current)。
  - `fuzzy.ts`: 轻量模糊匹配(子序列 + 开头加权 + 连续匹配加分 + keywords);
    7 个单元测试覆盖。
- **AppShell ⌘K 集成**: `AppShell.tsx` 添加全局 keydown listener(⌘K / Ctrl+K
  toggle palette, Esc close); `CommandPalette` 挂载在 AppShell 底部。
- **TitleBar**: 右侧新增 `Search ⌘K` 键盘快捷提示(kbd hint + tooltip)。
- **StatusBar session count**: 新增 `zhuye_list_sessions` 查询,
  在状态栏右侧显示 MessagesSquare 图标 + session 总数,
  带 tooltip(「N sessions on disk」)。
- **测试**: fuzzy 7 + CommandPalette 6 = 13 个新 vitest。337/337 tests pass;
  tsc clean; cargo check clean(无 Rust 变更)。

### 新增 — Batch 9（文件树 + 代码编辑器 + 工作区切换器）

- **Backend (B9-01)**:新 `zhuye_list_dir(path?, maxDepth=4)` 返回
  `DirListing { root, entries, truncated }`,跳过 dotfile + node_modules /
  target / dist 等;封顶 2000 entries,按 dir→file,名称排序。`DirEntry`
  含 name/path/kind/size/mtime/depth。
- **Backend (B9-01)**:新 `zhuye_read_file(path)` 返回
  `FileReadResult { path, content, size, binary, truncated }`,1 MiB 上限,
  NUL byte 判 binary(返回空 content),`canonicalize` 后必须仍在 workspace
  下(防 `..` 逃逸)。
- **Frontend FileTree (B9-01)**:新 `src/features/files/FileTree.tsx`,
  flat 列表按 parent path 构造折叠树,默认打开 depth-0 目录;按扩展名
  分文件图标 (Code/Text/Generic),size 显示(B/K/M)。5 个测试覆盖。
- **Frontend CodeEditor (B9-01)**:新 `src/features/files/CodeEditor.tsx`,
  只读代码预览,左 gutter 行号 + prismjs 高亮(13 种语言:
  rust/typescript/javascript/jsx/tsx/bash/json/yaml/toml/python/go/
  markdown/css/markup);不支持的扩展回退 plaintext;binary 文件显示提示;
  >1 MiB 标 "clipped to 1 MiB"。5 个测试覆盖。
- **FilesView 重写**:左 FileTree + 右 CodeEditor split 布局;顶 path bar
  + 刷新按钮;empty / error / loading 三态;`width="lg"`。
- **WorkspacesView 升级 (B9-04)**:每个非 active workspace 卡片右侧加
  "Use" 按钮(ghost sm size + ArrowRight 图标),点击调
  `zhuye_set_workspace` 后 invalidate `agent-status` 缓存 + toast 反馈
  (success / error)。
- **测试**:FileTree 5 + CodeEditor 5 = 10 个新 vitest。324/324 tests pass;
  tsc clean;cargo check clean。

### 新增 — Batch 8（Terminal：真实 shell 执行 + 流式输出）

- **Backend (B8-01)**:`zhuye_run_shell(cmd) -> ShellSession { id, command, cwd }`
  用 `tokio::process::Command` 启动 `/bin/zsh -lc` (macOS) / `/bin/sh -lc`。
  stdout/stderr 各起一个 `BufReader::lines()` 后台任务,通过
  `app.emit("zhuye_terminal_output", ShellOutputChunk)` 流式推给前端;
  主任务 `wait()` 后再 emit 一条 `stream="exit"` 携带退出码。
  进程在 `MinimalAgent` 的 `shell_sessions: HashMap<id, Arc<Mutex<Child>>>`
  中保留 kill handle。`zhuye_kill_shell(id)` 幂等,`start_kill + wait`;
  `zhuye_list_shell_sessions()` 诊断。
- **Frontend**:新增 `ZhuyeShellSession` / `ZhuyeShellOutputChunk` 类型
  + `zhuye_run_shell` / `zhuye_kill_shell` / `zhuye_list_shell_sessions` /
  `onTerminalOutput` 四个 IPC wrapper。
- **TerminalView 重写**:多 session tab 流(可点击切换)+ 行级流式渲染
  (`stdout`/`stderr`/`exit`/`error`/`info`/`input` 不同色)+ Kill 按钮
  + Clear 按钮 + 5K 行滚动裁剪 + autoscroll + 命令历史 input。
- **测试**:TerminalView 4 个 presentational tests;`scripts/dump-ts-types.sh`
  重新生成。

### 变更 — UI/UX 全面重建（阶段 4：剩余视图统一外壳 + stub 美化）
- **新增 `shell/PageShell`**:非 Chat 视图统一外壳(图标 + 标题 + 副标题 + 右侧操作 +
  滚动内容容器,sm/md/lg 三档宽度)。
- **剩余 13 个视图全部 CSS Modules 重写**:
  - **agent 操作类**:`Files`/`Git`/`Prompts` 卡片网格 + 快捷 prompt 按钮(sent 态 success
    反馈)。
  - **展示类**:`Skills`(工具表格 + Built-in/MCP 分组 badge)、`Collaboration`(MCP/LSP
    状态行 + 状态点 + future 卡)、`Workspaces`(workspace 卡片 + active 高亮)。
  - **信息类**:`About`(品牌卡 + info 表 + 链接)、`Update`(版本卡 + 命令块)。
  - **终端类**:`Terminal` 深色终端风(prompt + 命令输入 + CornerDownLeft 提示)。
  - **计划类**:`Plan` 计划卡片 + 编号步骤 + Approve/Reject DS Button(标注 sample data)。
  - **列表类**:`Threads` + `ThreadBucketGroup` + `ThreadItem`(active 高亮 + meta)。
  - **stub + dev**:`Apps`(sample data badge + Connect/Disconnect)、`Dictation`/`Mobile`
    (EmptyState coming soon)、`Debug`(深色 JSON 块 + 事件日志)。
- **ModalStack/ModalShell 视觉重写**:
  - `ModalShell`:header(title + close IconButton)+ body + footer(Deny/Approve for session/
    Approve 三按钮层级),backdrop blur,z-modal。
  - 4 个 modal(Approval/Question/AskUser/PlanReady)全部消费 token + CSS Modules。
- **品牌**:`index.html` title 改为 "ZhuYe Desktop"。
- **审计**:全 23 个 view 文件(19 路由 + Chat 三件套 + DesignSystem)100% CSS Modules 覆盖;
  view 层 inline style 硬编码颜色彻底清零(仅 Spinner 的动态 size prop 保留);
  emoji 图标全部替换为 lucide-react;M1.x scaffold 字样全部移除。
- **测试**:全套 170/170 绿,生产 build 成功(CSS 74KB / JS 625KB)。

### 变更 — UI/UX 全面重建（阶段 3：高频视图精修）
- **新增 primitive `SegmentedControl`**:分段选择控件(low/medium/high 互斥切换),
  支持 stacked 卡片式 + hint。
- **`SettingsView` 重写为 IDE 式二级导航 + 卡片**:
  - 左侧 nav(Provider / Permissions / Advanced)+ 右侧内容区。
  - 顶部始终可见的 Permission mode 快捷控件(auto/prompt/deny/plan)。
  - Provider 卡片:Anthropic/OpenAI 各一张,API key 带显隐切换(Eye/EyeOff IconButton),
    configured 时显示 success dot badge。
  - Permissions section:4 张 PermCard(带说明文案)。
  - Advanced:raw TOML 编辑器(等宽卡片)。
  - sticky Save 栏。
- **`HomeView` 重写为 dashboard**:
  - hero 区(R logo + 标题 + model/workspace 状态卡)。
  - Quick start 4 张大卡片(New chat / Workspaces / Models / Settings),hover 升起 + 箭头。
  - Recent sessions 卡片列表(相对时间 + token)。
  - 空态用 EmptyState primitive。
  - 新增 `/home` 路由 + ActivityBar Home 入口。
- **`ModelsView` 重写**:
  - Current model 大卡片(图标 + model 名 + ready badge + workspace)。
  - 降级态 EmptyState 引导去 Settings。
  - Reasoning effort 用 SegmentedControl(stacked + hint)+ Apply 按钮。
- **`NotificationsView` 重写**:
  - 顶部 error/pending 计数 badge。
  - All/Errors/Pending 过滤 tab。
  - 通知项 Card + 左侧语义色条(error/warn/info)+ lucide 图标。
  - 空态 EmptyState。
- **测试**:`SettingsView.test.tsx` 的 section 断言改 getAllByText(nav + section 同名)。
  全套 170/170 绿,生产 build 成功(CSS 51KB / JS 611KB)。

### 变更 — UI/UX 全面重建（阶段 2：IDE 式 Shell + 核心三件套）
- **新建 `src/features/shell/` IDE 三栏布局**:
  - `AppShell`:ActivityBar(56px) + Sidebar(可折叠) + Main + Inspector(可折叠) + StatusBar
    五区布局,取代旧的 Topbar/三栏/BottomBar 脚手架。
  - `ActivityBar`:lucide 图标导航(Chat/Files/Git/Terminal/Skills/Notifications +
    Settings/About),active 态从 `useLocation` 派生,tooltip 提示。
  - `TitleBar`:Main 顶部标题栏,显示当前 view 名 + session 状态(model @ provider /
    waiting) + permission badge + sidebar/inspector 折叠按钮。
  - `StatusBar`:底部状态栏,model@provider + 可点击循环 permission + workspace basename
    + MCP/LSP 失败计数 + 错误提示 + 主题切换按钮(Sun/Moon/Monitor 三态循环)。
  - `Inspector`:右侧面板,pending 交互计数 + MCP/LSP server 状态列表 + 最近错误。
- **核心三件套全部 CSS Modules 重写**:
  - `MessageList`:用户气泡右对齐 accent-subtle,助手左对齐 + R 头像 + markdown;
    thinking/tool_call/tool_output 统一用新抽出的 `Collapsible` 组件(左侧状态色条
    + lucide 图标 Brain/Wrench/CheckCircle/XCircle/Loader);streaming 光标改为
    CSS 脉冲块;移除顶部调试 session 行(已移到 TitleBar)。
  - `Composer`:卡片式容器(elevated bg + focus 环),toolbar 9 个 slash 命令 pill,
    底部 SlashSquare 触发按钮 + ArrowUp Send IconButton(primary 态),IME 安全
    Cmd/Ctrl+Enter。
  - `Markdown`:消费 token 的排版,代码块带 header(lang + Copy 按钮),Prism 深色
    okaidia 风格 token 配色。
  - `Sidebar` / `BucketGroup` / `SessionItem`:New chat 主按钮 + 搜索框 + 时间分桶
    + active 左边条 + token/meta 信息。
  - `SlashPopup`:深色阴影弹层 + 键盘选中高亮 + mono 字体命令名。
- **路由**:`router.tsx` root component 从 `AppLayout` 切到 `AppShell`;index 路由
  改为直接渲染 ChatView(HomeView 留待阶段 3 精修)。
- **清理**:删除死代码 `src/features/app/AppLayout.tsx` + `src/widgets/StatusBar.tsx`
  (旧 Topbar/BottomBar,M1.7 scaffold 字样彻底移除)。
- **主题**:`utils/theme.ts` 增加 jsdom 环境 matchMedia 防御。
- **测试**:更新 `MessageList.test.tsx`(session 状态行断言改为空态提示)、
  `app.smoke.test.tsx`(AppLayout → AppShell 断言 + 补 useLocation/useMatches mock)。
  全套 170/170 绿,生产 build 成功(CSS 37KB / JS 600KB)。

### 变更 — UI/UX 全面重建（阶段 1：设计系统地基）
- **`tokens.css` 深色优先重写**:`:root` 即深色主题(IDE 风,4 级背景层次
  `--bg-app/surface/elevated/input`),`[data-theme="light"]` 覆盖为浅色,
  `prefers-color-scheme` 媒体查询支持 system 模式。语义色(success/warning/danger/info)
  各含 fg/bg/border 三态。新增间距(9 档)、字号(9 档)、圆角、阴影、z-index、transition
  token。原 `--bg/--ink/--muted` 等旧 token 已移除。
- **新建 `base.css`**:全局 reset(box-sizing/margin/padding)、`body` 消费 token、
  滚动条(macOS 风细滚动条)、`::selection`、`:focus-visible` 全局环、
  `[data-tauri-drag-region]` 拖拽区、`prefers-reduced-motion` 无障碍。
- **新建 `typography.module.css`**:h1-h4 / body / caption / mono / label 排版原子类。
- **新建 `utils/theme.ts`**:主题切换基础设施(light/dark/system),localStorage 持久化,
  `subscribeTheme` 订阅,`initTheme()` 在 main.tsx 启动时 apply。
- **设计系统 primitive 全部用 CSS Modules 重写**:
  - `Button`:`data-variant` + `data-size` 驱动(primary/secondary/tertiary/danger/ghost
    × sm/md/lg),新增 `loading` 态(spinner)。废弃 `buttonStyle()` 工具。
  - 新增:`Icon`(lucide-react 封装)、`IconButton`、`Input`/`Textarea`/`Select`、
    `Badge`(6 variant + solid + dot)、`Card`(flat/outlined/elevated)、`EmptyState`、
    `Spinner`、`Tooltip`(纯 CSS)。
  - `Toast`/`ContextRing`/`KeyHint` 从 inline style 迁移到 CSS Modules。
- **`DesignSystemView` catalog 重写**:展示全部新 primitive(10 个 section),
  作为活体参考。`main.tsx` import tokens + base + 调用 `initTheme()`。
- **测试**:`Button.test.tsx` 断言改为 `data-variant`(CSS class 取代 inline style);
  删除 `buttonStyles.test.ts`(工具已废弃);`app.smoke.test.tsx` 同步更新 barrel/token 断言。
  全套 170/170 绿。

### 新增
- **跨平台打包脚本 `scripts/build.sh`**:自动检测 OS(macOS/Linux/Windows),
  输出对应原生包(macOS→app+dmg / Linux→deb+appimage / Windows→msi)。
  支持 `--universal`(macOS arm64+x86_64 合一)、`--fast`(release-fast profile)、
  `--bundles=LIST` 覆盖、`--dry-run` 预览。配套 npm scripts:`build:native` /
  `build:universal` / `build:fast`。
- **CI workflow `.github/workflows/release.yml`(备用)**:`push tag v*` 触发,
  三平台并行构建(macos-14/macos-13/ubuntu-22.04/windows-latest),自动上传
  artifacts 到 workflow run + tag release。日常 push 不触发。本地构建不依赖它。
- **`tauri.conf.json` 平台专属字段补全**:修正 `homepage` 指向 ZhuYe-Desktop 仓库;
  新增 `copyright`;`macOS.minimumSystemVersion = "11.0"`;`windows.webviewInstallMode =
  downloadBootstrapper`(用户无 WebView2 时自动下载);`linux.deb.depends` 对齐
  README 文档化的 webkit2gtk-4.1 / libayatana-appindicator3 / librsvg2 依赖。

### 新增
- **真实 agent 集成(阶段 1)**:`MinimalAgent` 不再用空 `ModelRegistry` +
  `EchoTool` stub。现在经 `zhuye_config::load_default()` 读 `~/.zhuye/config.toml`
  + 环境变量(`OPENAI_API_KEY` / `ANTHROPIC_API_KEY` / `OLLAMA_HOST` /
  `ZHUYE_PROVIDER` / `ZHUYE_MODEL`),`cfg.to_registry()` 构建真实 provider pool,
  注册 16 个 zhuye-tools 内置工具(Bash/Read/Write/Edit/Delete/Grep/Glob/
  NotebookEdit/EnterPlanMode/ExitPlanMode/EnterWorktree/ExitWorktree/WebFetch/
  WebSearch/ToolSearch/Echo)。
- **降级策略**:开发环境无 API key 时 fallback 到空 registry + EchoTool + warn,
  `pnpm tauri dev` 永远能起;新增 `zhuye_agent_status` 命令暴露
  `{ready, has_model, model, workspace, degraded_reason}` 供前端显示状态徽标。
- **12 个 Op 命令实装(阶段 2)**:`zhuye_compact` / `zhuye_rewind` /
  `zhuye_shutdown` / `zhuye_tool_approval` / `zhuye_hook_approval` /
  `zhuye_plan_approval` / `zhuye_enter_plan_mode` / `zhuye_exit_plan_mode` /
  `zhuye_set_effort` / `zhuye_set_permission_mode` / `zhuye_cycle_permission_mode` /
  `zhuye_ask_user_question_response` / `zhuye_ask_user_input_response` 不再是
  空 `Ok(())`,改为构造对应 `Op` 经 `MinimalAgent::submit_op` 真正驱动 AgentThread。
- **新增命令**:`zhuye_agent_status` / `zhuye_get_config` / `zhuye_save_config` /
  `zhuye_list_tools`(诊断 + 配置持久化 + 工具列表)。
- **Zustand agent store(阶段 3a)**:`src/stores/agentStore.ts` 单 store + 单次事件订阅,
  修复 M1.x 各组件持独立 turns 副本的结构 bug;`Turn` 模型从 `{user,reply,done}`
  升级为 `{id,items,status}`,`TurnItem` 覆盖完整 33 种 `EventMsg`(user_text /
  assistant_text / thinking / tool_call / tool_output / error / compacted)。
- **富文本 Chat 渲染(阶段 3b)**:`MessageList` 按 `turn.items[]` 渲染多行;工具调用
  可折叠(参数 + 输出 + 状态徽标)、thinking 可折叠、错误红框、compacted 提示。
- **真 modals(阶段 3c)**:`ModalStack` 从 store 的 pending 队列渲染 ApprovalModal /
  QuestionModal / AskUserModal / PlanReadyModal,提交调 store action。
- **MCP / LSP 运行时接入(阶段 3d)**:vendor `zhuye-mcp` + `zhuye-lsp` crate;
  `src-tauri/src/mcp.rs` 经 `McpConnectionManager` / `LspConnectionManager` 启动
  `[mcp_servers.*]` / `[lsp_servers.*]` 配置的 server,MCP 工具 `register_if_absent`
  到 ToolRegistry,LSP 单例 `LspTool`;lifecycle event 经 session broadcast 推前端。
- **Settings 真持久化(阶段 4)**:SettingsView 经 `zhuye_get_config` /
  `zhuye_save_config` 读写 `~/.zhuye/config.toml`;结构化 API key / provider /
  model 编辑 + 高级 raw TOML 编辑器(MCP/LSP/sanitize);ModelsView 从真实
  `agent_status` 读当前 model。
- **STUB view 真实化(阶段 5)**:Skills/Notifications/Collaboration 接 store 真实数据;
  Workspaces 从 sessions 聚合;Prompts/Files/Git/Terminal 改为"发送到对话"快捷面板;
  About/Update 用真实 `ping` + `agent_status`。
- **Docs**: `docs/codebase-map.md` — 任务导向导航。
- **Docs**: `docs/protocol-bridge.md` — Tauri ↔ zhuye-protocol 信封规范。

### 变更
- `ReviewDecision` TS 类型对齐 Rust `#[serde(rename_all = "snake_case")]`:
  从 `'approve'|'deny'|'abort'` 改为 `'approve'|'approve_for_session'|{deny:{reason}}`。
- `zhuye_*` Op 命令返回类型从 `void` 改为 `string`(submission id,供 pairing)。
- `services/agent.ts` 改为 `stores/agentStore.ts` 的兼容 re-export 层。

### 移除
- `src/App.tsx`(死代码入口,真根是 `main.tsx` → `router.tsx`)。
- `commands/mod.rs::all_commands()`(dead code)。
- 所有 view 的硬编码 `STUB_*` 数组 + phantom `invoke()`(Files/Git/Terminal/About/Update
  曾 invoke 不存在的命令,违反 AGENTS.md 规则 5)。

### 修复
- 修复 `useAgent()` 各组件持独立 turns 副本的结构 bug(改用 Zustand 单 store)。
- 修复 `handle_event` 只处理 4/33 事件类型、丢弃工具调用/思考/审批/错误的问题。
- 修复 Files/Git/Terminal/About/Update 调用不存在的后端命令的问题。

### 安全
- 工具输出经 `Sanitizer::with_defaults()`(10 个默认密钥脱敏 pattern)。

---

## 0.1.0 — 2026-07-07（初始 MVP）

> 版本号历史线：0.1.0 时间在先（2026-07），此后版本号**重启**为 0.0.x 线（2026-11 起）——上方 0.0.x 各节的时间顺序在 0.1.0 之后。

首个可对外发布的里程碑。应用可启动，三栏布局正常渲染，会话列表可用，Tauri 命令桥往返打通。

### 新增
- **M1.1 脚手架** (commit `2c73335`): Tauri 2 + React 19 + Vite + TS 工作区；`zhuye-desktop` 二进制名；5 个图标；capabilities。
- **M1.2 协议桥** (M1.2): 14 个 Tauri 命令 + 1 个推送事件（`zhuye_event`）；`forward_agent_events` 循环；4/4 E2E 测试。
- **M1.3 三栏布局** (M1.3): 左侧栏 + 聊天 + 右侧面板 + 底部状态栏；会话列表占位。
- **M1.4 聊天渲染** (M1.4): `MessageList`、`MessageRow`、`Composer` —— 流式 / Markdown / 工具行的占位实现。
- **M1.5 Composer + Slash 弹层** (M1.5): `/` 弹层、`slashCommands.ts` 目录。
- **M1.6 Modal 套件** (M1.6): `ModalShell` + `index.tsx`，覆盖 approval / question / plan / ask_user。
- **M1.7 状态栏 + 设置** (M1.7): 顶部 + 底部栏；`SettingsView` 骨架，含 Display/Editor/Provider 区块。
- **M1.8 打磨** (M1.8): macOS overlay 标题栏（`titleBarStyle: "Overlay"`）、`macOSPrivateApi: true`、USER_GUIDE。
- **M2.x 真实后端** (commit `65bff4b`): `MinimalAgent` 换成真实 `zhuye_core::AgentThread`（M2.x = stub 模型 + `EchoTool`；无网络依赖）。会话事件经 `tokio::sync::broadcast` 广播（fan-out）。
- **4 项产品联动**: `tray.rs`、`menu.rs`、`shortcut.rs`、`dock.rs`（macOS 关闭到托盘）。
- **路由** (commit `29044a4`): TanStack Router v1 + TanStack Query v5。
- **B1..B6 功能切片** (commits `d7ddb03`, `1dee7c1`, `3a85fce`, `76d7717`): Home / Threads / Models / Settings / Files / Git / Skills / Workspaces / Plan / Prompts / Notifications / Terminal 视图全部渲染。
- **测试** (commit `2ed587c`): Vitest 配置 + 初始测试（`SettingsView`、`MessageList`、`ThreadsView`、`useSessions`、`agent`）。

### 说明
- M2.x 后端有意保持 **stub**（单个 `EchoTool`、空 `ModelRegistry`）。网络 LLM 客户端和其余 21 个内置工具在 M3.x 落地。
- `zhuye_delete_session` 返回 `delete not implemented in M1; use archive in M2.4`，以防误删数据。
- 所有事件在线上使用 `snake_case` 判别符（`#[serde(tag = "type", rename_all = "snake_case")]`）；Rust 的 `PascalCase` 结构体 variant 是内部细节。

---

## 版本策略

- **Major**: 协议级破坏性变更（`Op` / `EventMsg` 形状变更）。
- **Minor**: 新功能切片、新 Tauri 命令、新事件 variant（始终**增量**）。
- **Patch**: bug 修复、文档更新、内部重构。

GUI 跟随烛夜 agent 引擎（`zhuye-agent` submodule）的主版本节奏；minor 版本可独立发布（协议是增量稳定的）。

> 时间线注记：0.1.0（2026-07）为版本号重启前的历史线，时间顺序在 0.0.x 各节之前；当前活跃线为 0.0.x。
- 工具×模式×阻塞交互组合穷举审计（上游 `9aa360fa`）八修 + 桌面边界补齐：
  ExitPlanMode 在非 Plan 模式乱调不再派发审批（此前批准后会静默翻转权限
  模式——Prompt 降级为 AcceptEdits）；max_iterations 最后一轮保留
  ExitPlanMode（plan 不再因迭代耗尽而无法提交）；结构化问答补 900s 死线
  （headless 强开审批时不再无限挂起）；GUI 主线程与侧通道补齐
  PlanModeGate/InheritedPlanGate（此前桌面 Plan 只读边界只有审批层软
  约束，bash 写命令可被策略自动放行）；子代理与 headless resume 路径
  对齐注册 gate；`--full-auto` 与 `--plan-mode` 互斥；Plan 调研白名单
  补 web 检索等纯读工具。
