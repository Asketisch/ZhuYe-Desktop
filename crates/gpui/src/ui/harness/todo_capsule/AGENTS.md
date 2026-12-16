# crates/gpui/src/ui/harness/todo_capsule/ —— 会话胶囊与悬浮状态面板

> **何时读我**：修改会话右上角后台进程 / Todo / 目标 / 计划胶囊或其悬浮状态面板前读我。

## 核心文件导航

- `todo_capsule/mod.rs`（经 `#[path]` 挂载同目录 `todo_capsule_bg` / `todo_capsule_modes` / `todo_capsule_sections` / `todo_capsule_items`）・`todo_capsule_tests` 会话右上角后台进程/Todo/目标（含暂停/受阻态 Goal 一键恢复与放弃）/计划胶囊（运行态附带 `with_running_capsule_glow` 外圈呼吸发光环）
- 工作区面板切换开关（`chat-capsule-toggle`）及锚定右上角可分节折叠/全部折叠/按钮与 Esc 收起隐藏的悬浮状态面板（内置「后台进程」紧凑启停与清除分节，状态持久化至 `PersistedShellUi::capsule_open`）

## 本层契约

- 颜色 / 圆角 / 字号 / 间距一律消费 `theme::tokens::ZhuyeTheme` 与 `ui/primitives` 原语，禁止硬编码 `rgb(...)` / `rgba(...)`；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 本子域模块经 `harness/mod.rs` 的 `pub use todo_capsule::…` 垫片仍可用旧路径 `harness::<模块>` 访问；调用方迁到 `harness::todo_capsule::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — `harness/` 路由篇
- [../../AGENTS.md](../../AGENTS.md) — `ui/` 路由篇与跨域契约
