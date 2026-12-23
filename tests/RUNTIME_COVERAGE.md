# 运行时与无头全链路覆盖清单

> 记录纯 Rust 宿主运行时、Browser Sidecar、集成测试目标与 `desktop_ipc_bridge` 无头全链路场景的实际覆盖范围。

## 1. Rust Crate 与集成测试目标

| 目标 | 类型 | 入口路径 | 核心验证内容 |
|---|---|---|---|
| `desktop-host` | `--lib` 单元测试（550+ 用例） | `crates/desktop-host/src/` | `services/*`（35 个领域模块）、`state/{submit,reload,session_coordinator,plugins,quota}`、`domain/*`、`browser_backend/*` |
| `perf_budgets` | 集成测试 | `crates/desktop-host/tests/perf_budgets.rs` | 500 条 Rollout 索引与 5k 行回放水合延迟上限 |
| `browser-ipc` | `--lib` 单元测试 | `crates/browser-ipc/src/` | 长度前缀 JSON IPC 协议（`IPC_PROTOCOL_VERSION`）与 SHM 三缓冲环（含超过 4K 帧的动态代际 `.g{N}.shm` 扩容） |
| `browser-host` | `--lib` + 集成测试 | `crates/browser-host/tests/ipc_shm.rs` | 独立进程 IPC 握手、测试帧推送、SHM 零拷贝读回与内部 CDP 请求 ID 过滤 |
| `remote-ipc` | `--lib` 单元测试 | `crates/remote-ipc/src/` | 远程 Sidecar 长度前缀 JSON IPC 协议帧、请求/响应编解码与 MCP 契约类型 |
| `remote-host` | `--lib` + 集成测试 | `crates/remote-host/src/` · `crates/remote-host/tests/ssh_askpass_exec.rs` | `zhuye-remote-host`（SSH/Askpass/Bootstrap/known_hosts、Tailscale 拓扑/WHOIS 鉴权/P2P HTTP+WS 服务端、`--mcp` 工具与双 Sidecar 隔离、跨平台特殊字符密码无损回传） |
| `gpui` | `--lib --features test-support` | `crates/gpui/src/` | 76 变体 `reduce_event` 全量回放、Store/控制器与 UI 行为端到端测试、帧预算 `perf_tests` |

---

## 2. `desktop_ipc_bridge` 无头网关全链路（`e2e-gateway`）

通过 `crates/desktop-host/examples/desktop_ipc_bridge/` 无头桥接真实 `zhuye_desktop_host::services::*` 与本地 `ScriptedGateway`（真实 reqwest HTTP/SSE，支持 OpenAI / Anthropic / Google 多方言），执行 `tests/live/desktop_e2e_run.py` 的 12 组 36 个零 token 场景：

| 场景模块 | 文件路径 | 覆盖能力 |
|---|---|---|
| 核心对话与模型 | `tests/live/desktop_e2e_scenarios/sc_interact.py` | 首发流式回复、多轮历史、模型切换与思考强度档位 |
| 上下文压缩 | `tests/live/desktop_e2e_scenarios/sc_compact.py` | 自动/手动压缩、上下文阈值与恢复 |
| Goal 模式 | `tests/live/desktop_e2e_scenarios/sc_goal.py` | `/goal` 目标生命周期、验证命令、无进度熔断与中途调整 |
| Plan 模式 | `tests/live/desktop_e2e_scenarios/sc_plan.py` | EnterPlan / PlanWrite / ExitPlan 与审批决策 |
| 多 Agent 编排 | `tests/live/desktop_e2e_scenarios/sc_orchestration.py` | 子代理派发、讨论轮次、DAG 流水线与团队执行 |
| 定时与调度 | `tests/live/desktop_e2e_scenarios/sc_schedule.py` | Cron 调度创建、列表、触发与取消 |
| 会话生命周期 | `tests/live/desktop_e2e_scenarios/sc_sessions.py` | 会话创建、重绑、切走保活、回退与归档 |
| 工作区与工具 | `tests/live/desktop_e2e_scenarios/sc_tools_ws.py` | 工作区切换、文件读写、检索与工具审批 |
| 安全与 Hook | `tests/live/desktop_e2e_scenarios/sc_guard_hooks.py` | PromptGuard、权限规则、Hook 生命周期回调 |
| 扩展与市场 | `tests/live/desktop_e2e_scenarios/sc_ext.py` | 插件配置、MCP/LSP 状态与技能重扫 |
| 可观测性与远端 | `tests/live/desktop_e2e_scenarios/sc_obs_remote.py` | Usage / Trace / Activity 查询与远端宿主配置读写 |
| 可靠性 | `tests/live/desktop_e2e_scenarios/sc_reliability.py` | 流中断恢复、故障退避与状态自愈 |

---

## 3. 原生窗口 E2E 与性能脚本

- **原生真窗口**（`tests/e2e/run.sh`）：macOS 通过 `macos_window_probe.swift` / `macos_ax_driver.swift` 验证 Metal 窗口存活与可访问性交互；Linux 使用 `xvfb-run`；Windows 使用隔离 `USERPROFILE` 验证原生 `zhuye-desktop.exe` 启动。
- **性能汇总入口**（`tests/performance.py`）：汇总冷启动探针、GPUI `perf_tests` 与 `desktop-host/tests/perf_budgets.rs` 指标。

参见：[COVERAGE.md](COVERAGE.md) · [README.md](README.md) · [PLAN.md](PLAN.md)
