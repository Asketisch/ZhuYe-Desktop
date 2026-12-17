# crates/gpui/src/ui/settings/sections/ —— 设置分区卡片

> **何时读我**：修改设置页各分区卡片的序列化 / 校验、Agent 行为分区或 Tree-sitter 语言卡片前读我。

## 核心文件导航

- `sections`（分区卡片、更新与 `gh-proxy` 镜像加速预设及 `serialize_and_validate_cfg` 序列化校验入口）・`sections_agent`（Agent / 行为分区）・`sections_ast`（Tree-sitter 24 语言卡片，细节见上级篇 `SettingsView` 条目）

## 本层契约

- 颜色 / 圆角 / 字号 / 间距一律消费 `theme::tokens::ZhuyeTheme` 与 `ui/primitives` 原语，禁止硬编码 `rgb(...)` / `rgba(...)`；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 本子域模块经 `settings/mod.rs` 的 `pub use` 垫片仍可用旧路径 `settings::<模块>`；调用方迁到 `settings::sections::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — `settings/` 路由篇
- [../../AGENTS.md](../../AGENTS.md) — `ui/` 路由篇与跨域契约
