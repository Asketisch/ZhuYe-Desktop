# crates/gpui/src/ui/input/pickers/ —— 选择器与弹层

> **何时读我**：修改模型 / 权限 / 工作区 / 提示词选择器、完全访问确认弹窗或上下文容量光圈前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `context_pill.rs` | Composer 底栏模型左侧的上下文窗口剩余容量指示器。 |
| `full_access_dialog.rs` | 「完全访问（FullAccess）」权限安全确认弹窗与风险勾选护栏。 |
| `mod.rs` | Composer 顶部上下文条与底栏选择器胶囊行状态实体。 |
| `picker_popups.rs` | Composer 选择器弹出面板（工作区列表 / Git 分支 / 权限模式 / 模型组 / 思考深度 / Prompt 预设）。模型与思考强度切换均经 `HostRuntime::spawn_agent` 交给宿主：`set_model` / `set_effort` 返回 `Err` 时以 Error Toast 提示，不再静默（宿主持锁卡死时 Op 会排队而非报错，此时界面保持原值属预期）。 |
| `prompt_picker_popup.rs` | Composer 提示词选择器弹出列表视图（一级厂商树在左，二级模型提示词在右）。 |
| `prompt_picker_state.rs` | Composer 提示词选择器的状态读取、目录聚合、层去重与选中派发逻辑。 |
| `workspace_picker.rs` | Composer 顶部工作区选择器行构建（无工作区 / 已有本地或远端工作区 / 打开本地文件夹 / 连接 SSH 远程工作区 / 浏览 Tailscale 同账号设备）。 |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 父模块 `mod.rs` 保留 `use pickers::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::pickers::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
