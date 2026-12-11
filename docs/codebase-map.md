# 代码库地图（任务导向）

烛夜 ZhuYe 的权威导航。使用方式：**「需要 X，编辑 Y」**。

相关文档：

- 设置 / 构建 / 发布：[`README.md`](../README.md)
- 架构：[`architecture.md`](architecture.md)
- 协议信封：[`protocol-bridge.md`](protocol-bridge.md)
- 变更日志：[`changelog.md`](changelog.md)
- Agent 契约：[`AGENTS.md`](../AGENTS.md)

---

## 变更流向

对于桌面端端到端能力开发，按以下顺序遵循路径：

1. 上游引擎 / 协议类型：`zhuye-agent/crates/protocol/protocol/src/{event.rs,event_msg/mod.rs,op.rs,item.rs}` 或 `zhuye-*` 核心 crate（改 ZhuYe 仓库后升级 submodule）
2. 跨运行时 UI 无关领域逻辑与宿主机服务：`crates/zhuye-desktop-host/src/domain/<domain>.rs` → `crates/zhuye-desktop-host/src/services/<domain>`（+ `crates/zhuye-desktop-host/src/state/`）
3. 无头桥接测试面（如为 CLI/网关全链路暴露）：`crates/zhuye-desktop-host/examples/desktop_ipc_bridge/`
4. 纯 Rust GPUI 状态与事件归约：`crates/zhuye-gpui/src/stores/{agent,reducer,background_sessions}.rs` + `crates/zhuye-gpui/src/app/runtime.rs`
5. 纯 Rust GPUI 原生视图与控件：`crates/zhuye-gpui/src/ui/<domain>/` 与 `crates/zhuye-gpui/src/widgets/`

---

## 需要 X，编辑 Y

| 需求 | 主要文件 |
| --- | --- |
| 新增主导航目标 / 视图页面 | `crates/zhuye-gpui/src/ui/nav/`、`crates/zhuye-gpui/src/ui/harness/shell.rs`、`crates/zhuye-gpui/src/ui/<domain>/` |
| 新增或修改宿主服务接口 | `crates/zhuye-desktop-host/src/services/<domain>.rs`（及其子模块） |
| 在 UI 中新增/修改 `EventMsg` 处理 | `crates/zhuye-gpui/src/stores/reducer.rs`、`crates/zhuye-gpui/src/stores/contract_tests/`、`tests/contracts/events.json` |
| 修改输入框（Composer）与 `/`/`@`/`!` 弹层 | `crates/zhuye-gpui/src/ui/input/` |
| 修改聊天渲染 / 思考 / 工具分组 / Diff / 交付物摘要 | `crates/zhuye-gpui/src/ui/conversation/`（含 `turn_changes.rs`）、`crates/zhuye-gpui/src/widgets/markdown/` |
| 更改工作台壳层（标题栏 / 侧栏 / BottomDock / Inspector） | `crates/zhuye-gpui/src/ui/harness/`（含 `inspector.rs` 溢出工件读取） |
| 更改审批 / 问题 / 参数修订再授权 / 计划审批条 | `crates/zhuye-gpui/src/ui/input/`（计划审批条）、`crates/zhuye-gpui/src/ui/conversation/takeovers.rs`（含 `ApproveEdited` 参数编辑）、`crates/zhuye-gpui/src/ui/harness/` |
| 更改会话列表（侧栏 / 置顶 / 归档） | `crates/zhuye-gpui/src/ui/conversation/sidebar/`、`crates/zhuye-desktop-host/src/services/sessions/` |
| 更改设置持久化、模型组配置与路由策略 / 熔断控制 | `crates/zhuye-gpui/src/ui/settings/`（含 `routing_panel.rs`）、`crates/zhuye-gpui/src/stores/preferences/`、`crates/zhuye-desktop-host/src/services/{config,models}/` |
| 更改 coding plan / 额度 failover | `crates/zhuye-desktop-host/src/state/quota/`、`crates/zhuye-desktop-host/src/state/reload.rs`、`crates/zhuye-gpui/src/ui/knowledge/models.rs` |
| 更改会话级装配（M4 / 脱敏 / coordinator）或配置热重载口径 | `crates/zhuye-desktop-host/src/state/{session_deps,thread_factory,reload}.rs`（装配逻辑单源在 `zhuye-agent/crates/runtime/session/`） |
| 更改 23 项默认内置插件、`PluginProfile` 预设、`PluginUiHints` 与候选技能审核 | `crates/zhuye-desktop-host/src/services/plugins/{bundled,bundled_catalog,ui_hints}.rs`、`crates/zhuye-gpui/src/ui/knowledge/{plugin_profile_card,marketplace_candidates,marketplace_ops}.rs`、`crates/zhuye-gpui/src/ui/telemetry/trace_page.rs` |
| 官方二进制插件 Release 下载、端侧 GGUF 模型与 Marketplace/镜像加速 | `crates/zhuye-desktop-host/src/domain/download_mirrors.rs`、`crates/zhuye-desktop-host/src/services/{download,skills_accel}.rs`、`crates/zhuye-desktop-host/src/services/plugins/{release_catalog,release_installer,model_downloader,marketplace_ops}.rs`、`crates/zhuye-gpui/src/ui/knowledge/{release_plugins_card,distill_model_box,marketplace_tab,marketplace_release_ops,plugin_config_form}.rs` |
| 更改 MCP / LSP 接入、插件 MCP 运行时、PKCE OAuth 或外部工具注册 | `crates/zhuye-desktop-host/src/{mcp,mcp_tools,lsp_runtime}.rs`、`crates/zhuye-desktop-host/src/state/plugins/mount.rs`、`crates/zhuye-desktop-host/src/services/{mcp,mcp_oauth}.rs`、`crates/zhuye-gpui/src/ui/knowledge/{mcp_page,mcp_oauth_ui}.rs`、`crates/zhuye-gpui/src/ui/conversation/takeover_elicitation.rs` |
| 更改 `/btw` 旁白侧通道与 `Arena` 多模型盲测对比 | `crates/zhuye-gpui/src/ui/connect/arena_panel.rs`、`crates/zhuye-desktop-host/src/services/plugins/` |
| 更改后台记忆整理 | `crates/zhuye-desktop-host/src/state/memory_consolidation.rs` |
| 更改运行时内置扩展工具接线（memory / preference / cron / queue；goal 已迁入 `GoalModePlugin`） | `crates/zhuye-desktop-host/src/state/exec_tools.rs`（工具逻辑在 `zhuye-agent/crates/runtime/session/` 的 `extensions.rs` 与 `bundled_plugins/`，不复制）、`crates/zhuye-gpui/src/ui/knowledge/memory_preferences.rs` |
| 更改偏好审批（接受 / 拒绝 / 忘记） | `crates/zhuye-desktop-host/src/services/preference.rs`、`crates/zhuye-gpui/src/ui/knowledge/{memory_preferences,memory_page}.rs` |
| 更改 OS 沙箱开关、出站域名白名单与 `.git` 写保护 | `crates/zhuye-desktop-host/src/domain/sandbox.rs`、`crates/zhuye-desktop-host/src/state/{sandbox,sandbox_writable,submit}.rs`、`crates/zhuye-gpui/src/ui/connect/sandbox_page.rs` |
| 增删命令面板条目 | `crates/zhuye-gpui/src/ui/harness/palette/` |
| 改动任务板 / Subagents / Automation / Pipeline | `crates/zhuye-gpui/src/ui/orchestration/`、`crates/zhuye-desktop-host/src/services/orchestration/` |
| 更改主题 / 设计令牌 | `crates/zhuye-gpui/src/theme/{tokens,state}.rs`、`crates/zhuye-gpui/src/ui/primitives/` |
| 添加托盘 / 菜单 / 热键 / Dock 角标 / 自更新 | `crates/zhuye-gpui/src/os/`、`assets/` |
| 改动原生控件（终端 / Browser / CodeDiff / 徽章） | `crates/zhuye-gpui/src/widgets/{terminal,browser,code_diff,emblem}/` |
| 更新双语文案 | `crates/zhuye-gpui/locales/strings.json`、`crates/zhuye-gpui/src/i18n/` |
| 新增核心 crate 引用 | 根 `Cargo.toml` `[workspace.dependencies]`（同步 `zhuye-agent/Cargo.toml` 继承键） |
| **加纯 Rust 前端无头行为与性能测试** | `crates/zhuye-gpui/src/ui/tests/`、`crates/zhuye-gpui/src/stores/contract_tests/`、`crates/zhuye-gpui/src/perf_tests.rs` |
| **加宿主机或无头全链路集成测试** | `crates/zhuye-desktop-host/tests/perf_budgets.rs`、`tests/live/desktop_e2e_scenarios/` |
| **改发布门禁** | `tests/run_all.sh` + `tests/lib.sh` + `tests/{static,frontend,backend,artifact,e2e,live}/run.sh` + `tests/static/{analyze.mjs,baseline.json}` |
| **改覆盖口径** | `tests/COVERAGE.md` |

---

## Quick Runbook

```bash
cargo run -p zhuye-gpui --bin zhuye-desktop            # 启动纯 Rust GPUI 桌面端
cargo check --workspace --all-targets                   # 全工作区编译检查
cargo test -p zhuye-desktop-host                         # 领域层 + 宿主机测试
cargo test -p zhuye-gpui --features test-support        # GPUI 前端无头 + 帧预算测试
bash scripts/build.sh                                   # 原生打包（.app/.dmg / .deb / .exe）
bash tests/run_all.sh static frontend backend           # 发布门禁（L1–L3）
bash tests/e2e_gateway/run.sh                           # 无头 36 场景离线全链路网关门禁
```
