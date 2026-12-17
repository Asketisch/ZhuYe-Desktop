# crates/gpui/src/ui/ —— GPUI 界面层路由

> **何时读我**：修改任一 `ui/` 视图、导航、控件原语或弹层前读我；按域下钻到对应子篇。

## 域路由

| 域目录 | 职责 | 读哪篇 |
|---|---|---|
| `harness/` | 应用外壳：标题栏 / 活动栏 / 侧栏 / 检查器 / Dock / 命令面板 / 状态栏 / 待办胶囊 | [harness/AGENTS.md](harness/AGENTS.md)（含 `sidebar` / `dialogs` / `inspector` / `dock` / `leaderboards` / `todo_capsule` 六个子域篇） |
| `conversation/` | 对话主视图、消息流、活动聚合、审批与问答卡片 | [conversation/AGENTS.md](conversation/AGENTS.md) |
| `input/` | Composer 输入区、斜杠命令、附件、选择器、计划 / 目标提交 | [input/AGENTS.md](input/AGENTS.md) |
| `knowledge/` | 记忆 / 模型 / 提示词 / MCP / 扩展中心 / 权限页签 | [knowledge/AGENTS.md](knowledge/AGENTS.md) |
| `settings/` | 设置页、模型组与凭据授权、内置提示词预览、智能路由 | [settings/AGENTS.md](settings/AGENTS.md)（含 `groups` / `model_dialog` / `routing` / `prompts_preview` / `sections` 五个子域篇） |
| `workbench/` `orchestration/` `connect/` `telemetry/` | 体量较小，直接见下方「小域速览」 | 本篇 |

## 顶层模块（`ui/` 根）

- `nav`（导航控制器与路由模型；拆出 `nav_workspace`（收敛 `go_home_with_remote_policy`、`start_new_chat` / `open_workspace_new_chat` / `open_remote_workspace_new_chat` / `open_tailscale_workspace_new_chat` / `clear_workspace_new_chat` 收口全应用新建聊天、回首页与本地/SSH/Tailscale 远端工作区切换，同步清窗并串行调用宿主机 `unbind_foreground` / `set_workspace` / `set_remote_workspace` / `set_tailscale_workspace` / `clear_workspace` 降级原会话）与 `nav_shell_actions`（含 `AboutDialog`、`CycleModel`、`CycleReasoning` 与 Sandbox/Traces 快捷跳转）保持 ≤ 500 行；隔离 `model_config_rev` 与 `workspace_rev` 避免切模型触发磁盘扫目录、并将 `PendingImportReveal` 与 `pending_composer_prefill` 收拢进 `NavState`；提供 `open_chat_with_prefill` / `take_pending_composer_prefill` 贯通提示词预设/快捷入口直填对话输入框；重开已关空的右侧 Dock 时打开空白「新标签页」启动器，不再强行恢复检查器，提供 `refresh_sessions_and_workspaces` 同步刷新会话与工作区选择器）
- `workspace_tokens`（收敛 `path_str_eq`、`workspace_leaf_name`、`active_workspace_path`、`active_workspace_label`、`is_active_workspace_remote`、`submit_workspace_override`、`format_remote_workspace_badge` 与 `workspace_group_key`，同步标识本地、SSH `{leaf} ({host})` / `ssh://{host}{path}` 与 Tailscale `ts://{node_id}{path}` 工作区并消除标题栏/输入顶栏/侧栏路径归一化分叉）
- `fuzzy`（`fuzzy_score` / `best_fuzzy_score` / `fuzzy_rank` 统一 `@` / `/` / `⌘K` 候选模糊打分排序）
- `primitives`（Warm Graphite 令牌消费原语、`subagent_state_badge` 子代理四态语义徽章、`status_dot` 同步时钟呼吸状态灯、`with_tooltip` / `icon_btn_tip` 泛化支持完整 `gpui_kit::assets::IconName` 图标集、全局 Toast 栈与 `sync_toast_auto_dismiss` 延时自动关闭）

## 小域速览

- **`workbench/`**：内置 `BrowserPanelView`（存在内置 CEF 或系统浏览器时隐藏 `br-cef-banner`，仅在裸开发构型且缺系统浏览器或出现运行时错误时显示可关闭提示条、展示可关闭 `br-error-bar` 导航错误条、含引擎切换/`DevTools` 入口） + `BrowserCanvasView`；`FilesPageView`（无打开工作区时保持空树）异步双模工作区/远端文件树・本地 LSP 诊断/远端显式停用提示・异步编辑器读写与 Diff Hunk 裁决；`GitPageView` + `GitWorktreeSection`（变更文件默认折叠、支持按文件展开红删绿增 Diff 与 `+added`/`−removed` 统计）异步双模工作区/远端变更・分支・提交・Worktree 远程 `cwd` 切换 + PR 列表
- **`orchestration/`**：独立 `AgentsTabState` 与纯 `AutomationPageView` Tasks&Teams/Squad/Schedule/Autopilot/Discussion/Pipeline/SideChannel 与 `GoalsPageView`
- **`connect/`**：`HooksPageView`；`SandboxPageView`（含 `os_level`、`allow_network`、`network_allowlist` 出站域名白名单与 `strict_network` 严格开关、`UntrustedGate` 模型命令门控诚实状态徽章与 `.git` 写保护状态，支持 `sbx-toggle-net` 即时放行/限制出站网络并热重绑、`sbx-save-net-policy` 保存域名策略及 `sbx-git-auto`/`sbx-git-lock`/`sbx-git-allow` 切换 `[sandbox].protect_git`）；独立 `KmsPanelView` 知识库；`SideChannelPanelView`（含侧通道・`/btw` 旁白问答・`arena_panel` 多模型盲测对比与胜率榜三标签页）；`RemotePageView`（`remote_page` + `remote_tailscale_mesh` + `remote_local_cli` + `mirror_accel_bar` + `remote_ssh` + `remote_actions` + `remote_history` + `known_hosts_dialog` + `remote_mesh_cli_tests` + `remote_page_tests` + `remote_resume_tests`：Tailscale 同账号身份徽章与共享工作区网格、锁定 submodule 版本的本机 `zhuye` CLI 安装/运行、`gh-proxy` 加速预设与自定义前缀切换、掩码密码与同步本地模型组选项、自定义 ssh 路径、首次 `known_hosts` 公钥指纹确认/冲突告警弹窗、远端历史会话列表与 `--resume` 恢复、断线会话保留与 `Open Chat` 跳入对话；与 `ui/harness/dialogs/tailscale_workspace_dialog.rs`、`sidebar` `+` / `WorkspacePicker`「浏览 Tailscale 同账号设备」入口及 `TS` 徽章协同）
- **`telemetry/`**：`TracePageView` 新增 `TraceTab::Plugins` 渲染 `list_plugin_ui_hints` 与 `UsagePageView`（自动监听 `NavController` 与用量增量刷新）+ `usage_charts` KPI/趋势面积折线图/模型占比环形图/热力图/费率卡

## 本层契约

- 所有 `ui/` 视图消费 `theme::tokens::ZhuyeTheme`（或 `ThemeState::current(cx)` / `cx.theme()`）与 `ui/primitives` 原语，禁止硬编码 `rgb(...)` / `rgba(...)`（Warm Graphite 暖石墨体系）。
- 全部生产与测试 `.rs` 文件 ≤ 500 行、注释一律中文；状态经 `AgentStoreHandle` / `ShellUiHandle` / `NavController` 订阅。
- 新增视图入口须同步 `NavRoute` ↔ 视图映射（L1 静态门禁校验），新增面向用户的文案走 `i18n` 双语词表。

## 深入阅读

- [../../AGENTS.md](../../AGENTS.md) — `crates/gpui` 层定位与 `stores` / `theme` / `i18n` / `os` / `widgets` 契约
- [../../../desktop-host/AGENTS.md](../../../desktop-host/AGENTS.md) — UI 无关宿主服务
