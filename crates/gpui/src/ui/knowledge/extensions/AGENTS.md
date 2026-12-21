# crates/gpui/src/ui/knowledge/extensions/ —— 扩展中心卡片与插件页签

> **何时读我**：修改扩展中心卡片（浏览器运行时 / Playwright / 蒸馏模型 / 远程协同）、技能页签或插件配置表单前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `browser_runtime_card.rs` | 扩展中心「内置浏览器引擎（CEF OSR）」只读就绪状态卡片。 |
| `distill_model_box.rs` | 记忆蒸馏插件（`memory-distill`）配套端侧 GGUF 模型下载条与下载进度格式化工具。 |
| `mod.rs` | extensions 子域。 |
| `playwright_cli_card.rs` | 扩展中心「Playwright CLI（@playwright/cli + 官方 Skill + 多内核）」协同安装管理卡片。 |
| `plugin_config_form.rs` | 插件 `user_config` 动态配置表单（支持布尔开关、文本/数值输入与文件/目录原生选择器）。 |
| `plugin_profile_card.rs` | 扩展中心「插件」页的 `PluginProfile`（`Standard` / `Pure`）装配预设卡片与实时能力摘要。 |
| `plugin_wasm_card.rs` | 扩展中心「插件」页默认折叠的 `[plugins.wasm]` 安全策略卡片（Ed25519 验签模式 / HTTP 白名单 / KV 持久化配额）。 |
| `plugins_tab.rs` | 扩展中心「插件」页签渲染：内置门控插件（Bundled）+ 已安装磁盘插件 + `user_config` 表单。 |
| `plugins_tests.rs` | 扩展中心「插件」页签与插件驱动 UI 动态显隐（Settings / Palette / Marketplace）无头测试。 |
| `release_plugins_card.rs` | 扩展中心「官方二进制插件与端侧 GGUF 模型」下载及多路加速区（支持镜像切换、断点续传进度与 SHA-256 校验）。 |
| `remote_connect_card.rs` | `remote-connect` 可选远程协同扩展卡片（Extension Center）与 GitHub Release / 本地构建安装、启停及卸载动作。 |
| `remote_connect_card_tests.rs` | `remote_connect_card` 在未安装、已安装禁用、已安装启用运行中三种状态下的渲染回归测试。 |
| `skills_tab.rs` | Skills / Market 扩展标签页渲染（从 `marketplace_page.rs` 拆出，守 500 行预算）。 |
| `visibility_tests.rs` | 插件驱动 UI 动态显隐（Settings / Palette）与真实安装/启停集成无头测试。 |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 父模块 `mod.rs` 保留 `use extensions::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::extensions::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
