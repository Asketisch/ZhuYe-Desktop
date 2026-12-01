# crates/zhuye-gpui/ —— 纯 Rust GPUI 原生前端

> **何时读我**：修改纯 Rust GPUI 原生桌面界面（窗口运行loop、主题 token、i18n、事件归约、原生控件或业务视图）前读我。

## 层定位

本 crate（`zhuye-gpui`）是基于 `longbridge/gpui-kit`（`gpui-fast` Metal/Vulkan/DX12 后端，禁止同时启用 `gpui-pre`）构建的纯 Rust 原生桌面前端，直接通过 Rust 方法调用消费 `crates/zhuye-desktop-host` 与 `zhuye-app-core`，零 WebView 与零 JSON-IPC 往返开销。

## 模块布局

- `src/app/`：`HostRuntime` 调度桥（独立多线程 Tokio 运行时 + `GpuiPlatformSink` + 会话/后台事件订阅 8ms/120Hz 节流合并与控制事件 0ms 直通 + 浏览器帧单槽最新覆盖 + `boot_for_test` 无头测试入口）
- `src/theme/`：`ZhuyeTheme`（暖石墨暗色 `0x1a1a1a` / 亮色 `0xf2f1ee` 与 Monochrome 覆盖）、`UiPrefs` 与 `ThemeState` 全局（注入 `gpui_kit::component::Theme` 并监听系统外观切换）
- `src/i18n/`：`Locale` 探测与回退、大括号 `{key}` 插值与 `pluralize`，内嵌全量 `locales/strings.json`（80 命名空间、2,612 条双语文案），全局广播驱动所有输入框占位符与视图重绘
- `src/os/`：原生菜单（`gpui::Menu` + `OsAction` + `KeyBinding::load` 动态 `secondary-` 绑定）、`tray-icon` 托盘（`default-features = false`，macOS 内嵌 `zhuye-agent/res/clear-logo.png` 并以 `alpha > 16` 紧贴裁剪白边、按 64px 高分纹理渲染并设 21pt 菜单栏高度）、`global-hotkey`、macOS `NSDockTile` 角标、close-to-tray、`pick_*` 文件框、发布检查与系统通知
- `src/stores/`：`AgentStore` / `BackgroundSessions` / `ShellUi` / `EditorStore` / `PreferencesStore` / `TurnEngine` / `Replay` / `DiffHunks` / `PendingGates` / `EventGap` / `Policy` / `Queue` / `Notify` 与 `reducer`（详尽匹配全部 62 个 `zhuye_protocol::EventMsg` 变体）
- `src/widgets/`：Phase 3 高性能原生控件族 —— `markdown`（流式分块 + `TextView` + Mermaid/LaTeX SVG 光栅化 + 图片灯箱）、`terminal`（`alacritty_terminal` + `portable-pty` + 自绘 GPU 栅格 `TerminalCanvasElement`，支持窄/宽 CJK 对齐与 SGR 鼠标）、`browser`（CDP JPEG -> BGRA `RenderImage` 单槽最新帧 + 归一化输入）、`code_diff`（只读/编辑代码 `Editor` + 虚拟化 Unified/Split `Diff` + 逆向 Hunk）、`emblem`（「焰羽生花」8 分组矢量离屏合成 + 40FPS 火星粒子）
- `src/ui/`：纯 Rust GPUI 界面层 —— `nav`（导航控制器与路由模型）、`primitives`（Warm Graphite 令牌消费原语与全局 Toast）、`harness/`（`TitleBar` / `ActivityBar` / `Sidebar` / `Inspector` / 5 档 `DockPanel` / 底部 PTY+Browser+Code `BottomDock` / `CommandPalette` / `StatusBar`）、`conversation/`（`HomeHeroView` / `MessageListView` / 分组活动+TurnChanges+就地 Diff / `QueueStrip` / `TakeoverCard` / `ChatView` 与分支・回退・重放・轨迹切换）、`input/`（`ComposerView` / `/`・`@`・`!` 弹层 / `PlanApprovalBar` / 6 档底栏 Picker 弹窗）、`workbench/`（内置 `BrowserPanelView` + `BrowserCanvasView`、`FilesPageView` 文件树/LSP 诊断/可编辑代码与 Diff Hunk 裁决、`GitPageView` 变更/分支/提交/`git worktree` + PR 列表）、`knowledge/`（`MemoryPageView` 记忆与只读会话笔记、`ModelsPageView` 模型组与推理深度、`PromptsPageView` 预设与生效区段、`McpPageView` 服务/目录/资源与提示词、`MarketplacePageView` Skills+`skills.sh`+Plugins+Marketplaces、`PermissionsPageView` 权限规则/Guard 统计/安全审计）、`settings/`（`SettingsView` 两栏设置、`GroupsSectionView` 与 `groups_sidebar`/`groups_detail`/`groups_models_list`/`groups_presets`/`groups_ops`/`model_dialog`/`provider_icons` 模型供应商与单模型能力弹窗配置）、`orchestration/`（`AutomationPageView` Agents/Subagents/Lanes/Tasks&Teams/Squad/Schedule/Autopilot/Discussion/Pipeline/SideChannel/KMS 与 `GoalsPageView`）、`connect/`（`HooksPageView` / `RemotePageView` iOS+Tailscale+SSH+`/status` / `SandboxPageView` / `KmsPanelView` / `SideChannelPanelView`）、`telemetry/`（`TracePageView` LLM 调用流+Span 树+Activity/Inbox+Media Studio 与 `UsagePageView` 会话统计+91 天热力图+模型分布+费率卡）

## 分层契约

- 所有颜色、圆角、字号、间距一律消费 `theme::tokens::ZhuyeTheme`（或 `ThemeState::current(cx)` / `cx.theme()`），禁止在 `src/ui/` 视图与控件里硬编码 `rgb(...)` / `rgba(...)` 十六进制颜色（延续 Warm Graphite 暖石墨体系）。
- 全部生产与测试 `.rs` 文件严格控制在 ≤ 500 行内（UI 模块亦遵循单文件 ≤ 500 行拆分）；注释一律使用中文。
- 所有状态机归约（`stores::reducer`）必须详尽匹配全部 62 个 `EventMsg` 变体（禁止 `_ =>` 通配），并在 `src/stores/contract_tests/` 中用 `#[gpui_kit::test]` 与 `tests/contracts/events.json` 锁定行为不变量；渲染/解析性能由 `src/perf_tests.rs` 守护。
- 测试隔离契约：`#[gpui_kit::test]` 使用 `TestScheduler`（`LocalExecutor`），禁止在测试期另起跨线程 Tokio 后台泵向 futures channel 推送唤醒；单测一律通过 `HostRuntime::boot_for_test` + `AgentStore::ingest_foreground_batch` 驱动。
- 依赖约束：`tray-icon` 必须保留 `default-features = false`，避免在离线环境或 Linux 构建拉取未缓存的 `libxdo`。

## 深入阅读

- [../zhuye-desktop-host/AGENTS.md](../zhuye-desktop-host/AGENTS.md) — 纯 Rust 宿主服务与 `MinimalAgent`
- [../../AGENTS.md](../../AGENTS.md) — 根导航与设计系统 / 验证规范
