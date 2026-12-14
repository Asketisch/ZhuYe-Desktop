# crates/gpui/src/ui/settings/ —— 设置页与智能路由

> **何时读我**：修改设置页各分区、模型组与凭据授权弹窗、内置提示词预览、智能路由工作台或模型弹窗前读我。

## 核心文件导航

- `SettingsView` + `settings_ops` 异步宿主加载/保存与全高自适应右栏双栏设置（常规页集成外部会话导入触发卡 `set-open-import`、行为页新增 `sections_ast` Tree-sitter 24 语言卡片及 `tool-defer`/`read_before_edit`/`cache_warming`/`tool_results`、`[model_discovery].tos_avoid` 免费池隐私避险与运行优化门控卡、输出脱敏开关（未表态时显示「开」，与运行时 `[sanitize]` 默认开启同口径）与 `.git` 写保护三态开关（`[sandbox].protect_git`：`beh-git-auto`/`beh-git-lock`/`beh-git-allow`））
- `GroupsSectionView` 与 `groups_*`
- `groups_variants`
- `groups_credentials`・`groups_credentials_ops`
- `groups_auth_modal`・`groups_auth_modal_views`
- `groups_ops_remote`
- `groups_auth_tests`
- `routing_state`（纯 UI 状态与宿主 `services::models::editor`、`services::auth` 领域委托；`groups_presets` 按品牌单卡聚合为 18 项两栏列表含 GitHub Copilot 与 Cursor、顶部按需挂载非空 `promo_slots` 广告位且无广告时零占高隐藏；`groups_variants` 在详情页按品牌展示国内/海外或接入节点与方案分段选项卡并联动 `OpenCode` 协议路径；`groups_credentials` 与 `groups_auth_modal` 提供智谱/StepFun/MiniMax/小米 MiMo/Cursor/ChatGPT/GitHub Copilot/OpenRouter 网页登录授权弹窗、Device Code 与回调粘贴兜底及多账号凭据池优先切换/配额探测/删除；`groups_ops_remote` 走 `list_group_models` / `test_group_connection` 动态解析 OAuth 与 `secret://`）/ `prompts_preview`（`prompts_preview` / `prompts_preview_catalog` / `prompts_preview_detail` / `prompts_preview_tests`，设置页「内置提示词」全高两栏预览：左栏检索目录树与生效高亮、右栏「仅本方案定制/全部合并」与 `tool.*` 工具说明切换、Markdown 正文浏览及一键复制）/ `routing_panel`（左侧「智能路由 Model Routing」工作台支持 `model-routing`/`smart-switch`/多凭据策略 `Sticky`·`Rotate`·`Usage`·`ExpiryFirst`/`intent_routing` 意图分流/`CircuitBreaker` 实时熔断监控与复位/`TierRouter`/`[routing.main.complexity]`/`fallbacks`）/ `model_dialog`/`model_dialog_fetched`（提供方远端模型拉取・标注 `tos_sensitive` 合规标识・筛选选中并自动回填默认能力与推理档位）/ `groups_picker_tests`/`provider_icons`（含 `copilot.svg` 与 `cursor.svg`）
- 独立拆分「子智能体/自动化/知识库」且在行为页开放「沙箱设置」「调用追踪」入口
- 在 Agent 分组开放全高「远程接入 (`remote`)」入口
- 关于菜单弹窗（`AboutDialog`）
- 模型/推理循环快捷键及「更新」卡片 `openRelease` 跳转与高级 TOML 参数解释

## 本层契约

- 颜色 / 圆角 / 字号 / 间距一律消费 `theme::tokens::ZhuyeTheme` 与 `ui/primitives` 原语，禁止硬编码 `rgb(...)` / `rgba(...)`；全部 `.rs` 文件 ≤ 500 行、注释一律中文（根契约见 [../../../../../AGENTS.md](../../../../../AGENTS.md)）。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — `ui/` 路由篇与跨域契约
- [../../../AGENTS.md](../../../AGENTS.md) — `crates/gpui` 层定位、`stores` / `theme` / `i18n` 契约
