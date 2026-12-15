# crates/gpui/src/ui/harness/leaderboards/ —— 能力榜单页签

> **何时读我**：修改右侧栏「榜单」页签（Pareto 前沿图、输入比例滑块、综合能力榜单）前读我。

## 核心文件导航

- `LeaderboardsView`（`leaderboards` / `leaderboards_chart` / `leaderboards_chart_labels` / `leaderboards_chart_paint` / `leaderboards_derive` / `leaderboards_detail` / `leaderboards_list` / `leaderboards_tests`，`DockTabKind::Leaderboards` 右侧栏独立页签，直接消费托管函数 `get_leaderboards_snapshot(force)`，展示 `log(1+cost)` 能力/调用成本 Pareto 最优前沿折线图（含散点、厂商圆角图标、无重叠模型标签与 `zhuye.info/leaderboards` 官网指引）、输入比例滑块与自研综合能力前 50 名交互榜单）

## 本层契约

- 颜色 / 圆角 / 字号 / 间距一律消费 `theme::tokens::ZhuyeTheme` 与 `ui/primitives` 原语，禁止硬编码 `rgb(...)` / `rgba(...)`；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 本子域模块经 `harness/mod.rs` 的 `pub use leaderboards::…` 垫片仍可用旧路径 `harness::<模块>` 访问；调用方迁到 `harness::leaderboards::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — `harness/` 路由篇
- [../../AGENTS.md](../../AGENTS.md) — `ui/` 路由篇与跨域契约
