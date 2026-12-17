# crates/gpui/src/ui/knowledge/marketplace/ —— 市场页与候选技能审核

> **何时读我**：修改 Marketplace 页、发布插件操作或候选技能审核队列前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `marketplace_candidates.rs` | 扩展中心候选技能隔离审批队列与 `PluginUiHints` 动态插槽卡片。 |
| `marketplace_ops.rs` | 扩展中心宿主异步操作（刷新列表、skills.sh 检索/安装/重扫、插件启停/卸载与 Marketplace 浏览安装）。 |
| `marketplace_page.rs` | Skills / Plugins / Marketplace 统一扩展中心（支持独立 `/marketplace` 与设置内嵌 Tab）。 |
| `marketplace_page_tabs.rs` | `MarketplacePageView` 「Plugins」与「Marketplaces」标签页组装渲染，维持主文件 <= 500 行。 |
| `marketplace_plugin_cfg.rs` | 插件动态 `[plugins.config]` 表单展开、布尔草稿与保存热重载操作。 |
| `marketplace_release_ops.rs` | 扩展中心官方插件下载加速、GGUF 模型下载、归档安装与 Marketplace 管理异步操作。 |
| `marketplace_tab.rs` | 插件 Marketplace 浏览、添加/移除/刷新与 GitHub Topic 发现页签。 |
| `mod.rs` | marketplace 子域。 |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 父模块 `mod.rs` 保留 `use marketplace::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::marketplace::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
