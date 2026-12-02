# crates/zhuye-gpui/ —— 纯 Rust GPUI 原生前端

> **何时读我**：修改纯 Rust GPUI 原生桌面界面（窗口运行loop、主题 token、i18n、事件归约、原生控件或业务视图）前读我。

## 层定位

本 crate（`zhuye-gpui`）是基于 `longbridge/gpui-kit`（`gpui-fast` Metal/Vulkan/DX12 后端，禁止同时启用 `gpui-pre`）构建的纯 Rust 原生桌面前端，直接通过 Rust 方法调用消费 `crates/zhuye-desktop-host` 与 `zhuye-app-core`，零 WebView 与零 JSON-IPC 往返开销。

## 模块布局

- `src/app/`：`HostRuntime` 调度桥（独立多线程 Tokio 运行时 + `GpuiPlatformSink` + 会话/后台事件订阅 8ms/120Hz 节流合并与控制事件 0ms 直通 + 浏览器帧单槽最新覆盖 + `boot_for_test` 无头测试入口，harness 经 `MinimalAgent::new_empty_isolated` 以空默认配置启动、不读写真实用户 `~/.zhuye`）
- `src/theme/`：`ZhuyeTheme`（暖石墨暗色 `0x1a1a1a` / 亮色 `0xf2f1ee` 与 Monochrome 覆盖）、`UiPrefs` 与 `ThemeState` 全局（注入 `gpui_kit::component::Theme` 并监听系统外观切换）
- `src/i18n/`：`Locale` 探测与回退、大括号 `{key}` 插值与 `pluralize`，内嵌全量 `locales/strings.json`（80 命名空间、2,612 条双语文案），全局广播驱动所有输入框占位符与视图重绘
- `src/os/`：原生菜单（`gpui::Menu` + `OsAction` + `KeyBinding::load` 动态 `secondary-` 绑定）、`tray-icon` 托盘（`default-features = false`，macOS 内嵌 `zhuye-agent/res/clear-logo.png` 并以 `alpha > 16` 紧贴裁剪白边、按 64px 高分纹理渲染并设 21pt 菜单栏高度）、`global-hotkey`、macOS `NSDockTile` 角标、close-to-tray、`pick_*` 文件框、发布检查与系统通知
- `src/stores/`：`AgentStore`（首条发送自动创建并 `bind_session`、安装期等待及失败显式错误提示） / `BackgroundSessions` / `ShellUi` / `EditorStore` / `PreferencesStore` / `TurnEngine` / `Replay` / `DiffHunks` / `PendingGates` / `EventGap` / `Policy` / `Queue` / `Notify` 与 `reducer`（详尽匹配全部 62 个 `zhuye_protocol::EventMsg` 变体）
- `src/widgets/`：Phase 3 高性能原生控件族 —— `markdown`（流式分块 + `TextView` + Mermaid/LaTeX SVG 光栅化 + 图片灯箱）、`terminal`（`alacritty_terminal` + `portable-pty` + 自绘 GPU 栅格 `TerminalCanvasElement`，支持窄/宽 CJK 对齐与 SGR 鼠标）、`browser`（CDP JPEG -> BGRA `RenderImage` 单槽最新帧 + 归一化输入）、`code_diff`（只读/编辑代码 `Editor` + 虚拟化 Unified/Split `Diff` + 逆向 Hunk）、`emblem`（「焰羽生花」8 分组矢量离屏合成 + 40FPS 火星粒子）
- `src/ui/`：纯 Rust GPUI 界面层 —— `nav`（导航控制器与路由模型）、`primitives`（Warm Graphite 令牌消费原语、`with_tooltip` / `icon_btn_tip` 图标提示与全局 Toast）、`harness/`（`TitleBar` 全部图标附 Tooltip 功能说明且拖拽区支持系统习惯双击缩放最大化 / `ActivityBar` / `Sidebar` 清晰雄鸡徽记与 `HARNESS` 徽标・新会话・自动化・插件 + 可折叠工作区/会话/Subagent 层级・`sidebar_ws`/`sidebar_ws_ops` 工作区分组 `+` 新建与 `⋯`（Worktrees/编辑项目/置顶/删除项目/管理项目…）菜单及超 5 条「显示更多」折叠・检索旁会话刷新・按钮下方垂直操作菜单及底栏整行长条设置入口 / `Inspector`（概览内合并展示会话上下文仪表、当前会话/模型用量摘要与 Todo 清单） / `DockPanel` 与 `ui/mod.rs` 根级指针跟踪实现右侧栏跟手缩放与分隔线双击复位・`PlanDockView` 随草稿/终稿就绪自动浮出・文件标签页中文化并右侧预览 / 底部 `BottomTerminalDock` 纯净多标签终端支持 `+` 新建与关闭 / `CommandPalette` / `StatusBar` / `todo_capsule` 会话右上角 Todo 进度胶囊与展开列表）、`conversation/`（简洁 `HomeHeroView`（仅徽记・问候・工作区与最近会话） / `MessageListView` + `scroll_follow`（弹性约束防挤压输入卡，默认自动滚动到底部且用户上滑停止跟随） / 分组活动 + 强调型 `TurnChangesCard` 本轮改动摘要卡 + 就地 Diff / `QueueStrip` / `TakeoverCard`（`takeover_question` 单选选中自动跳下题、上下题按钮与未全选隐藏提交） / `ChatView` 右上角 Todo 与计划状态胶囊 + 分支・回退・重放・轨迹切换 / `chat_send_tests`・`chat_ux_tests`・`dock_ux_tests` 回归）、`input/`（`ComposerView` 紧贴工作区顶栏与底部按钮栏铺满全部剩余输入区域、`popovers` 计划审批/修订横条防裁切换行与输入框修订提交自动 `Revise + steer` / `plus_menu` 收入文件・图片・`@`・`/`・计划（前置 `/plan ` 且光标落于末尾）・目标（前置 `/goal ` 且光标落于末尾）与 4 项起始模板 / 权限三档（询问・自动・`ApprovalPolicy::FullAccess` 完全访问 + `full_access_dialog` 切换完全访问二次风险确认弹窗与勾选护栏，权限胶囊仅示权限不显示计划）/ `pickers`・`picker_popups` 模型选择含行索引及 `model` 的唯一 `ElementId`、激活态高亮与选中回刷并正确展示含 `/` 的模型 ID / `prompt_picker_state`・`prompt_picker_popup` 一级在左二级在右双栏级联提示词弹层 / `worktree_submit` 延迟建树提交流）、`workbench/`（内置 `BrowserPanelView` + `BrowserCanvasView`、`FilesPageView` 文件树/LSP 诊断/可编辑代码与 Diff Hunk 裁决、`GitPageView` 变更/分支/提交/`git worktree` + PR 列表）、`knowledge/`（`MemoryPageView` 记忆与只读会话笔记、`ModelsPageView` 模型组与推理深度、`PromptsPageView` 预设与生效区段、`McpPageView` 服务/目录（内置文件系统已原生集成）/资源与提示词、`MarketplacePageView` Skills+`skills.sh`+Plugins+Marketplaces、`PermissionsPageView` 权限规则/Guard 统计/安全审计）、`settings/`（`SettingsView` 全高自适应右栏双栏设置、`GroupsSectionView` 与 `groups_*`/`model_dialog`/`model_dialog_fetched`（提供方远端模型拉取・筛选选中并自动回填默认能力与推理档位）/`groups_picker_tests`/`provider_icons`、独立拆分「子智能体/自动化/知识库」且暂隐藏未测远程入口、高级 TOML 附参数解释）、`orchestration/`（独立 `AgentsTabState` 与纯 `AutomationPageView` Tasks&Teams/Squad/Schedule/Autopilot/Discussion/Pipeline/SideChannel 与 `GoalsPageView`）、`connect/`（`HooksPageView` / `SandboxPageView` / 独立 `KmsPanelView` 知识库 / `SideChannelPanelView` / 保留编译但前端隐藏的 `RemotePageView`）、`telemetry/`（`TracePageView` 与 `UsagePageView` + `usage_charts` KPI/趋势面积折线图/模型占比环形图/热力图/费率卡）

## 分层契约

- 所有颜色、圆角、字号、间距一律消费 `theme::tokens::ZhuyeTheme`（或 `ThemeState::current(cx)` / `cx.theme()`），禁止在 `src/ui/` 视图与控件里硬编码 `rgb(...)` / `rgba(...)` 十六进制颜色（延续 Warm Graphite 暖石墨体系）。
- 全部生产与测试 `.rs` 文件严格控制在 ≤ 500 行内（UI 模块亦遵循单文件 ≤ 500 行拆分）；注释一律使用中文。
- 所有状态机归约（`stores::reducer`）必须详尽匹配全部 62 个 `EventMsg` 变体（禁止 `_ =>` 通配），并在 `src/stores/contract_tests/` 中用 `#[gpui_kit::test]` 与 `tests/contracts/events.json` 锁定行为不变量；渲染/解析性能由 `src/perf_tests.rs` 守护。
- 测试隔离契约：`#[gpui_kit::test]` 使用 `TestScheduler`（`LocalExecutor`），禁止在测试期另起跨线程 Tokio 后台泵向 futures channel 推送唤醒；单测一律通过 `HostRuntime::boot_for_test` + `AgentStore::ingest_foreground_batch` 驱动。
- 依赖约束：`tray-icon` 必须保留 `default-features = false`，避免在离线环境或 Linux 构建拉取未缓存的 `libxdo`。

## 深入阅读

- [../zhuye-desktop-host/AGENTS.md](../zhuye-desktop-host/AGENTS.md) — 纯 Rust 宿主服务与 `MinimalAgent`
- [../../AGENTS.md](../../AGENTS.md) — 根导航与设计系统 / 验证规范
