# 运行时与无头全链路覆盖清单

> 记录纯 Rust 宿主运行时、Browser Sidecar、集成测试目标与 `desktop_ipc_bridge` 无头全链路场景的实际覆盖范围。Agent 使用路径是否齐全，以 [AGENT_USAGE.md](AGENT_USAGE.md) 为准。

## 1. Rust Crate 与集成测试目标

| 目标 | 类型 | 入口路径 | 核心验证内容 |
|---|---|---|---|
| `desktop-host` | `--lib` 单元测试 | `crates/desktop-host/src/` | `services/*`、`state/{submit,reload,session_coordinator,plugins,quota}`、`domain/*`、`browser_backend/*` |
| `perf_budgets` | 集成测试 | `crates/desktop-host/tests/perf_budgets.rs` | 500 条 Rollout 索引与 5k 行回放水合延迟上限 |
| `browser-ipc` | `--lib` 单元测试 | `crates/browser-ipc/src/` | 长度前缀 JSON IPC 协议（`IPC_PROTOCOL_VERSION`）与 SHM 三缓冲环（含超过 4K 帧的动态代际 `.g{N}.shm` 扩容） |
| `browser-host` | `--lib` + 集成测试 | `crates/browser-host/tests/ipc_shm.rs` | 独立进程 IPC 握手、测试帧推送、SHM 零拷贝读回与内部 CDP 请求 ID 过滤 |
| `remote-ipc` | `--lib` 单元测试 | `crates/remote-ipc/src/` | 远程 Sidecar 长度前缀 JSON IPC 协议帧、请求/响应编解码与 MCP 契约类型 |
| `remote-host` | `--lib` + 集成测试 | `crates/remote-host/src/` · `crates/remote-host/tests/ssh_askpass_exec.rs` | `zhuye-remote-host`（SSH/Askpass/Bootstrap/known_hosts、Tailscale 拓扑/WHOIS 鉴权/P2P HTTP+WS 服务端、`--mcp` 工具与双 Sidecar 隔离、跨平台特殊字符密码无损回传） |
| `gpui` | `--lib --features test-support` | `crates/gpui/src/` | 76 变体 `reduce_event` 全量回放、Store/控制器与 UI 行为测试、`ui/fullstack` 带生产事件泵的界面用例、帧预算 `perf_tests` |

---

## 2. `desktop_ipc_bridge` 无头网关全链路（`e2e-gateway`）

通过 `crates/desktop-host/examples/desktop_ipc_bridge/` 无头桥接真实 `zhuye_desktop_host::services::*` 与桌面侧 `DesktopScriptedGateway`（真实 reqwest HTTP/SSE，默认严格请求校验，支持 OpenAI / Anthropic / Google 多方言），执行 `tests/live/desktop_e2e_run.py` 的场景。场景分组以 `tests/live/desktop_e2e_scenarios/__init__.py` 为准。每个场景的墙钟耗时写入 `$RESULT_DIR/desktop-e2e-timing.log`。

| 场景模块 | 文件路径 | 覆盖能力 |
|---|---|---|
| 核心对话与模型 | `tests/live/desktop_e2e_scenarios/sc_interact.py` | 首发流式回复、多轮历史、模型切换与思考强度档位 |
| 上下文压缩 | `tests/live/desktop_e2e_scenarios/sc_compact.py` | 自动/手动压缩、上下文阈值与恢复 |
| Goal 模式 | `tests/live/desktop_e2e_scenarios/sc_goal.py` | `/goal` 目标生命周期、验证命令、无进度熔断与中途调整 |
| Plan 模式 | `tests/live/desktop_e2e_scenarios/sc_plan.py` | EnterPlan / PlanWrite / ExitPlan 与审批决策 |
| 多 Agent 编排 | `tests/live/desktop_e2e_scenarios/sc_orchestration.py` | 子代理派发、讨论轮次、DAG 流水线与团队执行 |
| 定时与调度 | `tests/live/desktop_e2e_scenarios/sc_schedule.py` | Cron 调度创建、列表、触发与取消 |
| 会话生命周期 | `tests/live/desktop_e2e_scenarios/sc_sessions.py` | 会话创建、重绑、切走保活、回退、归档与跨进程重启 |
| 工作区与工具 | `tests/live/desktop_e2e_scenarios/sc_tools_ws.py` | 工作区切换、文件读写、检索与工具审批 |
| 安全与 Hook | `tests/live/desktop_e2e_scenarios/sc_guard_hooks.py` | PromptGuard、权限规则、Hook 生命周期回调 |
| 扩展与市场 | `tests/live/desktop_e2e_scenarios/sc_ext.py` | 插件配置、MCP/LSP 状态与技能重扫 |
| 可观测性与远端 | `tests/live/desktop_e2e_scenarios/sc_obs_remote.py` | Usage / Trace / Activity 查询与远端宿主配置读写 |
| 可靠性 | `tests/live/desktop_e2e_scenarios/sc_reliability.py` | 流中断恢复、故障退避与状态自愈 |
| 近期回归 | `tests/live/desktop_e2e_scenarios/sc_regressions.py` · `sc_regressions_env.py` | 在途热切换、小窗口收口、计划审批闭环、断流终态、强杀恢复、Traces 轮转、插件 MCP 工具名、配置与工作区边界 |
| 使用路径补齐 | `tests/live/desktop_e2e_scenarios/sc_usage_*.py` | 按 [AGENT_USAGE.md](AGENT_USAGE.md) 补齐的会话、闸门、工具、浏览器、编排与恢复路径 |
| P0 旅程补齐 | `tests/live/desktop_e2e_scenarios/sc_journeys.py` | J01 预备提交首轮与第二轮历史、J02 真实修复（初验失败→修复→独立验收→重启复查）、J05 Goal 侧车快照恢复、J07 子代理审批分别裁决、J09 审批挂起强杀后不重放未决工具 |
| 贯穿任务 | `tests/live/desktop_e2e_scenarios/sc_journeys.py` | J19 计划获批→按计划修复→手动压缩→重启复查产物与历史；J20 子代理写入审批挂起→另一会话热切模型并完成→恢复后断流可见→用户中断后可续做 |

网关场景证明宿主行为。用户能看见的路径还必须在使用清单里登记全栈断言，不能只靠本表的场景模块名单下覆盖结论。

---

## 3. 原生窗口 E2E 与性能脚本

- **原生真窗口**（`tests/e2e/run.sh`）：macOS 通过 `macos_window_probe.swift` 确认 Metal 窗口上屏并截图，再确认进程存活；Linux 使用 `xvfb-run`，Windows 使用隔离 `USERPROFILE`，这两端只验证原生 `zhuye-desktop` 启动后 3 秒仍在。`macos_ax_driver.swift` 留在仓库中，但当前没有任何窗口脚本调用它，因此不能把辅助功能交互写成已验证。
- **性能汇总入口**（`tests/performance.py`）：汇总冷启动探针、GPUI `perf_tests` 与 `desktop-host/tests/perf_budgets.rs` 指标。

参见：[COVERAGE.md](COVERAGE.md) · [AGENT_USAGE.md](AGENT_USAGE.md) · [REGRESSIONS.md](REGRESSIONS.md) · [README.md](README.md) · [PLAN.md](PLAN.md)
