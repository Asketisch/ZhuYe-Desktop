# 测试规划与调度映射（PLAN）

> 本文件将规划中的 Suites、Tasks 与 Case ID（`B*` / `D-U*` / `D-I*` / `D-E*` / `D-P*` / `D-Q*`）映射到 `tests/test_registry.py`、`tests/runner.py` 与各层执行入口。

## 1. 统一调度入口

```bash
python3 tests/runner.py list
python3 tests/runner.py run --suite pr
python3 tests/runner.py run --task desktop.contract.replay
```

## 2. Suite 与 Task 映射（对齐 `tests/test_registry.py`）

| Suite | 包含 Tasks | 适用场景 |
|---|---|---|
| `pr` | `desktop.static`, `desktop.component.frontend`, `desktop.unit.backend`, `desktop.contract.ipc`, `desktop.contract.replay` | 每次 Pull Request 必跑快速闭环 |
| `smoke` | `desktop.component.frontend`, `desktop.unit.backend`, `desktop.e2e.native` | 构建后原生窗口与基础功能冒烟 |
| `main` | `pr` 全部 + `desktop.integration.backend`, `desktop.accessibility`, `desktop.performance`, `desktop.e2e.native`, `desktop.e2e.gateway` | 主分支全能力集成与离线网关全链路 |
| `nightly` | `desktop.platform`, `desktop.visual`, `desktop.security`, `desktop.fault`, `desktop.e2e.gateway`, `desktop.live` | 夜间扩展与长稳验证 |
| `release` | `desktop.static`, `desktop.release`, `desktop.e2e.native` | 发布候选产物体检、签名校验与窗口启动验收 |

## 3. Case ID 分段映射

| Case 前缀 | Task ID | 实际执行层 | 说明 |
|---|---|---|---|
| `B01`..`B16` | `shared.harness` | `tests/runner.py` 内置 | Python 版本、工具链可用性与报告目录可写性 |
| `D-U01` | `desktop.static` | `tests/run_all.sh static` | L1 静态源码、契约奇偶、文档与卫生审查 |
| `D-U02`..`D-U05` | `desktop.unit.backend` | `tests/run_all.sh backend` | 宿主服务模块、IPC/SHM 与纯 Rust 运行时单元测试 |
| `D-U06`..`D-U16` | `desktop.component.frontend` | `tests/run_all.sh frontend` | L2 纯 Rust GPUI 组件、Store 与 UI 端到端无头测试 |
| `D-I01`..`D-I06` | `desktop.contract.ipc` | `tests/run_all.sh backend` + `desktop.contract.replay` | `events.json` / `ops.json` / `roundtrips.json` 契约与宿主集成 |
| `D-I07`..`D-I18` | `desktop.integration.backend` | `tests/run_all.sh backend` | 会话、MCP/LSP、Rollout、沙箱、配额与热重载集成 |
| `D-E01`..`D-E17` | `desktop.e2e.native` | `tests/run_all.sh e2e` | L5 原生 GPUI 窗口启动与跨平台冒烟（`E2E_REQUIRED=1`） |
| `D-P10`..`D-P11` | `desktop.visual` | `tests/run_all.sh frontend` | 多路由与帧预算验证（`#[gpui_kit::test]`） |
| `D-P12`..`D-P13` | `desktop.accessibility` | `tests/run_all.sh frontend` | 键盘焦点、快捷键与模态对话框矩阵（`D-P14` 读屏专项待补） |
| `D-P01`..`D-P09`, `D-P14`..`D-P15` | `desktop.platform` | `tests/run_all.sh e2e` | Linux/macOS/Windows 原生窗口兼容 |
| `D-Q01`..`D-Q06` | `desktop.security` | `tests/run_all.sh backend` | 权限边界、沙箱网络/`.git` 护栏、PromptGuard 与无密钥泄漏 |
| `D-Q08`..`D-Q09` | `desktop.fault` | `tests/run_all.sh backend` | 损坏配置、只读目录、Provider 与热重载故障降级 |
| `D-Q10`..`D-Q12` | `desktop.performance` | `python3 tests/performance.py` | 冷启动、UI 帧预算与 500 会话/5k 回放延迟预算 |
| `D-Q07`, `D-Q13`..`D-Q20` | `desktop.release` | `tests/run_all.sh artifact` | L4 产物结构、版本、codesign/entitlements 与安装冒烟 |
| 离线网关场景 | `desktop.e2e.gateway` | `tests/run_all.sh e2e-gateway` | `desktop_ipc_bridge` + 桌面侧 `DesktopScriptedGateway`；覆盖结论见使用清单，不以场景数量代替 |
| 实模型演练 | `desktop.live` | `tests/run_all.sh live` | 需显式设置 `ZHUYE_LIVE=1` |
| 跨引擎 `J01`..`J20` | `desktop.e2e.gateway` / `agent.upstream.gateway` / `agent.gpui` / `agent.stress` | `tests/runner.py run --case J06 --seed 42` | 20 组用户旅程到任务的直接映射（J17→带泵 GPUI，J18→长稳选集） |
| 两条贯穿任务 | `desktop.e2e.gateway` | `ZHUYE_E2E_SCENARIOS="spanning_plan_repair_restart spanning_approval_switch_break" bash tests/live/desktop_e2e.sh` | 跨阶段串联：J19 计划→压缩→重启复查；J20 挂起审批→模型热切→断流→中断续做 |
| 行为清单校验 | `agent.coverage` | `tests/verification/check_agent_coverage.py` | 桌面 43 / 上游 85 具名场景（`regressions` / `usage` 两组 23 个委派场景归并行清单）、旅程分支映射与必需断言一致性（只登记，不授予通过） |
| 锁定版上游全量 | `agent.upstream.functional` / `agent.upstream.gateway` | `tests/verification/agent_upstream.py` | 上游 functional 583 例、CLI 网关 85 例 + 协议 pytest + 离线 eval 自检（离线零 token） |
| 同版跨端比对 | `agent.parity` | `tests/verification/agent_parity.py` | 同一候选引擎的 `serve` 与桌面桥驱动同一脚本任务，两端独立判定后再比较 |
| gitlink 升级差分 | `agent.upgrade` | `AGENT_BASE_SHA=<旧父提交> python3 tests/verification/agent_upstream.py upgrade` | 旧版写入→新版续聊 + 五个上游差分用例（需显式基线，缺失即阻断） |

参见：[COVERAGE.md](COVERAGE.md) · [README.md](README.md) · [AGENTS.md](AGENTS.md)
