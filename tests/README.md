# 桌面端测试与发布门禁指南

> `tests/run_all.sh` 是桌面端发布审查的唯一编排入口；`tests/runner.py` 提供结构化的 Suite/Case/JUnit 调度接口。架构总览见 [AGENTS.md](AGENTS.md)。

## 1. 快速开始

```bash
# 运行核心日常校验（L1 静态 + L2 GPUI 前端 + L3 宿主后端）
bash tests/run_all.sh static frontend backend

# 运行单一层级
bash tests/run_all.sh static
bash tests/run_all.sh frontend
bash tests/run_all.sh backend
bash tests/run_all.sh artifact
bash tests/run_all.sh e2e
bash tests/run_all.sh e2e-gateway

# 实模型演练（需真实模型与网络凭据，默认跳过）
ZHUYE_LIVE=1 bash tests/run_all.sh live

# 统一 Python 调度器入口
python3 tests/runner.py list
python3 tests/runner.py run --task desktop.contract.replay
```

---

## 2. 目录结构

```text
tests/
├── AGENTS.md                 # 测试分层规范与门禁索引
├── AGENT_USAGE.md            # Agent 使用清单与覆盖矩阵
├── agent_usage.json          # 使用清单的机器可读事实源
├── REGRESSIONS.md            # 用户可见缺陷回归登记
├── regressions.json          # 缺陷登记的机器可读事实源
├── COVERAGE.md               # 分层能力边界；使用覆盖结论引用使用清单
├── PLAN.md                   # Suite / Case ID 映射
├── README.md                 # 本指南
├── RUNTIME_COVERAGE.md       # 宿主运行时与无头全链路明细
├── run_all.sh                # 统一发布门禁主入口（L1..L6 + e2e-gateway）
├── runner.py                 # 跨平台统一任务调度器（JSON / JUnit 输出）
├── test_registry.py          # Suites 与 Tasks 定义
├── performance.py            # 冷启动 / 帧预算 / 大数据预算汇总
├── lib.sh                    # tcase / tcase_log / make_isolated_env 公共库
├── static/                   # L1：analyze.mjs / doc-hygiene.mjs / parity 检查 / *.test.sh 自测
├── frontend/                 # L2：cargo check & test -p gpui --features test-support
├── backend/                  # L3：fmt / clippy / 全 workspace rust 测试 / ignored.awk
├── artifact/                 # L4：安装包体检、codesign/entitlements 与安装冒烟
├── e2e/                      # L5：macOS CGWindow / AX 驱动、Linux xvfb、Windows 窗口冒烟
├── e2e_gateway/              # 离线确定性网关全链路入口（场景名单以 live 注册表为准，并记录每个场景耗时）
├── live/                     # L6：desktop_e2e_run.py + 实模型 / 窗口场景集合
├── contracts/                # events.json (76) / ops.json (46) / payloads.json / roundtrips.json
├── fixtures/                 # stdio MCP / LSP 测试夹具
├── guest/                    # 跨平台来宾机一键执行脚本
└── verification/             # 可靠性选择器、跨引擎行为清单与锁定版引擎适配器（见 AGENTS.md）
```

---

## 3. 环境变量与严格模式

| 变量 | 默认值 | 说明 |
|---|---|---|
| `RESULT_DIR` | `.test-results` | 输出各层日志、`*.status`、`*.cases` 与 `release-review.md` |
| `GATE_STRICT` | `0` | 设为 `1` 时拒绝任何 SKIP 状态 |
| `ARTIFACT_REQUIRED` | `0` | 设为 `1` 时在缺少对应平台产物时直接判 FAIL |
| `BACKEND_COVERAGE` | `1` | 设为 `0` 时跳过可选的 `cargo-llvm-cov` 报告 |
| `E2E_REQUIRED` | `0` | 设为 `1` 时要求原生窗口 E2E 依赖齐备 |
| `E2E_APP_BIN` | 自动探测 | 指定待测 `zhuye-desktop` 二进制绝对路径 |
| `ZHUYE_E2E_SCENARIOS` | 全部 | 定向运行指定无头场景名称 |
| `ZHUYE_E2E_TIMEOUT` | `150` | 无头场景单用例超时秒数 |
| `ZHUYE_LIVE` | 未设置 | 设为 `1` 时解锁 L6 真实模型演练 |

---

## 4. 环境隔离约定

- 所有单元测试与集成门禁均不得读写开发者本机的 `~/.zhuye/`；
- `tests/lib.sh` 的 `make_isolated_env` 与 `crates/desktop-host/src/state/agent.rs` 的 `MinimalAgent::new_empty_isolated()` 会绑定独立临时 `$HOME`、`CWD` 与进程隔离 `$ZHUYE_HOME`；
- `tests/artifact/run.sh` 验证安装脚本与产物解压均在临时目录中完成并在退出前清理临时目录；
- `tests/static/` 的所有 `*.test.sh` 自测随 `bash tests/run_all.sh static` 自动执行，确保静态分析器、文档检查器和打包清单脚本本身的正/负回归均长期有效。

参见：[AGENTS.md](AGENTS.md) · [AGENT_USAGE.md](AGENT_USAGE.md) · [REGRESSIONS.md](REGRESSIONS.md) · [COVERAGE.md](COVERAGE.md) · [PLAN.md](PLAN.md) · [RUNTIME_COVERAGE.md](RUNTIME_COVERAGE.md)
