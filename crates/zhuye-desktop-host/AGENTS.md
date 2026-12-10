# crates/zhuye-desktop-host/ —— 纯 Rust 桌面宿主运行时与服务层

> **何时读我**：改动桌面宿主状态（`MinimalAgent` / 重绑 / 热重载 / 浏览器会话）或 UI 无关宿主服务（`services/`）前读我；状态内部约定细则见 [src/state/AGENTS.md](src/state/AGENTS.md)。

## 层定位

本 crate（`zhuye-desktop-host`）承载烛夜桌面端与 GUI 框架完全解耦的宿主协调层与纯 Rust 领域服务，直接为纯 Rust 原生前端 [`zhuye-gpui`](../zhuye-gpui/AGENTS.md) 与无头全链路桥接器 `examples/desktop_ipc_bridge/` 提供服务，遵循「领域下沉 `domain/` / `zhuye-*`、宿主适配不依赖 GUI 框架」红线。

## 子区速览

| 子区 | 一句话职责 | 进它读哪篇 |
|---|---|---|
| `src/domain/` | UI 无关纯领域核心（`codec` / `download_mirrors` / `browser` / `media` / `pipeline` / `traces` / `stats` / `tailscale` / `discussion` / `sandbox` / `session_import` / `session_title` / `worktree` / `git_branch` / `leaderboards` / `prompt_env` / `recall_hook` / `config_health` / `activity`） | [src/domain/AGENTS.md](src/domain/AGENTS.md) |
| `src/error.rs` | `HostError` / `HostResult<T>` 统一宿主错误包装及上游 `From` 转换 | — |
| `src/runtime.rs` | `HostPlatformSink` trait（事件广播、零 Base64/IOSurface 浏览器帧推流 `emit_browser_frame_v2`、多标签工作台快照 `emit_browser_state`、异步任务调度） | — |
| `src/session_replay.rs` | `pub(crate)` 全树按时间序会话 JSONL 回放与 preload 构造（与 `sessions_base` 同源，经 `services::sessions::{replay_session_at, sessions_base_dir}` 对外暴露） | — |
| `src/state/` | `MinimalAgent` 宿主 facade：安装、提交、换绑、后台线程表、热重载、插件/MCP/远程接入 | [src/state/AGENTS.md](src/state/AGENTS.md) |
| `src/services/` | 纯 Rust 宿主服务：`health` / `download`（共享 HTTP Range `.part` 断点续传、SHA-256 校验、镜像故障转移抓取与防 Zip-Slip/越界软链 `.tar.*`/`.zip` 解压）/ `auth`（浏览器网页登录授权 `catalog` / `pkce` / `loopback` / `commit` / `flows::{zhipu, zhipu_api, stepfun, minimax, mimo, mimo_session, cursor, openai_oauth, copilot, openrouter}` 与多账号凭据池管理）/ `leaderboards`（`gh-proxy.com` 优先 + GitHub 原始回退 + `~/.zhuye/cache/leaderboards/` 6h TTL 缓存；解析与快照拼装下沉 `domain::leaderboards`）/ `agent`（含 `kill_background_task` 终止后台进程、`set_approval_policy` 固定每会话审批策略，以及 `turn_prep::prepare_and_submit_turn` 单次预备提交流水线，前置 `FullAccess` 网络放行与固定策略写入于会话绑定之前防二次热重绑丢失 Goal 状态）/ `effort` / `permissions`（含规则 `resource_glob` 读写暴露）/ `prompts`（目录查询与未建会话切模权威规格对齐、内置与自定义分层完整正文预览 `preview_prompt_profile`、统一方案名格式化 `format_profile_display_label`/`resolve_profile_display_label` 与未绑定线程选择同步 `sync_unbound_prompt_selection`） / `memory`（含 `list_memory_stats` 记忆条目溯源/命中次数统计）/ `preference`（偏好审批门 accept / reject / forget）/ `runtime_status`（含 `list_ast_languages` 暴露 `zhuye-ast/lang-all` 24 种语言网格）/ `workspaces`（含 `clear_workspace` 无归属模式切换与 `register_imported_workspaces` 历史导入工作区登记/取消隐藏）/ `browser`（统一封装受控浏览器启动/attach、导航、设备模拟与输入分发） / `config` / `export`（复用 `persistence::write_atomic_with_policy` + `SymlinkPolicy::ReplaceLink`） / `sessions`（`bind_session_with_records` 单次读盘复用到前端，`list` + `titles` 复用 `domain::session_title::TitleScanState` O(1) 行流式扫描并在无 `user` 文本时回退助手/压缩摘要，经 `sidecar` 复用 `SymlinkPolicy::RejectLink`，含 `import` 外部会话发现、预览与 `SymlinkPolicy::ReplaceLink` 落盘，并再导出 `replay_session_at` / `sessions_base_dir`）/ `models`（含 `presets` / `presets_families_data` / `presets_resolve` 聚合 18 组品牌家族含 `github-copilot` 与 `cursor`、`auth_probe` & `auth_probe_special` 动态 OAuth/`secret://`/MiniMax Mavis/Cursor Connect 模型拉取（含 `tos_sensitive` 合规标识）与连通性/配额探测、`list_circuit_breakers` / `reset_circuit_breaker` 熔断诊断与复位、`catalog_store` 侧车同步与 `editor` / `editor_presets` 纯领域供应商/变体联动/模型/路由策略（含 `strategy`/`intent_routing`/`tos_avoid`）编辑变更） / `files` / `search` / `git` / `pty` / `shell` / `lsp` / `mcp`（合并用户与插件自带 `plugin_runtime_context.mcp` 服务/资源/Prompt 查询） / `mcp_oauth`（RFC 9728 / RFC 8414 OAuth 2.1 + PKCE S256 回环授权登录与令牌 encrypted store 管理） / `plugins`（`mod` + `upstream_catalog` + `bundled` + `bundled_catalog` + `ui_hints` + `release_catalog` + `release_installer` + `model_downloader` + `marketplace_ops`：直接嵌入解析 `zhuye-agent/plugins/catalog.toml` + `plugin.toml` 作为 SSOT，覆盖 20 项内置插件门控含 `[plugins.config]`/`user_config` 校验、`PluginUiHints` 插槽、`list_session_spills`、`/btw` 与 `Arena`，官方 Release 5 款二进制插件多路加速下载、独立热修 `release_tag`/`*.sha256` 兼容与 `@inline` 卸载修复、进程级 `plugin_disk_lock` 并发写盘保护、`LFM2.5-350M-GGUF` 端侧模型下载绑定、`.tar.gz`/`.tgz`/`.zip`/目录导入以及 Marketplace 增删/刷新/GitHub Topic 发现） / `skills` + `skills_accel`（GitHub / `skills.sh` 镜像加速下载、供应链扫描与 `.zhuye/skills-candidates/` 候选列表/晋升/拒绝审批流） / `notes` / `preview` / `maintenance` / `agents` / `orchestration` / `connect`（含 `sandbox` 子模块暴露 `[sandbox].protect_git`、`[sandbox].network_allowlist`/`strict_network`、`untrusted_gate_enforced` / `untrusted_gate_status` 与 `set_sandbox_protect_git` / `set_sandbox_network_policy`） / `telemetry` | — |
| `examples/desktop_ipc_bridge/` | 无头 JSONL 全链路桥接二进制，驱动 `services/` 与 `AgentThread` 供 `tests/e2e_gateway/` 与 `tests/live/` 验证 | — |
| `tests/perf_budgets.rs` | 500 会话索引与 5k 记录回放性能预算集成测试 | — |
| `src/workspace/` | 实例级工作区与桌面偏好协调模块（`mod` / `history` / `desktop_prefs`）：按 `MinimalAgent` 实例持有的 `HostWorkspace` 收拢工作区选择态、`WorkspaceSelection::Unassigned`、附加目录、`workspaces.json` 历史与 `desktop.json` 偏好（`active_agent` / `agents_md_max_bytes` / `menu_locale`），隔离实例按独立 `TempDir` 隔离，消除进程级全局锁 | — |
| 顶层支撑模块 | 全部收窄为 `pub(crate)`：`browser_backend`（`actuator`/`actuator_diag`/`actuator_events`/`actuator_tabs`/`cdp_diagnostics`/`cdp_route`/`driver`/`driver_debug`/`driver_emulation`/`cef_engine`/`external_engine`/`cef_download`/`cef_installer`/`cef_archive`/`playwright_cli_installer`/`agent_tools*`/`agent_tools_playwright`/`page*`，经 `services::browser` 与 13 项原生 `browser_*` 工具对外）、`persistence`（统一 `SymlinkPolicy::{FollowTarget, ReplaceLink, RejectLink}` 原子写实现，仅在根导出 `write_atomic`）、`session_replay`（经 `services::sessions` 导出）、`hook_store`、`lsp_runtime`、`mcp`（elicitation TTL 与注册表对账的测试拆在 `src/mcp/elicitation_tests.rs`）、`mcp_tools`、`media_backend`、`memory_store`、`shell_env`（仅在根导出 `fix_process_path`，含 Playwright CLI 托管/全局 bin PATH 预注）、`shell_sessions`、`status_server` | — |

## 层内边界与契约

- 禁止引入任何 `gpui` / GUI 框架依赖（及已退役的 `tauri`）；向 UI 推流、派发浏览器帧或异步任务时一律经 `HostPlatformSink` 抽象完成。
- 会话级装配（`M4Deps` / 脱敏器 / coordinator）消费上游 `zhuye-session` 单一事实源（入口 `src/state/session_deps.rs`），不在本 crate 复制；不依赖库门面 `zhuye`，与 headless 的装配差异登记在 [src/state/AGENTS.md](src/state/AGENTS.md)。
- exec 专属工具（`memory` / `preference` / `cron` / goal-queue 的 `queue` / `goal`）定义在 `zhuye-exec`，本 crate 依赖该 crate 并经 `src/state/exec_tools.rs` 按其 headless 注册口径接线，不复制工具逻辑；`preference` 的 accept / reject / forget 审批门走 `services::preference`（与 CLI 同一份 `preferences.json`，跨进程锁共享）。
- 外部来源工具（MCP / LSP / 会话笔记）一律经上游带权限 floor 与定义扫描的注册入口（`register_if_absent_with_floor` / `register_runtime_tool`）进注册表，不走只打来源标签的 `register_with_source`；MCP 工具来源必须是 `ToolSource::Mcp`（tool-defer 目录、`deferred_call` 展开与外部来源标注按它识别）。
- MCP 工具注册只发生在 lifecycle 转发器的串行循环（`mcp.rs::McpToolsSync::reconcile`，`Started` / `ToolsChanged` 均按 manager 最新快照对账且先于事件发出）；启动任务（`start_one_server`）只负责启动。
- MCP 引导以 exec `bootstrap_m6` 为对照：elicitation 请求带 TTL 兜底（`McpLifecycleDeps::elicitation_ttl`），等待表与线程 `approval_context.mcp_elicitations` 必须是同一张（`src/mcp/elicitation_tests.rs` 锁定经真实线程提交环路的回执路由）。
- 所有自有生产文件与测试子模块严格控制在 ≤ 500 行内（如 `services/sessions/` 按 `bind` / `list` / `crud` / `titles` / `search` / `name` / `sidecar` / `title_commit` 拆模块）。
- 与 `zhuye-gpui` 直连约定：`zhuye-gpui::app::HostRuntime` 持有 `MinimalAgent` 并将其内部的 `tokio` 运行时、`latest_browser_jpeg` 与 `browser_frame_seq` 封装为私有字段（只通过 `spawn` / `spawn_agent` / `tokio_handle` / `browser_frame_if_newer` 与测试用 `block_on` 暴露）；`MinimalAgent.inner`、`MinimalAgentInner` 以及 `state::*` 全部内部子模块严格保持 `pub(crate)`，UI 与无头桥接通过 `MinimalAgent` 公开 facade（含 `spawn_side_channel_forwarder`、`test-support` 特性 `ensure_isolated_zhuye_home_for_test`）及 `services/*` 交互。

## 深入阅读

- [src/state/AGENTS.md](src/state/AGENTS.md) — `MinimalAgent` 与线程生命周期不变量
- [../zhuye-gpui/AGENTS.md](../zhuye-gpui/AGENTS.md) — 纯 Rust GPUI 原生前端
- [../../AGENTS.md](../../AGENTS.md) — 根导航与开发流程检查表
