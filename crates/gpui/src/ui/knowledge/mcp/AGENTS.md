# crates/gpui/src/ui/knowledge/mcp/ —— MCP 页签与 OAuth 登录

> **何时读我**：修改 MCP 服务 / 目录 / 资源页签或 HTTP MCP OAuth 登录撤销界面前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `mcp_oauth_ui.rs` | HTTP MCP Server PKCE OAuth 登录面板状态与操作辅助。 |
| `mcp_page.rs` | MCP 服务配置管理、离线精选目录一键添加与 Live Resources/Prompts 浏览器。 |
| `mcp_tabs.rs` | MCP 服务新增表单与 Servers / Catalog / Resources 标签页渲染（从 `mcp_page.rs` 拆出，守 500 行预算）。 |
| `mod.rs` | mcp 子域。 |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 父模块 `mod.rs` 保留 `use mcp::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::mcp::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
