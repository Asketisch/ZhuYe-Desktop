# crates/gpui/src/ui/settings/model_dialog/ —— 模型弹窗

> **何时读我**：修改模型添加 / 编辑弹窗（提供方远端模型拉取、能力与推理档位回填）前读我。

## 核心文件导航

- `model_dialog`/`model_dialog_fetched`（提供方远端模型拉取・标注 `tos_sensitive` 合规标识・筛选选中并自动回填默认能力与推理档位）

## 本层契约

- 颜色 / 圆角 / 字号 / 间距一律消费 `theme::tokens::ZhuyeTheme` 与 `ui/primitives` 原语，禁止硬编码 `rgb(...)` / `rgba(...)`；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 本子域模块经 `settings/mod.rs` 的 `pub use` 垫片仍可用旧路径 `settings::<模块>`；调用方迁到 `settings::model_dialog::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — `settings/` 路由篇
- [../../AGENTS.md](../../AGENTS.md) — `ui/` 路由篇与跨域契约
