# crates/zhuye-desktop-host/ —— 纯 Rust 桌面宿主运行时与服务层

> **何时读我**：改动桌面宿主状态（`MinimalAgent` / 重绑 / 热重载 / 浏览器会话）或 UI 无关宿主服务（`services/`）前读我；状态内部约定细则见 [src/state/AGENTS.md](src/state/AGENTS.md)。

## 层定位

本 crate（`zhuye-desktop-host`）承载烛夜桌面端与 GUI 框架完全解耦的宿主协调层与纯 Rust 领域服务，直接为纯 Rust 原生前端 [`zhuye-gpui`](../zhuye-gpui/AGENTS.md) 与无头全链路桥接器 `examples/desktop_ipc_bridge/` 提供服务，遵循「领域下沉 `domain/` / `zhuye-*`、宿主适配不依赖 GUI 框架」红线。

## 子区速览

| 子区 | 一句话职责 | 进它读哪篇 |
|---|---|---|
| `src/domain/` | UI 无关纯领域核心（`codec` / `media` / `pipeline` / `traces` / `stats` / `tailscale` / `discussion` / `sandbox` / `session_import` / `session_title` / `worktree` / `git_branch` / `leaderboards` / `prompt_env` / `recall_hook` / `config_health` / `activity`） | [src/domain/AGENTS.md](src/domain/AGENTS.md) |
| `src/error.rs` | `HostError` / `HostResult<T>` 统一宿主错误包装及上游 `From` 转换 | — |
| `src/runtime.rs` | `HostPlatformSink` trait（事件广播、浏览器帧分发、异步任务调度） | — |
| `src/session_replay.rs` | 全树按时间序会话 JSONL 回放、导出与 preload 构造（与 `sessions_base` 同源） | — |
| `src/state/` | `MinimalAgent` 宿主 facade：安装、提交、换绑、后台线程表、热重载、插件/MCP/远程接入 | [src/state/AGENTS.md](src/state/AGENTS.md) |
| `src/services/` | 纯 Rust 宿主服务：`health` / `leaderboards`（`gh-proxy.com` 优先 + GitHub 原始回退 + `~/.zhuye/cache/leaderboards/` 6h TTL 缓存；解析与快照拼装下沉 `domain::leaderboards`）/ `agent`（含 `kill_background_task` 终止后台进程）/ `effort` / `permissions` / `prompts` / `memory` / `preference`（偏好审批门 accept / reject / forget）/ `runtime_status` / `workspaces`（含 `clear_workspace` 无归属模式切换与 `register_imported_workspaces` 历史导入工作区登记/取消隐藏）/ `config` / `export` / `sessions`（`bind_session_with_records` 单次读盘复用到前端，`list` + `titles` 复用 `domain::session_title::TitleScanState` O(1) 行流式扫描并在无 `user` 文本时回退助手/压缩摘要，含 `import` 外部会话发现、预览与落盘）/ `models`（含 `presets` 预设目录与 `catalog_store` 侧车同步） / `files` / `search` / `git` / `pty` / `shell` / `lsp` / `mcp` / `plugins`（`mod` + `bundled` 内置 9 门控含 `background-watch` 与 `[plugins.config]`/`user_config` 校验保存） / `skills` / `notes` / `preview` / `maintenance` / `agents` / `orchestration` / `connect` / `telemetry` | — |
| `examples/desktop_ipc_bridge/` | 无头 JSONL 全链路桥接二进制，驱动 `services/` 与 `AgentThread` 供 `tests/e2e_gateway/` 与 `tests/live/` 验证 | — |
| `tests/perf_budgets.rs` | 500 会话索引与 5k 记录回放性能预算集成测试 | — |
| 顶层支撑模块 | `agent_state`、`browser_backend`、`hook_store`、`lsp_runtime`、`mcp`（elicitation TTL 与注册表对账的测试拆在 `src/mcp/elicitation_tests.rs`）、`mcp_tools`、`media_backend`、`memory_store`、`persistence`、`shell_env`、`shell_sessions`、`status_server`、`workspace_state`（含 `WorkspaceSelection::Unassigned` 无归属工作区态与 `$HOME`/`$ZHUYE_HOME` 安全运行目录回退） | — |

## 层内边界与契约

- 禁止引入任何 `gpui` / GUI 框架依赖（及已退役的 `tauri`）；向 UI 推流、派发浏览器帧或异步任务时一律经 `HostPlatformSink` 抽象完成。
- 会话级装配（`M4Deps` / 脱敏器 / coordinator）消费上游 `zhuye-session` 单一事实源（入口 `src/state/session_deps.rs`），不在本 crate 复制；不依赖库门面 `zhuye`，与 headless 的装配差异登记在 [src/state/AGENTS.md](src/state/AGENTS.md)。
- exec 专属工具（`memory` / `preference` / `cron` / goal-queue 的 `queue` / `goal`）定义在 `zhuye-exec`，本 crate 依赖该 crate 并经 `src/state/exec_tools.rs` 按其 headless 注册口径接线，不复制工具逻辑；`preference` 的 accept / reject / forget 审批门走 `services::preference`（与 CLI 同一份 `preferences.json`，跨进程锁共享）。
- 外部来源工具（MCP / LSP / 会话笔记）一律经上游带权限 floor 与定义扫描的注册入口（`register_if_absent_with_floor` / `register_runtime_tool`）进注册表，不走只打来源标签的 `register_with_source`；MCP 工具来源必须是 `ToolSource::Mcp`（tool-defer 目录、`deferred_call` 展开与外部来源标注按它识别）。
- MCP 工具注册只发生在 lifecycle 转发器的串行循环（`mcp.rs::McpToolsSync::reconcile`，`Started` / `ToolsChanged` 均按 manager 最新快照对账且先于事件发出）；启动任务（`start_one_server`）只负责启动。
- MCP 引导以 exec `bootstrap_m6` 为对照：elicitation 请求带 TTL 兜底（`McpLifecycleDeps::elicitation_ttl`），等待表与线程 `approval_context.mcp_elicitations` 必须是同一张（`src/mcp/elicitation_tests.rs` 锁定经真实线程提交环路的回执路由）。
- 所有自有生产文件与测试子模块严格控制在 ≤ 500 行内（如 `services/sessions/` 按 `bind` / `list` / `crud` / `titles` / `search` / `name` / `sidecar` / `title_commit` 拆模块）。
- 与 `zhuye-gpui` 直连约定：`zhuye-gpui::app::HostRuntime` 持有 `MinimalAgent` 并在独立 Tokio 运行时驱动 `services/*`；`MinimalAgent.inner` 与 `MinimalAgentInner` 严格保持 `pub(crate)`，UI 与集成测试通过 `MinimalAgent` 公开 facade（及 `test-support` 特性测试接口）交互。

## 深入阅读

- [src/state/AGENTS.md](src/state/AGENTS.md) — `MinimalAgent` 与线程生命周期不变量
- [../zhuye-gpui/AGENTS.md](../zhuye-gpui/AGENTS.md) — 纯 Rust GPUI 原生前端
- [../../AGENTS.md](../../AGENTS.md) — 根导航与开发流程检查表
