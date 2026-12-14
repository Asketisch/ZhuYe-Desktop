# crates/desktop-host/src/browser_backend/actuator/ —— 浏览器 Actuator 与事件

> **何时读我**：修改 BrowserActuator、诊断事件与多标签管理前读我。

## 核心文件导航

| 文件 | 职责（取自文件首行文档注释） |
|---|---|
| `actuator_diag.rs` | `BrowserActuator` 诊断缓冲（Console/Network/OOPIF/Fetch Route）查询与事件归约辅助模块。 |
| `actuator_events.rs` | `BrowserActuator` 的快照构建、事件流消费、诊断缓存与状态广播逻辑。 |
| `actuator_tabs.rs` | `BrowserActuator` 的多标签页管理、`USER_TAKEOVER` / `USER_STOP` 接管与停泊/关闭方法。 |
| `actuator_tests.rs` | `BrowserActuator`、模拟引擎多标签页生命周期、租约抢占、`USER_TAKEOVER` 中止与原生工具风险策略单测。 |
| `mod.rs` | `BrowserActuator` —— 多标签页生命周期、Session Lease、`USER_TAKEOVER` / `USER_STOP` 仲裁、 |

## 本层契约

- 沿用上级篇契约（见 [../AGENTS.md](../AGENTS.md)）；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 父模块 `browser_backend.rs` 保留 `use actuator::…` 再导出垫片，使 `<父模块>::<模块>` 旧路径继续可用；调用方迁到 `<父模块>::actuator::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — 上级篇
