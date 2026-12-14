# crates/gpui/src/ui/input/submit/ —— 提交通路与斜杠命令

> **何时读我**：修改输入提交流程、斜杠命令解析与浮层、粘贴附件、计划 / Worktree 提交前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `composer_paste_tests.rs` | Composer 剪贴板图片粘贴单元测试与无头 GPUI 交互回归测试。 |
| `composer_submit.rs` | Composer 提交流程、草稿同步、附件暂存与工作区文件触发器辅助方法。 |
| `mod.rs` | submit 子域。 |
| `paste.rs` | Composer 剪贴板粘贴编排与图片转码（原生图像 / TIFF 转 PNG / 文件路径 / macOS 图文兜底）。 |
| `slash.rs` | 斜杠命令注册表与前端直达命令执行器。 |
| `slash_popup.rs` | `/` 斜杠命令补全过滤与浮层渲染（合并内置命令、已挂载插件命令及用户 commands 目录命令）。 |
| `slash_prompt_tests.rs` | 斜杠 `Tab` 补全、提示词级联弹层独立滚动、`/plan` 附带图片自动切换计划模式、以及编辑历史消息先回退再重发回归测试。 |
| `submit_plan.rs` | Composer 纯提交决策核心（无 GPUI 上下文依赖，支持完整矩阵单元测试）。 |
| `worktree_submit.rs` | 勾选 Worktree 时延迟发起任务的异步创建与会话绑定流。 |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 父模块 `mod.rs` 保留 `use submit::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::submit::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
