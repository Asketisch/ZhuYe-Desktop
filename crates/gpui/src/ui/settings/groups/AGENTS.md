# crates/gpui/src/ui/settings/groups/ —— 模型组页签与凭据授权

> **何时读我**：修改设置页「模型组」：预设列表、详情与变体、凭据池与网页登录授权弹窗、远端模型拉取前读我。

## 核心文件导航

- `GroupsSectionView` 与 `groups_*`
- `groups_variants`
- `groups_credentials`・`groups_credentials_ops`
- `groups_auth_modal`・`groups_auth_modal_views`
- `groups_ops_remote`
- `groups_auth_tests`
- `groups_presets` 按品牌单卡聚合为 18 项两栏列表含 GitHub Copilot 与 Cursor、顶部按需挂载非空 `promo_slots` 广告位且无广告时零占高隐藏
- `groups_variants` 在详情页按品牌展示国内/海外或接入节点与方案分段选项卡并联动 `OpenCode` 协议路径，区域切换经 `pick_variant_for_region(..., this.api_format)` 保持当前协议
- `groups_ops` 的「API 格式」下拉经 `supported_formats_for` 按所选平台实际端点过滤（如 GLM 无 Gemini / Ollama），自定义代理 URL 或自定义供应商时放开全量；快照存 `GroupsSectionView.format_options`
- `groups_credentials` 与 `groups_auth_modal` 提供智谱/StepFun/MiniMax/小米 MiMo/Cursor/ChatGPT/GitHub Copilot/OpenRouter 网页登录授权弹窗、Device Code 与回调粘贴兜底及多账号凭据池优先切换/配额探测/删除
- `groups_ops_remote` 走 `list_group_models` / `test_group_connection` 动态解析 OAuth 与 `secret://`
- `groups_picker_tests`

## 本层契约

- 颜色 / 圆角 / 字号 / 间距一律消费 `theme::tokens::ZhuyeTheme` 与 `ui/primitives` 原语，禁止硬编码 `rgb(...)` / `rgba(...)`；全部 `.rs` 文件 ≤ 800 行、注释一律中文。
- 本子域模块经 `settings/mod.rs` 的 `pub use` 垫片仍可用旧路径 `settings::<模块>`；调用方迁到 `settings::groups::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — `settings/` 路由篇
- [../../AGENTS.md](../../AGENTS.md) — `ui/` 路由篇与跨域契约
