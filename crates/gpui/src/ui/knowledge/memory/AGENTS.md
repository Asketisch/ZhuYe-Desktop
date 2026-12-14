# crates/gpui/src/ui/knowledge/memory/ —— 记忆与偏好审批页签

> **何时读我**：修改记忆页、会话笔记或偏好审批（pending / accept / reject / forget）界面前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `memory_notes.rs` | 记忆页附属子视图：新增表单与只读会话笔记列表（从 `memory_page.rs` 拆出，守 500 行预算）。 |
| `memory_ops.rs` | 持久化记忆条目与只读会话笔记的宿主异步加载与增删改操作。 |
| `memory_page.rs` | 持久化记忆（user/project scopes）管理与只读会话笔记浏览视图（可供 `/memory` 与 Settings 复用）。 |
| `memory_preferences.rs` | 用户偏好审批的渲染与操作 —— Memory 页「偏好」页签。 |
| `mod.rs` | memory 子域。 |
| `preferences_tests.rs` | Memory 页「偏好」页签的无头 UI 测试:pending 条目渲染审批按钮,点击 |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 父模块 `mod.rs` 保留 `use memory::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::memory::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
