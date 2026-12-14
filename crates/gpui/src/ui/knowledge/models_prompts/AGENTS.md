# crates/gpui/src/ui/knowledge/models_prompts/ —— 模型与提示词页签

> **何时读我**：修改模型组 / 推理深度页或提示词预设页前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `mod.rs` | models_prompts 子域。 |
| `models_page.rs` | 模型概览、模型组快速切换、单模型能力标签与 Reasoning Effort 选择页。 |
| `models_prompts_tests.rs` | `ModelsPageView`（`NavRoute::Models`）与 `PromptsPageView`（`NavRoute::Prompts`）端到端测试。 |
| `prompts_page.rs` | 快捷提示词模板库与当前模型实际生效 System Prompt 查看器（`/prompts`）。 |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 父模块 `mod.rs` 保留 `use models_prompts::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::models_prompts::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
