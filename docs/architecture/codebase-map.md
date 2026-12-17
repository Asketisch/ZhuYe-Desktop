# 代码库地图（任务导向）

<p align="center">
  <b>中文</b> · <a href="codebase-map.en.md">English</a>
</p>

烛夜 ZhuYe 桌面端的任务导向导航。使用方式：**「需要 X，编辑 Y」**。

相关文档：

- 安装与快速开始：[`README.md`](../../README.md)
- 系统架构：[`architecture.md`](architecture.md)
- 协议信封与无头通道：[`protocol-bridge.md`](protocol-bridge.md)
- 能力覆盖矩阵：[`capabilities.md`](capabilities.md)
- 变更日志：[`../development/changelog.md`](../development/changelog.md)
- Agent 契约：[`AGENTS.md`](../../AGENTS.md)

---

## 变更流向

对于桌面端端到端能力开发，按以下顺序遵循依赖方向：

1. 上游引擎 / 协议类型：`zhuye-agent/crates/protocol/protocol/src/{event.rs,event_msg/mod.rs,op.rs,item.rs,submission.rs}` 或 `zhuye-*` 核心 crate（在 ZhuYe 上游仓库修改后升级 submodule，见 [../development/submodule-sync.md](../development/submodule-sync.md)）
2. 跨运行时 UI 无关领域逻辑与宿主机服务：`crates/desktop-host/src/domain/<domain>.rs` → `crates/desktop-host/src/services/<domain>`（+ `crates/desktop-host/src/state/`）
3. 无头桥接测试面（如向 CLI/网关全链路暴露）：`crates/desktop-host/examples/desktop_ipc_bridge/`
4. 嵌入式浏览器与远程扩展协议与 Sidecar：`crates/browser-ipc/`、`crates/browser-host/`、`crates/remote-ipc/`、`crates/remote-host/` 与 `crates/desktop-host/assets/plugins/remote-connect/`（独立包托管于 `Asketisch/ZhuYe-Plugins`）
5. 纯 Rust GPUI 状态与事件归约：`crates/gpui/src/stores/{agent_store,agent_effects,reducer,background_sessions}.rs` + `crates/gpui/src/app/runtime.rs`
6. 纯 Rust GPUI 原生视图与控件：`crates/gpui/src/ui/<domain>/` 与 `crates/gpui/src/widgets/`

---

## 需要 X，编辑 Y

| 需求 | 主要文件 |
|---|---|
| 新增主导航目标 / 视图页面 | `crates/gpui/src/ui/nav.rs`、`crates/gpui/src/ui/mod.rs`（`HarnessAppShell`）、`crates/gpui/src/ui/<domain>/` |
| 新增或修改宿主服务接口（35 域） | `crates/desktop-host/src/services/mod.rs`、`crates/desktop-host/src/services/<domain>.rs`（或其子模块目录） |
| 在 UI 中新增/修改 `EventMsg` 处理（76 变体） | `crates/gpui/src/stores/reducer.rs`、`crates/gpui/src/stores/contract_tests.rs`、`tests/contracts/events.json` |
| 修改输入框（Composer）与 `/`/`@`/`!` 弹层 | `crates/gpui/src/ui/input/`（`composer.rs`、`submit/slash_popup.rs`、`pickers/picker_popups.rs`、`pickers/prompt_picker_popup.rs` 等） |
| 修改聊天渲染 / 思考 / 工具分组 / Diff / 交付物摘要 | `crates/gpui/src/ui/conversation/`（含 `activity/mod.rs`、`messages/turn_changes.rs`）、`crates/gpui/src/widgets/markdown/` |
| 更改工作台壳层（标题栏 / 侧栏 / BottomDock / Inspector / 上下文 3D 沙盘） | `crates/gpui/src/ui/mod.rs`、`crates/gpui/src/ui/harness/`（含 `inspector.rs`、`inspector_ctx*.rs`、`leaderboards*.rs`、`todo_capsule*.rs`） |
| 更改审批 / 问题 / MCP 询问 / 参数修订再授权 / 计划审批条 | `crates/gpui/src/ui/input/popovers.rs`、`crates/gpui/src/ui/conversation/{takeovers,takeover_question,takeover_elicitation}.rs` |
| 更改会话列表（侧栏 / 置顶 / 工作区折叠 / 导入弹窗） | `crates/gpui/src/ui/harness/{sidebar*,import_dialog*}.rs`、`crates/desktop-host/src/services/sessions/` |
| 更改实例级工作区与桌面偏好协调 | `crates/desktop-host/src/workspace/`（`mod.rs`、`history.rs`、`desktop_prefs.rs`）、`crates/desktop-host/src/services/workspaces/` |
| 更改设置持久化、模型组配置与路由策略 / 熔断控制 | `crates/gpui/src/ui/settings/`（含 `groups/`、`routing/`、`prompts_preview/`、`model_dialog/`、`sections/`）、`crates/gpui/src/stores/preferences.rs`、`crates/desktop-host/src/services/{config,models,auth}/` |
| 更改 coding plan / 额度 failover 与 `smart-switch` | `crates/desktop-host/src/state/quota/`、`crates/desktop-host/src/state/reload.rs`、`crates/gpui/src/ui/knowledge/models_prompts/models_page.rs` |
| 更改会话级装配（M4 / 脱敏 / coordinator）或配置热重载口径 | `crates/desktop-host/src/state/{session_deps,thread_factory,reload}.rs`（装配逻辑单源在 `zhuye-agent/crates/runtime/session/`） |
| 更改 23 项内置插件、`PluginProfile` 预设、`PluginUiHints` 与候选技能审核 | `crates/desktop-host/src/services/plugins/{bundled,bundled_catalog,ui_hints}.rs`、`crates/gpui/src/ui/knowledge/{plugin_profile_card,marketplace_candidates,marketplace_ops}.rs`、`crates/gpui/src/ui/telemetry/trace_page.rs` |
| 官方 Release 插件下载、端侧 GGUF 模型、`code-search` 与镜像加速 | `crates/desktop-host/src/domain/download_mirrors.rs`、`crates/desktop-host/src/services/{download,skills_accel}.rs`、`crates/desktop-host/src/services/plugins/{upstream_catalog,release_catalog,release_installer,model_downloader,code_search,marketplace_ops}.rs`、`crates/gpui/src/ui/knowledge/{release_plugins_card,distill_model_box,code_search_card,marketplace_tab,marketplace_release_ops,plugin_config_form}.rs` |
| 更改受控浏览器、CEF OSR Sidecar 与 Playwright CLI 协同 | `crates/browser-ipc/`、`crates/browser-host/`、`crates/desktop-host/src/domain/browser/`、`crates/desktop-host/src/browser_backend/`、`crates/desktop-host/src/services/browser.rs`、`crates/gpui/src/stores/browser_store.rs`、`crates/gpui/src/widgets/browser/`、`crates/gpui/src/ui/workbench/browser_panel*.rs`、`crates/gpui/src/ui/knowledge/{browser_runtime_card,playwright_cli_card}.rs` |
| 更改 MCP / LSP 接入、插件 MCP 运行时、PKCE OAuth 或外部工具注册 | `crates/desktop-host/src/{mcp,mcp_tools,lsp_runtime}.rs`、`crates/desktop-host/src/state/plugins/mount.rs`、`crates/desktop-host/src/services/{mcp,mcp_oauth}.rs`、`crates/gpui/src/ui/knowledge/{mcp_page,mcp_oauth_ui}.rs` |
| 更改 `/btw` 旁白侧通道与 `Arena` 多模型盲测对比 | `crates/gpui/src/ui/connect/{side_channel_panel,arena_panel}.rs`、`crates/desktop-host/src/services/plugins/ui_hints.rs` |
| 更改后台记忆整理 | `crates/desktop-host/src/state/construct/memory_consolidation.rs` |
| 更改运行时内置扩展工具接线（`memory` / `preference` / `cron` / `queue`） | `crates/desktop-host/src/state/construct/exec_tools.rs`（逻辑单源在 `zhuye-agent/crates/runtime/session/`，不复制）、`crates/gpui/src/ui/knowledge/memory/memory_preferences.rs` |
| 更改偏好审批（接受 / 拒绝 / 忘记） | `crates/desktop-host/src/services/preference.rs`、`crates/gpui/src/ui/knowledge/memory/{memory_preferences,memory_page}.rs` |
| 更改 OS 沙箱开关、出站域名白名单与 `.git` 写保护 | `crates/desktop-host/src/domain/sandbox.rs`、`crates/desktop-host/src/state/governance/{sandbox,sandbox_writable}.rs`、`crates/desktop-host/src/state/submit.rs`、`crates/desktop-host/src/services/connect/sandbox.rs`、`crates/gpui/src/ui/connect/sandbox_page.rs` |
| 更改 SSH 远程接入、Tailscale 局域组网与 `remote-connect` 可选扩展 | `crates/remote-ipc/`、`crates/remote-host/`、`crates/desktop-host/assets/plugins/remote-connect/`、`crates/desktop-host/src/remote_ext/`、`crates/desktop-host/src/services/{plugins/remote_connect,connect/remote,connect/tailscale_mesh}.rs`、`crates/gpui/src/ui/knowledge/extensions/remote_connect_card.rs`、`crates/gpui/src/ui/connect/{remote_page,remote_ssh,remote_daemon,remote_tailscale_mesh,remote_tailscale_peer}.rs`、`crates/gpui/src/ui/harness/dialogs/{ssh_workspace*,tailscale_workspace*}.rs` |
| 增删命令面板条目 | `crates/gpui/src/ui/harness/{palette,palette_catalog}.rs` |
| 改动任务板 / Subagents / Automation / Pipeline / Goals | `crates/gpui/src/ui/orchestration/`、`crates/desktop-host/src/services/orchestration/` |
| 更改主题 / 设计令牌 | `crates/gpui/src/theme/{mod,tokens,ctx_palette}.rs`、`crates/gpui/src/ui/primitives.rs` |
| 添加托盘 / 菜单 / 热键 / Dock 角标 / 自更新检查 | `crates/gpui/src/os/`、`assets/`、`crates/desktop-host/src/services/maintenance.rs` |
| 改动原生控件（终端 / Browser / CodeDiff / 徽章） | `crates/gpui/src/widgets/{terminal,browser,code_diff,emblem,markdown}/` |
| 更新双语文案（90 命名空间、3,254 条） | `crates/gpui/locales/strings.json`、`crates/gpui/src/i18n/` |
| 新增核心 crate 引用 | 根 `Cargo.toml` `[workspace.dependencies]`（同步 `zhuye-agent/Cargo.toml` 继承键） |
| **加纯 Rust 前端无头行为与性能测试** | `crates/gpui/src/ui/tests.rs`、各模块 `*_tests.rs`、`crates/gpui/src/stores/contract_tests.rs`、`crates/gpui/src/perf_tests.rs` |
| **加宿主机或无头全链路集成测试** | `crates/desktop-host/tests/perf_budgets.rs`、`crates/desktop-host/examples/desktop_ipc_bridge/`、`tests/live/desktop_e2e_scenarios/` |
| **改发布门禁** | `tests/run_all.sh` + `tests/lib.sh` + `tests/{static,frontend,backend,artifact,e2e,live,e2e_gateway}/run.sh` + `tests/static/{analyze.mjs,doc-hygiene.mjs,baseline.json}` |
| **改覆盖口径** | `tests/COVERAGE.md`、`tests/RUNTIME_COVERAGE.md` |

---

## 常用开发与门禁命令

```bash
cargo run -p gpui --bin zhuye-desktop            # 启动纯 Rust GPUI 桌面端
cargo check --workspace --all-targets            # 全工作区类型与借用检查
cargo test -p desktop-host                       # 领域层 + 宿主机测试
cargo test -p gpui --features test-support       # GPUI 前端无头 + 帧预算测试
bash scripts/build.sh                            # 原生打包（.app/.dmg / .deb / -setup.exe）
bash tests/run_all.sh static frontend backend    # 发布门禁（L1–L3）
bash tests/e2e_gateway/run.sh                    # 无头 36 场景离线全链路网关门禁
```
