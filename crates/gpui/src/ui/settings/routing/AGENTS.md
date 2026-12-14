# crates/gpui/src/ui/settings/routing/ —— 智能路由工作台

> **何时读我**：修改智能路由（`model-routing`、熔断监控、意图分流）面板与其 UI 状态前读我。

## 核心文件导航

- `routing_state`（纯 UI 状态与宿主 `services::models::editor`、`services::auth` 领域委托）
- `routing_panel`（左侧「智能路由 Model Routing」工作台支持 `model-routing`/`smart-switch`/多凭据策略 `Sticky`·`Rotate`·`Usage`·`ExpiryFirst`/`intent_routing` 意图分流/`CircuitBreaker` 实时熔断监控与复位/`TierRouter`/`[routing.main.complexity]`/`fallbacks`）

## 本层契约

- 颜色 / 圆角 / 字号 / 间距一律消费 `theme::tokens::ZhuyeTheme` 与 `ui/primitives` 原语，禁止硬编码 `rgb(...)` / `rgba(...)`；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 本子域模块经 `settings/mod.rs` 的 `pub use` 垫片仍可用旧路径 `settings::<模块>`；调用方迁到 `settings::routing::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — `settings/` 路由篇
- [../../AGENTS.md](../../AGENTS.md) — `ui/` 路由篇与跨域契约
