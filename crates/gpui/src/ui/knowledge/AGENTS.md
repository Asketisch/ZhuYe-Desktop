# crates/gpui/src/ui/knowledge/ —— 知识 / 记忆 / 模型 / MCP / 市场页签

> **何时读我**：修改记忆、模型组、提示词预设、MCP、扩展中心（技能 / 插件 / Marketplace）或权限页签前读我。

## 核心文件导航

- `MemoryPageView` 记忆（展示 `source_session` / `read_count` 溯源统计徽章）与只读会话笔记与偏好审批页签（`memory_preferences` 接受 / 拒绝 / 忘记模型经 preference 工具观察的 pending 偏好）
- `ModelsPageView` 模型组与推理深度（监听 `NavState::model_config_rev` 实时同步刷新）
- `PromptsPageView` 预设与生效区段
- `McpPageView` 服务/目录（内置文件系统已原生集成）/资源与提示词（含插件自带 MCP 服务）+ HTTP MCP OAuth 2.1 + PKCE 登录撤销 UI（`mcp_oauth_ui`）
- `MarketplacePageView` + `marketplace_page_tabs` + `marketplace_release_ops` + `marketplace_candidates`（候选技能隔离审核晋升/拒绝队列）+ `release_plugins_card` & `distill_model_box`（官方 5 款 Release 二进制插件按当前平台/多架构支持矩阵与包格式展示、镜像加速下载、缺包/不支持区分提示及 `memory-distill` `LFM2.5-350M-GGUF` 端侧模型下载绑定）+ `browser_runtime_card`（只读内置 CEF OSR 状态卡片，区分内置零拷贝 OSR 就绪与裸开发 Chrome CDP 回退）+ `playwright_cli_card`（Playwright CLI + Skill 同步及 Chromium/Firefox/WebKit 按需内核管理）+ `code_search_card`（持久化代码索引检索 `code-search` 卡片：Remote / Local `coidx` / Degraded 模式状态、一键安装与 `--mcp-code-search` 绑定、`coidx` 工具链目录绑定、`[plugins.config.code-search]` 配置跳转与 `/code-search` 预填）+ `skills_tab` + `plugins_tab` + `plugin_profile_card` + `plugin_config_form`（Skills + `skills.sh` 加速 + `Standard` / `Pure` 插件预设切换卡与实时 `PluginsConfigured` 能力摘要、Bundled 23 内置门控插件含 `inactive_reason` 状态徽章与说明 Tooltip（区分运行中/待配置配额/待配密钥/待建会话/按需待命/未激活）与 `[plugins.config]`/`user_config` 动态表单 + 文件/目录选择、`PluginUiHints`、Installed Plugins 含 `bin/<triple>/` 多架构与宿主兼容性徽标，以及离线 `.tar.gz`/`.tgz`/`.zip`/目录导入）+ `marketplace_tab`（Marketplace 添加/移除/刷新与 GitHub Topic 发现）
- `PermissionsPageView`（权限规则列表与新增表单支持可选 `resource_glob` / Guard 统计 / 安全审计）

## 本层契约

- 颜色 / 圆角 / 字号 / 间距一律消费 `theme::tokens::ZhuyeTheme` 与 `ui/primitives` 原语，禁止硬编码 `rgb(...)` / `rgba(...)`；全部 `.rs` 文件 ≤ 500 行、注释一律中文（根契约见 [../../../../../AGENTS.md](../../../../../AGENTS.md)）。

## 子目录路由

| 子目录 | 职责 | 读哪篇 |
|---|---|---|
| `mcp/` | MCP 页签与 OAuth 登录 | [mcp/AGENTS.md](mcp/AGENTS.md) |
| `memory/` | 记忆与偏好审批页签 | [memory/AGENTS.md](memory/AGENTS.md) |
| `models_prompts/` | 模型与提示词页签 | [models_prompts/AGENTS.md](models_prompts/AGENTS.md) |
| `marketplace/` | 市场页与候选技能审核 | [marketplace/AGENTS.md](marketplace/AGENTS.md) |
| `extensions/` | 扩展中心卡片与插件页签 | [extensions/AGENTS.md](extensions/AGENTS.md) |

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — `ui/` 路由篇与跨域契约
- [../../../AGENTS.md](../../../AGENTS.md) — `crates/gpui` 层定位、`stores` / `theme` / `i18n` 契约
