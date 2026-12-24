# crates/gpui/src/ui/harness/ —— 应用外壳

> **何时读我**：修改标题栏、活动栏、命令面板、状态栏或收件箱浮层前读我；侧栏 / 弹窗 / 检查器 / Dock / 榜单 / 胶囊按下表下钻子域。

## 子域路由

| 子目录 | 职责 | 读哪篇 |
|---|---|---|
| `sidebar/` | 会话侧栏、工作区分组、会话实时同步 | [sidebar/AGENTS.md](sidebar/AGENTS.md) |
| `dialogs/` | 关于弹窗、外部会话导入向导、SSH 远程与 Tailscale 同账号设备工作区弹窗 | [dialogs/AGENTS.md](dialogs/AGENTS.md) |
| `inspector/` | 检查器与上下文窗口剖析（KPI / 硅晶核心 / 华夫矩阵） | [inspector/AGENTS.md](inspector/AGENTS.md) |
| `dock/` | 右侧 Dock 页签、启动器、计划页签、底部终端 | [dock/AGENTS.md](dock/AGENTS.md) |
| `leaderboards/` | 右侧栏能力榜单页签 | [leaderboards/AGENTS.md](leaderboards/AGENTS.md) |
| `todo_capsule/` | 会话右上角胶囊与悬浮状态面板 | [todo_capsule/AGENTS.md](todo_capsule/AGENTS.md) |

## 根层文件

- `TitleBar` 全部图标附 Tooltip 功能说明，无工作区时显示未选择工作区；macOS 左侧避让原生红绿灯，Windows/Linux 客户端装饰在右上角贴边渲染 `window_controls`（最小化 / 最大化-还原 / 关闭三键）并监听窗口最大化状态同步图标
- 右侧集成 `titlebar-settings` 设置入口且拖拽区支持系统习惯双击缩放最大化（Windows 由原生 `HTCAPTION` 双击双向切换）
- `ActivityBar`
- `CommandPalette`（含 `ses.import` `palette.item.goImport`、`goSandbox`/`goTraces` 与 `dock.leaderboards` 入口，并按 `ShellUiStore.active_plugins` 动态过滤 `nav.remote` 等插件专属命令，同时注入 `PluginUiStore` 中 `command_palette` 插槽提示）
- `StatusBar`（同步渲染桌面插件动态状态芯片与 `PluginUiStore` 中 `status_bar` 插槽提示，上限 3 项）
- `inbox_overlay` 可交互 Agent Inbox 浮层（支持 全部 / 待处理 / 通知 筛选、风险色标、就地批准/拒绝与跳转会话）；`palette_catalog` 命令面板条目目录；`window_controls` 跨平台标题栏右侧系统三键；`titlebar_tests` / `ux_polish_tests` / `menu_actions_tests` 跨子域回归

## 本层契约

- 颜色 / 圆角 / 字号 / 间距一律消费 `theme::tokens::ZhuyeTheme` 与 `ui/primitives` 原语，禁止硬编码 `rgb(...)` / `rgba(...)`；全部 `.rs` 文件 ≤ 500 行、注释一律中文（根契约见 [../../../../../AGENTS.md](../../../../../AGENTS.md)）。
- **再导出垫片是临时物**：`harness/mod.rs` 保留 `pub use <子域>::<模块>`（或私有 `use`）让 `harness::<模块>` 旧路径继续可用；外部调用方（`ui/tests.rs`、`ui/wave3_tests.rs`、`conversation/chat_*`、`settings/sections/mod.rs`、`input/pickers/workspace_picker.rs`、`perf_tests.rs`）迁到 `harness::<子域>::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — `ui/` 路由篇与跨域契约
- [../../../AGENTS.md](../../../AGENTS.md) — `crates/gpui` 层定位、`stores` / `theme` / `i18n` 契约
