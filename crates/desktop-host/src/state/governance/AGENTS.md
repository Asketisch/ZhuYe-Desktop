# crates/desktop-host/src/state/governance/ —— 权限与沙箱落点

> **何时读我**：修改权限层装配、OS 沙箱落点或 GUI 附加可写目录前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `effort.rs` | 每会话思考强度（effort）固定槽与未建绑占位存取（与 `governance/permissions.rs` 对称）。 |
| `mod.rs` | governance 子域。 |
| `permissions.rs` | 权限层装配 —— 与 CLI(`zhuye-exec` 的 `apply_permission_layers`)同构。 |
| `sandbox.rs` | OS 沙箱策略在桌面端的落点。 |
| `sandbox_writable.rs` | GUI 附加沙箱可写目录的并入逻辑(纯函数,便于单测绑定语义)。 |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 父模块 `state.rs` 保留 `use governance::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::governance::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
