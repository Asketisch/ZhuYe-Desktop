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
| `plugins/` | 桌面端 WASM 插件原生 UI 承载（`sdui_renderer` / `sdui_controls` / `plugin_page_host` / `consent_dialog` / `devtools_panel`） | 本篇 |
| `workbench/` `orchestration/` `connect/` `telemetry/` | 体量较小，直接见下方「小域速览」 | 本篇 |

## 顶层模块（`ui/` 根）

- `nav`（导航控制器与路由模型；拆出 `nav_workspace`（收敛 `go_home_with_remote_policy`、`start_new_chat` / `open_workspace_new_chat` / `open_remote_workspace_new_chat` / `open_tailscale_workspace_new_chat` / `clear_workspace_new_chat` 收口全应用新建聊天、回首页与本地/SSH/Tailscale 远端工作区切换，同步清窗并串行调用宿主机 `unbind_foreground` / `set_workspace` / `set_remote_workspace` / `set_tailscale_workspace` / `clear_workspace` 降级原会话）与 `nav_shell_actions`（含 `AboutDialog`、`CycleModel`、`CycleReasoning` 与 Sandbox/Traces 快捷跳转）保持 ≤ 800 行；隔离 `model_config_rev` 与 `workspace_rev` 避免切模型触发磁盘扫目录、并将 `PendingImportReveal` 与 `pending_composer_prefill` 收拢进 `NavState`；提供 `open_chat_with_prefill` / `take_pending_composer_prefill` 贯通提示词预设/快捷入口直填对话输入框；重开已关空的右侧 Dock 时打开空白「新标签页」启动器，不再强行恢复检查器，提供 `refresh_sessions_and_workspaces` 同步刷新会话与工作区选择器）
- `workspace_tokens`（收敛 `path_str_eq`、`workspace_leaf_name`、`active_workspace_path`、`active_workspace_label`、`is_active_workspace_remote`、`submit_workspace_override`、`format_remote_workspace_badge` 与 `workspace_group_key`，同步标识本地、SSH `{leaf} ({host})` / `ssh://{host}{path}` 与 Tailscale `ts://{node_id}{path}` 工作区并消除标题栏/输入顶栏/侧栏路径归一化分叉）
- `fuzzy`（`fuzzy_score` / `best_fuzzy_score` / `fuzzy_rank` 统一 `@` / `/` / `⌘K` 候选模糊打分排序）
- `primitives`（Warm Graphite 令牌消费原语、`subagent_state_badge` 子代理四态语义徽章、`status_dot` 同步时钟呼吸状态灯、`with_tooltip` / `icon_btn_tip` 泛化支持完整 `gpui_kit::assets::IconName` 图标集、`toast_overlay` 委托 `toast_stack` 渲染层叠 Toaster 与底部倒计时细条、`sync_toast_auto_dismiss` 延时自动关闭）
- `motion`（`ui/motion/` 统一动效原语：`ease_out_quart` / `ease_spring_pop`、`thinking_loader_spinner` 8 射线旋转、`pixel_twinkle_mark` 3×3 像素对角闪烁、`thinking_phase_label` 呼吸阶段标签、`skeleton_block`、`diff_ratio_bar` 与 `spring_number_value` / 等宽指标格式化）
- `toast_stack`（层叠 Toaster 浮层：景深阴影层级、语义图标磁贴、入场渐显与自动关闭进度条）
- `boot_error`（宿主机配置解析失败或启动异常时的原生中文降级错误页，消费 `ZhuyeTheme` token，替代启动 `expect` panic）

## 小域速览

- **`workbench/`**：内置 `BrowserPanelView`（存在内置 CEF 或系统浏览器时隐藏 `br-cef-banner`，仅在裸开发构型且缺系统浏览器或出现运行时错误时显示可关闭提示条、展示可关闭 `br-error-bar` 导航错误条、含引擎切换/`DevTools` 入口） + `BrowserCanvasView`；`FilesPageView`（无打开工作区时保持空树）异步双模工作区/远端文件树・本地 LSP 诊断/远端显式停用提示・异步编辑器读写与 Diff Hunk 裁决；`GitPageView` + `GitWorktreeSection`（非 Git 仓库直接显示 `git.notRepo` 空态；`Working` 页签走 `git_unstaged_diff_async` 含未跟踪新文件补丁且不含纯暂存项；变更文件默认折叠、支持按文件展开红删绿增 Diff 与 `+added`/`−removed` 统计）异步双模工作区/远端变更・分支・提交・Worktree 远程 `cwd` 切换 + PR 列表
- **`orchestration/`**：独立 `AgentsTabState`（实时泳道已升级为主从连接线 `Agent Crew` 树状卡片与 Token 紧凑汇总）与纯 `AutomationPageView` Tasks&Teams/Squad/Schedule/Autopilot/Discussion/Pipeline/SideChannel 与 `GoalsPageView`
- **`connect/`**：`HooksPageView`；`SandboxPageView`（含 `os_level`、`allow_network`、`network_allowlist` 出站域名白名单与 `strict_network` 严格开关、`UntrustedGate` 模型命令门控诚实状态徽章、`sandbox.scopeHint` 作用域提示（仅约束 Agent Bash）与 `.git` 写保护状态）；`KmsPanelView` 知识库（仅在 `kms` 插件已安装且启用时在设置导航显示并挂载）；`SideChannelPanelView`（侧通道・`/btw`・`arena_panel`）；`RemotePageView`（`remote_page` + `remote_overview` + `remote_mobile_card` + `remote_tailscale_mesh` + `remote_tailscale_peer` + `remote_local_cli` + `mirror_accel_bar` + `remote_ssh` + `remote_ssh_form` + `remote_actions` + `remote_history` + `known_hosts_dialog` + `remote_mesh_cli_tests` + `remote_page_tests` + `remote_resume_tests`：设置左栏与命令面板仅在启用 `remote-connect` 时显现；直达页面未启用时仅显示引导门控卡且零网络探测，就绪后提供顶部 KPI 概览条、移动端配对二维码工作室、Tailscale 同账号身份/手工 `IP[:port]` 探测与共享工作区网格、本机 CLI、SSH 主机双行带标签表单注册与 `known_hosts` 核验/`--resume` 恢复）
- **`telemetry/`**：`TracePageView`（新增 `trace_waterfall.rs` 默认瀑布图/火焰图模式与 KPI 汇总条、最慢调用高亮，支持与列表视图一键切换）新增 `TraceTab::Plugins` 渲染 `list_plugin_ui_hints` 与 `UsagePageView`（自动监听 `NavController` 与用量增量刷新，未定价模型费用渲染 `—` 而非 `$0.0000`）+ `usage_charts` KPI/趋势面积折线图/模型占比环形图/热力图/费率卡

## 本层契约

- 所有 `ui/` 视图消费 `theme::tokens::ZhuyeTheme`（或 `ThemeState::current(cx)` / `cx.theme()`）与 `ui/primitives` 原语，禁止硬编码 `rgb(...)` / `rgba(...)`（Warm Graphite 暖石墨体系）。
- 全部生产与测试 `.rs` 文件 ≤ 800 行、注释一律中文；状态经 `AgentStoreHandle` / `ShellUiHandle` / `NavController` 订阅。
- 新增视图入口须同步 `NavRoute` ↔ 视图映射（L1 静态门禁校验），新增面向用户的文案走 `i18n` 双语词表。
- 测试入口：常规界面单测继续用 `boot_ui_harness`（`HostRuntime::boot_for_test` + 手工 `ingest_foreground_batch`）；全栈用例用 `boot_ui_harness_with_pump` / `ui::fullstack`（带生产事件泵、可分块假模型与共享等待）。第一批全栈用例避开插件能力事件与 `refresh_desktop_plugins` 阻塞刷新路径；`test` / `test-support` 下生产消费端也不启动该阻塞刷新。第二阶段与使用清单全栈用例落在 `ui/fullstack/cases_*.rs`（含输入载荷、思考/工具增量、用量/活动/构成界面、断流重开与事件缺口），每条断言界面状态（消息列表、审批卡、排队条、未完成提示、计划审批条、上下文光圈、用量页、活动页），实时/回放对照先按 `rollout_id` 归一，已知差异登记在 `replay_compare.rs` 的 `APPROVED_DIFFS`。输入全栈用例经 `ComposerView::set_steer_mode_for_test`（仅 `cfg(test)`）切入转向模式。夹具 Drop 时按绑定工作区删除本用例写入共享 `$ZHUYE_HOME` 的会话，避免全局 `list_sessions` 把后续侧栏工作区组推过 5 组折叠上限；匹配须覆盖原文与 canonicalize 别名，目录删除后仍能回收。

## 深入阅读

- [../../AGENTS.md](../../AGENTS.md) — `crates/gpui` 层定位与 `stores` / `theme` / `i18n` / `os` / `widgets` 契约
- [../../../desktop-host/AGENTS.md](../../../desktop-host/AGENTS.md) — UI 无关宿主服务
