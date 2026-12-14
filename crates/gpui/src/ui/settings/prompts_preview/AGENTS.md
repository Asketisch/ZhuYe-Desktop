# crates/gpui/src/ui/settings/prompts_preview/ —— 内置提示词预览

> **何时读我**：修改设置页「内置提示词」两栏预览前读我。

## 核心文件导航

- `prompts_preview`（`prompts_preview` / `prompts_preview_catalog` / `prompts_preview_detail` / `prompts_preview_tests`，设置页「内置提示词」全高两栏预览：左栏检索目录树与生效高亮、右栏「仅本方案定制/全部合并」与 `tool.*` 工具说明切换、Markdown 正文浏览及一键复制）

## 本层契约

- 颜色 / 圆角 / 字号 / 间距一律消费 `theme::tokens::ZhuyeTheme` 与 `ui/primitives` 原语，禁止硬编码 `rgb(...)` / `rgba(...)`；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 本子域模块经 `settings/mod.rs` 的 `pub use` 垫片仍可用旧路径 `settings::<模块>`；调用方迁到 `settings::prompts_preview::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — `settings/` 路由篇
- [../../AGENTS.md](../../AGENTS.md) — `ui/` 路由篇与跨域契约
