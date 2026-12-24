# crates/gpui/ —— 纯 Rust GPUI 原生前端

> **何时读我**：修改纯 Rust GPUI 原生桌面界面（窗口运行loop、主题 token、i18n、事件归约、原生控件或业务视图）前读我。

## 层定位

本 crate（`gpui`，lib `zhuye_gpui`）是基于 `longbridge/gpui-kit`（`gpui-fast` Metal/Vulkan/DX12 后端，禁止同时启用 `gpui-pre`）构建的纯 Rust 原生桌面前端，直接通过 Rust 方法调用消费 `crates/desktop-host`，零 WebView 与零 JSON-IPC 往返开销。

## 模块布局

- `build.rs`：编译期解析并生成按字典序排序的 `i18n` 二分查找表（`$OUT_DIR/i18n_catalog.rs`，消除启动期 JSON 解析与 `HashMap` 分配）；Windows 下为 `zhuye-desktop` 主二进制嵌入 `assets/windows/app-manifest.xml`（`comctl32 v6`，避免 `TaskDialogIndirect` 从 v5 解析失败）、`assets/icons/icon.ico` 与 `VS_VERSION_INFO`：MSVC 目标经 `/MANIFEST:EMBED` 与 `embed-resource`，GNU 目标经 `windres` 编译含 `1 24` 清单的资源对象随链接嵌入（兼容 `x64`/`arm64` 构建与交叉编译）
- `src/main.rs` 与 `src/app/`：主二进制在 Windows 非 debug 构建启用 `windows_subsystem = "windows"` 消除控制台黑窗；`app::run` 注册 `gpui_kit::assets::AllAssets` 全量图标集，默认窗口尺寸按 `cx.primary_display()` 钳位并以 `Bounds::centered` 居中，仅在 macOS 配置左侧 `traffic_light_position`；`HostRuntime` 调度桥提供 `spawn` / `spawn_transition` / `spawn_agent` / `tokio_handle` / `browser_frame_if_newer` 与 `boot_for_test`，并在 `install_agent_thread` 就绪后调用 `sync_remote_extension_runtime` 按已安装的 `remote-connect` 插件启用态按需同步 Sidecar（默认未安装时不启动任何端口或扫描）
- `src/theme/`：`ZhuyeTheme`（暖石墨暗色 `0x1a1a1a` / 亮色 `0xf2f1ee`；常规语义色经 `apply_monochrome_override` 收敛为单色梯度，Git Diff 增删色与 `ThemeColor::{success,danger}` 始终保持红删绿增）、`plugin_theme`（支持社区 `themes/*.toml` 动态色板覆盖与卸载自动回退）、`ctx_palette`（上下文窗口 7 类目语义色板、3D 硅晶核心沙盘光学基板令牌与 `mix_srgb` / `brighten_hsla` / `darken_hsla`）、`provider_palette`（榜单/模型行厂商圆角徽章与无 SVG 首字母品牌色令牌）、`UiPrefs` 与 `ThemeState` 全局（注入 `gpui_kit::component::Theme` 并监听系统外观切换）
- `src/i18n/`：`Locale` 探测与回退（`detect_locale_with` 按 `stored > LC_ALL > LC_MESSAGES > macOS NSLocale::preferredLanguages > LANG > DEFAULT_LOCALE` 优先级）、大括号 `{key}` 插值与 `pluralize`，编译期构建静态有序词表 `locales/strings.json`（92 命名空间、3,425 条双语文案，O(log N) 二分查找；L1 门禁校验生产代码字面量键全命中），`overlay` 支持运行时社区语言包与 `ext:<plugin_id>:*` 覆盖层，全局广播驱动所有输入框占位符与视图重绘
- `src/os/`：原生菜单（`gpui::Menu` + `OsAction`（含 `About` / `CycleModel` / `CycleReasoning`）+ `KeyBinding::load` 动态 `secondary-` 绑定）、`deep_link`（`zhuye://ext/<plugin-id>/<path>` 入站解析与分发）、`keymaps`（`$ZHUYE_HOME/keymaps.json` 动态改键与冲突检测）、`pasteboard`（macOS `NSPasteboard` 原生剪贴板图文并存/TIFF/PNG 截图直读兜底）、`tray-icon` 托盘与 `global-hotkey`（仅在 `[target.'cfg(target_os = "macos")'.dependencies]` 启用，且 `tray-icon` 保留 `default-features = false`，macOS 内嵌 `zhuye-agent/res/clear-logo.png` 并以 `alpha > 16` 紧贴裁剪白边、按 64px 高分纹理渲染并设 21pt 菜单栏高度）、macOS `NSDockTile` 角标、close-to-tray、`pick_*` 文件框、`updater` 发布检查（复用 `desktop_host::services::maintenance` SemVer 与 HTTPS/loopback 检查）与系统通知
- `src/stores/`：`AgentStore` / `BrowserStore`（`BrowserStoreHandle` 管理零轮询事件推送帧 `BrowserGpuFrame::{Image, MacSurface}`、多标签与 `Parked` 状态、Session Lease / `USER_TAKEOVER`、`ImeBoundsChanged` 光标选区同步、启动同步 `with_initial_cef` 预注入应用内置或本机探测 CEF OSR 状态与受控下载列表） / `SessionState` / `BackgroundSessions` / `ShellUi`（含 `dock_types` 页签类型定义，默认空页签与空白页原位替换） / `EditorStore` / `PreferencesStore`（+ `preferences_tests.rs`，含 `dock_tabs_v2` 旧默认态平滑迁移与全局 `download_accel` 下载/更新镜像策略持久化及宿主同步） / `TokenState` / `TurnEngine` / `Replay` / `DiffHunks` / `PendingGates` / `EventGap` / `Policy` / `Failover`（跨模型组自动切换决策器 `failover.rs` + `failover_tests.rs`：按 `tried[].outcome` 区分硬耗尽 / 上游不可用 / 临时冷却，临时冷却不切组、失效组记忆期内不作候选） / `Queue` / `Notify` / `session_switch_tests` 与 `reducer`（含 `src/stores/reducer/diagnostics.rs` 双语结构化报错 Toast/SystemNote 与 `resolve_*`/`push_toast`；穷尽匹配全部 76 个 `zhuye_protocol::EventMsg` 变体（含 `PluginsConfigured`、`PluginState` 与 Hook/Steer/Fork 控制面事件；目标状态直接消费 `zhuye_protocol::{GoalState, GoalStatus, GoalVerdict}`，不再直依 `zhuye-goal`）；保留 `AgentStore` 与 `SessionState`、`Replay`、`reducer` 全部原有细分约束）
- `src/widgets/`：Phase 3 高性能原生控件族 —— `markdown`（流式分块 + 单遍快速分段路径 + `TextView` + Mermaid/LaTeX SVG 光栅化 + 图片灯箱）、`terminal`（`alacritty_terminal` + `portable-pty` + 事件驱动零空转 8ms 合批与自绘 GPU 栅格 `TerminalCanvasElement`，支持 CJK 宽字符合批与 SGR 鼠标；`remote_pty` 提供 `TerminalView::new_remote_pty` 异步建连 SSH / Tailscale 远端交互式 PTY 并共享事件泵）、`browser`（`BrowserCanvasView`（暴露 `clear_last_error`）订阅 `BrowserStore`、`dyn_texture`（`DynamicFrameSlot` 复用独立 GPU `DynamicTexture` 渲染回退 BGRA 帧，免去共享图集重绘抖动）、`surface_mac` macOS `IOSurface -> CVPixelBuffer -> gpui_kit::surface` 零拷贝合成、`input_queue`（有界队列原位合并连续 `MouseMove` 与同修饰键 `MouseWheel` 滚动增量）、`ime` `EntityInputHandler` CJK 输入法 Preedit 并从 `BrowserWorkbenchSnapshot.ime_bounds` 读取真实 `ImeBoundsChanged` 选区几何、`live_preview` 独立实体 `BrowserLivePreviewView` 隔离 Chat/Agents 实时预览与 60Hz 帧重绘、动态 DPR 自适应与 Agent 光标/接管浮条）、`code_diff`（只读/编辑代码 `Editor` + 按 `DiffFileSection` 分组且默认全部折叠、显示 `+added`/`−removed` 红删绿增徽章与单文件内联直展模式 `new_expanded_inline` 的虚拟化 Unified/Split `Diff` + 逆向 Hunk）、`emblem`（「焰羽生花」8 分组矢量后台离屏光栅化 + 自动可见性休眠 + 40FPS 火星粒子）
- `src/ui/`：纯 Rust GPUI 界面层（`nav` / `primitives` / `workspace_tokens` / `fuzzy` 与 9 个域目录 `harness/` / `conversation/` / `input/` / `workbench/` / `knowledge/` / `settings/` / `orchestration/` / `connect/` / `telemetry/`），按域路由见 [src/ui/AGENTS.md](src/ui/AGENTS.md)，大域 `harness` / `conversation` / `input` / `knowledge` / `settings` 各有独立篇

## 分层契约

- 所有颜色、圆角、字号、间距一律消费 `theme::tokens::ZhuyeTheme`（或 `ThemeState::current(cx)` / `cx.theme()`），禁止在 `src/ui/` 视图与控件里硬编码 `rgb(...)` / `rgba(...)` 十六进制颜色（延续 Warm Graphite 暖石墨体系）。
- 全部生产与测试 `.rs` 文件严格控制在 ≤ 500 行内（UI 模块亦遵循单文件 ≤ 500 行拆分）；注释一律使用中文。
- 所有状态机归约（`stores::reducer`）必须详尽匹配全部 76 个 `EventMsg` 变体（禁止 `_ =>` 通配），并在 `src/stores/contract_tests.rs` 中用 `#[gpui_kit::test]` 与 `tests/contracts/events.json` 锁定行为不变量；渲染/解析性能由 `src/perf_tests.rs` 守护。
- 测试隔离契约：`#[gpui_kit::test]` 使用 `TestScheduler`（`LocalExecutor`），禁止在测试期另起跨线程 Tokio 后台泵向 futures channel 推送唤醒；单测一律通过 `HostRuntime::boot_for_test` + `AgentStore::ingest_foreground_batch` 驱动。每个 `MinimalAgent::new_empty_isolated()` 实例各自拥有独立工作区状态与临时 `workspaces.json`/`desktop.json` 目录，无需进程级工作区测试互斥锁。
- 依赖约束：macOS 原生桥统一使用 `objc2` 0.6 系（`objc2-app-kit` / `objc2-foundation` 0.3.x，`MainThreadMarker` 取自 `objc2`，`msg_send!` 直接返回 `Option<Retained<_>>`，不再使用 `msg_send_id!`）；`tray-icon` 与 `global-hotkey` 仅置于 `[target.'cfg(target_os = "macos")'.dependencies]` 且 `tray-icon` 保留 `default-features = false`，避免 Linux 编译未启后端的 `muda` 失败及非 macOS 平台未使用依赖告警；随 tray-icon 0.28 / muda 0.22，`MenuEvent::set_event_handler` 接收 `Arc<dyn Fn(MenuEvent) + Send + Sync>`，`os/tray.rs` 的菜单事件闭包以 `Arc::new` 包裹。

## 深入阅读

- [src/stores/AGENTS.md](src/stores/AGENTS.md) — `stores/` 子域路由（agent / replay / turns / session）
- [src/ui/AGENTS.md](src/ui/AGENTS.md) — `ui/` 域路由与各域视图细则
- [../desktop-host/AGENTS.md](../desktop-host/AGENTS.md) — 纯 Rust 宿主服务与 `MinimalAgent`
- [../../AGENTS.md](../../AGENTS.md) — 根导航与设计系统 / 验证规范
