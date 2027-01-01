# crates/gpui/src/ui/harness/inspector/ —— 右侧检查器与上下文窗口剖析

> **何时读我**：修改检查器、上下文窗口剖析卡片（KPI / 硅晶核心沙盘 / 华夫矩阵）或检查器 Git 视图前读我。

## 核心文件导航

- `Inspector` 与 `inspector_ctx*`（`inspector_ctx` / `inspector_ctx_kpis` / `inspector_ctx_data` / `inspector_ctx_extract` / `inspector_ctx_turns` / `inspector_ctx_layout` / `inspector_ctx_map` / `inspector_ctx_die`・`inspector_ctx_die_data`・`inspector_ctx_die_math`・`inspector_ctx_die_paint`・`inspector_ctx_die_hud`・`inspector_ctx_die_tests` / `inspector_ctx_waffle` / `inspector_ctx_legend` / `inspector_ctx_contents` / `inspector_ctx_tests`，订阅 `AgentStoreHandle` 与 `ShellUiHandle` 并在变更处缓存 `CtxWindowData` 免去悬停全量克隆，提供「上下文窗口」交互式剖析卡片含已计数/估算/进行中状态、已用上下文与提示词缓存双 KPI、3D 硅晶核心体块沙盘（独立 `SiliconDieView` 实体隔离 120Hz 原生阻尼弹簧且静止 0 FPS 零功耗、合批纳米单元阵列、基板线性容量总线与 85% 警戒刻度、KV-Cache 前缀护盾光环、拖拽旋转与双向悬停抬升光束）+ 400 格华夫矩阵双视图切换、分类筛选明细与「本会话」火花折线图，以及溢出定位工件 `inspector.spillsTitle` 卡片（`list_session_spills`）、当前会话/模型用量摘要与 Todo 清单）；`inspector_git` + `render` 在「变更」页签展示每文件 `+added`/`−removed` 红删绿增统计、默认全部折叠并支持单文件点击内联展开虚拟化 `Diff`（无工作区时保持为空）。`workspace_rev` 抬升时仅在激活工作区路径实际变化后清空并重拉 Git；会话列表刷新导致的同路径 rev 递增须保留已加载或在途结果。异步回写用 `path_str_eq` 对齐路径，过期结果丢弃后若检查器仍可见则按新路径重拉

## 本层契约

- 颜色 / 圆角 / 字号 / 间距一律消费 `theme::tokens::ZhuyeTheme` 与 `ui/primitives` 原语，禁止硬编码 `rgb(...)` / `rgba(...)`；全部 `.rs` 文件 ≤ 800 行、注释一律中文。
- 本子域模块经 `harness/mod.rs` 的 `pub use inspector::…` 垫片仍可用旧路径 `harness::<模块>` 访问；调用方迁到 `harness::inspector::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — `harness/` 路由篇
- [../../AGENTS.md](../../AGENTS.md) — `ui/` 路由篇与跨域契约
