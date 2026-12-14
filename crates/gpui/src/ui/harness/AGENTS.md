# crates/gpui/src/ui/harness/ —— 应用外壳与侧栏 / 检查器 / 右侧 Dock

> **何时读我**：修改标题栏、活动栏、会话侧栏、检查器（上下文窗口剖析）、右侧 Dock 页签、命令面板、状态栏或待办胶囊前读我。

## 核心文件导航

- `TitleBar` 全部图标附 Tooltip 功能说明，无工作区时显示未选择工作区
- 右侧集成 `titlebar-settings` 设置入口且拖拽区支持系统习惯双击缩放最大化
- `ActivityBar`
- `Sidebar`（含 `refresh_seq` 请求序号防并发/延迟 `refresh_sessions` 竞态覆盖、全量历史拉取、`observe_window_activation` 冷却窗切回刷新、融合 `AgentStore::live_session_snapshots` 实时前后台会话与 `sidebar_ops` 导入后工作区/会话自动展开揭示 + `sidebar_live_sync_tests`）观察 `AgentStoreHandle` 实时更新运行态并给运行中会话前面的状态灯渲染呼吸特效 + 清晰雄鸡徽记与 `HARNESS` 徽标・新会话・外部会话导入入口（`sb-import-sessions`）・自动化・插件 + 可折叠「工作区」大区块（头部折叠、`ListChevronsUpDown/DownUp` 一键展开/收起全部工作区会话、`+` 添加工作区按钮（点击弹出本地文件夹与 SSH 远程工作区双入口菜单 `sb-ws-add-menu`）、当前工作区圆点指示、默认单行紧凑点击展开、`⋯` 菜单归入 `sidebar_ws_ops`（含 `sb-ws-act-ssh` 入口））+ 工作区下方可折叠「会话」全量历史总览（含 5 条「显示更多」折叠与工作区目录超 5 个折叠、`WS_GROUP_FOLD_LIMIT`、以及头部 `MessageCirclePlus` 创建无工作区会话入口，按作用域前缀防状态冲突；运行中 Turn 或活跃后台进程均点亮呼吸灯）
- 检索旁会话刷新・按钮下方垂直操作菜单及底栏整行长条设置入口
- `ssh_workspace_dialog`・`ssh_workspace_dir`・`ssh_workspace_state`・`ssh_workspace_async`・`ssh_workspace_tests`（侧栏 `+` / 菜单与 Composer 选择器统一唤起的两步式 SSH 远程工作区建连与目录挑选弹窗：先选择已保存主机或快捷新建并完成 `known_hosts` 核验，随后交互浏览并选中远端工作区目录再完成绑定打开）
- `import_dialog`・`import_dialog_parts`・`import_dialog_state`・`import_dialog_tests`（`import_dialog_fixtures` 测试专用 serde_json 转义 JSONL fixture）外部会话发现・筛选・预演・批量导入向导弹窗与一键跳转
- `Inspector` 与 `inspector_ctx*`（`inspector_ctx` / `inspector_ctx_kpis` / `inspector_ctx_data` / `inspector_ctx_extract` / `inspector_ctx_turns` / `inspector_ctx_layout` / `inspector_ctx_map` / `inspector_ctx_die`・`inspector_ctx_die_data`・`inspector_ctx_die_math`・`inspector_ctx_die_paint`・`inspector_ctx_die_hud`・`inspector_ctx_die_tests` / `inspector_ctx_waffle` / `inspector_ctx_legend` / `inspector_ctx_contents` / `inspector_ctx_tests`，订阅 `AgentStoreHandle` 与 `ShellUiHandle` 并在变更处缓存 `CtxWindowData` 免去悬停全量克隆，提供「上下文窗口」交互式剖析卡片含已计数/估算/进行中状态、已用上下文与提示词缓存双 KPI、3D 硅晶核心体块沙盘（独立 `SiliconDieView` 实体隔离 120Hz 原生阻尼弹簧且静止 0 FPS 零功耗、合批纳米单元阵列、基板线性容量总线与 85% 警戒刻度、KV-Cache 前缀护盾光环、拖拽旋转与双向悬停抬升光束）+ 400 格华夫矩阵双视图切换、分类筛选明细与「本会话」火花折线图，以及溢出定位工件 `inspector.spillsTitle` 卡片（`list_session_spills`）、当前会话/模型用量摘要与 Todo 清单）
- `DockPanel`（含检查器在内所有页签均可关闭、关闭末页签自动收起右侧栏；`dock_launcher` + `dock_launcher_items` 提供空白「新标签页」顶部搜索/URL 直达框、工作区文件模糊预览及 ZCode 风格 8 项响应式双列 Grid 启动器与「打开」原位替换，支持点击展开并聚焦底部终端）与 `ui/mod.rs` 根级指针跟踪实现右侧栏跟手缩放与分隔线双击复位・`dock_header` 顶部标签与快捷工具簇・`LeaderboardsView`（`leaderboards` / `leaderboards_chart` / `leaderboards_chart_paint` / `leaderboards_derive` / `leaderboards_detail` / `leaderboards_list` / `leaderboards_tests`，`DockTabKind::Leaderboards` 右侧栏独立页签，直接消费托管函数 `get_leaderboards_snapshot(force)`，展示 `log(1+cost)` 能力/调用成本 Pareto 最优前沿折线图、输入比例滑块与自研综合能力前 50 名交互榜单）・`PlanDockView` 随草稿/终稿就绪自动浮出并实时监听状态・文件标签页中文化并右侧预览
- 底部 `BottomTerminalDock` 纯净多标签终端支持 `+` 新建与关闭，并监听工作区变更自动同步打开当前本地目录或 SSH 远端目录对应 PTY 终端
- `CommandPalette`（含 `ses.import` `palette.item.goImport`、`goSandbox`/`goTraces`/`nav.remote` 与 `dock.leaderboards` 入口）
- `StatusBar`
- `todo_capsule`・`todo_capsule_bg`・`todo_capsule_modes`・`todo_capsule_sections`・`todo_capsule_items`・`todo_capsule_tests`・`ux_polish_tests` 会话右上角后台进程/Todo/目标/计划胶囊（运行态附带 `with_running_capsule_glow` 外圈呼吸发光环）
- 工作区面板切换开关（`chat-capsule-toggle`）及锚定右上角可分节折叠/全部折叠/按钮与 Esc 收起隐藏的悬浮状态面板（内置「后台进程」紧凑启停与清除分节，状态持久化至 `PersistedShellUi::capsule_open`）

## 本层契约

- 颜色 / 圆角 / 字号 / 间距一律消费 `theme::tokens::ZhuyeTheme` 与 `ui/primitives` 原语，禁止硬编码 `rgb(...)` / `rgba(...)`；全部 `.rs` 文件 ≤ 500 行、注释一律中文（根契约见 [../../../../../AGENTS.md](../../../../../AGENTS.md)）。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — `ui/` 路由篇与跨域契约
- [../../../AGENTS.md](../../../AGENTS.md) — `crates/gpui` 层定位、`stores` / `theme` / `i18n` 契约
