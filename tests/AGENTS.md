# tests/ —— 发布门禁与应用级测试套件

> **何时读我**：要改动门禁分层、新增或调整纯 Rust / 无头端到端测试用例、动契约样本或同步覆盖口径文档时，先读本文。

## 目录职责

本目录承载纯 Rust 宿主机与 GPUI 原生前端的六层分层发布门禁（`run_all.sh`）、无头全链路离线网关套件（`e2e-gateway`）及统一任务调度器（`runner.py`）。L1 静态审查经 `.github/workflows/docs-gate.yml` 常驻运行（仅 main push 自动触发，不受 paths 过滤；其余分支与 PR 不自动触发，可经 `workflow_dispatch` 手动触发）；`ci.yml` / `audit.yml` 仅在 main push 自动运行，且对 docs-only 变更（仅 `**.md` 与 `docs/**`）有 `paths-ignore` 不触发，重型编译矩阵不为文档改动空转。

## 分区速览（以文件系统为准）

| 分区 | 内容 |
|---|---|
| `lib.sh` 公共助手 | `run_all.sh` + `lib.sh`（断言 / HOME 隔离 / MSYS2 隔离 PATH（转发脚本） / 便携超时 / 结果落盘 `.test-results/release-review.md`） |
| `static/` | L1 静态审查：`analyze.mjs`（宿主机 `services` 全接线、`NavRoute` 路由视图存在性、`<= 800` 行预算棘轮覆盖全工作区 7 个自有 crate、i18n JSON 与生产字面量键校验、事件/操作契约样本有效性、`ZhuyeTheme` 令牌纪律、无硬编码密钥、遗留栈退场校验） + `doc-hygiene.mjs`（正式文档与 `tests/*.md` 相对链接、`docs/AGENTS.md` 目录覆盖、英文版互链与过期措辞卫生） + `agent-usage.mjs`（锁定 `tests/AGENT_USAGE.md` / `tests/agent_usage.json` 的使用清单项、测试名与断言口径；缺项、登记测试不存在、仅命令调用或契约回放、以及 pending 未闭合均失败） + `regressions.mjs`（锁定 `tests/REGRESSIONS.md` / `tests/regressions.json` 的用户可见缺陷；登记的测试文件或用例不存在、与使用清单编号撞车均失败） + `run.sh`（工作区 6 成员清单版本一致、`plugins/remote-connect/plugin.toml` 独立 SemVer 校验等） + `event-parity.mjs` / `op-parity.mjs` / `manifest-parity.mjs` + 自测（`*.test.sh`，含 `doc-hygiene.test.sh`、`agent-usage.test.sh`、`regressions.test.sh`、`fetch-builtin-plugins.test.sh`、`e2e-plugin-fixture.test.sh`（裸检出下 `plugin-demo` 解析到 submodule 夹具）、`verify-scripts.test.sh` 全链路顺序预检与容器守卫、`gen-latest-json.test.sh` 六平台更新清单契约、`release-workflows.test.sh` 一体化内置 CEF 发布矩阵与 `remote-connect` 扩展包 Fail-Closed / `windows-11-arm` 与 `ubuntu-24.04-arm` 接线 / 退役流水线阻断与 `make_latest` 契约 / `setup-linux-gpui` 在 `apt-get update` 前移除 `packages.microsoft.com`、`artifact-windows-pe.test.sh` PE 机器码及 ARM64 x64 模拟宿主探测检验、`artifact-appimage.test.sh` Linux Type-2 AppImage 原生拦截与 Rosetta 2 临时魔数剥离自解压校验、`build-toolchain-selfheal.test.sh` macOS C++ 工具链自愈契约（抽取 `scripts/build.sh` 真实实现，校验幂等空操作 / SDK 回退后可编译 / 无候选 Fail-Closed / 免安装完整 Xcode）） |
| `frontend/` | L2 纯 Rust GPUI 前端行为：`cargo check -p gpui --features test-support --all-targets`（支持 `FRONTEND_SKIP_CHECK=1` 在上游已校验工作区时跳过冗余 check） + `cargo test -p gpui --features test-support --all-targets`（覆盖组件无头行为、状态归约 76 变体回放、6 路由切换矩阵、i18n 文案与帧预算基准 `perf_tests`） |
| `backend/` | L3 纯 Rust 宿主机与核心服务：`cargo metadata` + `cargo fmt --check`（支持 `BACKEND_SKIP_FMT=1`） + `cargo clippy --features gpui/test-support`（全工作区 7 个自有 crate `--all-targets`） + `cargo test --features gpui/test-support --all-targets` + `cargo test --features gpui/test-support --doc`（支持 `BACKEND_LOCKED=1`；同特征紧接全目标测试后复用 `.rlib` 跑 `--doc`；覆盖 `plugin-api` / `browser-ipc` / `browser-host` / `remote-ipc` / `remote-host` / `desktop-host` / `gpui`，含 `ssh_askpass_exec`、`perf_budgets.rs`、`ipc_shm.rs`、`ignored.awk` 忽略审计 + 可选 `cargo llvm-cov` 行覆盖报告） |
| `artifact/` | L4 发布产物：`.app` / `.dmg` / `.deb` / `.AppImage` / `-setup.exe` / `.msi` / `.exe` 内容、全平台内置 CEF OSR 载荷与自检（macOS `ZhuyeBrowserHost.app` + 5 `Helper*.app` + `Chromium Embedded Framework.framework` + `codesign --verify --deep --strict` + `--self-check`、Linux `usr/bin/{zhuye-browser-host,cef/}`、Windows Inno Setup 与 WiX MSI `File` 表/`msiexec` 解包校验）、PE COFF 机器码（`x64`/`arm64` 及错配拦截）、Inno Setup 静默安装冒烟（含 `windows-11-arm` 原生/模拟宿主判定）、WiX `Template`、CEF Sidecar 真实渲染本地页面并返回 CDP（macOS 在 sandbox-exec 可用时禁止外网，Linux 使用 Xvfb，基线包存在时逐格式运行相同对照，耗时写入 cef-smoke-timing.log 和 package-timing.log，跨架构 AppImage 提取可设置 APPIMAGE_EXTRACT_RUNNER，Rosetta 2 容器下若自解压命中 ENOEXEC 且原包头含 ELF + `AI\x02` 魔数，仅在临时审计副本清零该 3 字节魔数后重跑真实自解压）、全路径临时目录清理与签名授权深度校验 + `cef_smoke.py` + `lib.sh` + `stage.sh` + `codesign-entitlements.test.sh` |
| `e2e/` | L5 原生 GPUI 真窗口冒烟：`macos_window_smoke.sh`（macOS WindowServer 探针 + 截图 + 3s 存活）与 Linux `xvfb-run` / Windows `x64` & `arm64`（`windows-11-arm` 隔离 `USERPROFILE`）原生启动验证，使用纯 Python 本地 mock SSE 替身 `mock_provider.py`（跳过 `getfqdn` 防 macOS VM DNS 阻塞） |
| `e2e_gateway/` | 桌面无头全链路离线门禁（`bash tests/e2e_gateway/run.sh` / `bash tests/run_all.sh e2e-gateway`）：置 `ZHUYE_E2E_GATEWAY=1` 转调 `live/desktop_e2e.sh` 驱动 `crates/desktop-host/examples/desktop_ipc_bridge` 跑注册表内全部场景（零 token、零 GUI 窗口、可设 `ZHUYE_E2E_JOBS=4` 并发跑批并按注册表顺序确定性折叠结果；每个场景的墙钟耗时写入 `$RESULT_DIR/desktop-e2e-timing.log`） |
| `live/` | L6 实模型演练（默认跳过）：`run.sh` 在 `ZHUYE_LIVE=1` 时转调 `desktop_e2e.sh` 连接真实模型端点验证全链路协议形状；真机窗口实模型入口仍在 `window_e2e.sh`。网关轨使用桌面子类 `desktop_gateway.py` 的 `DesktopScriptedGateway`（默认严格校验、慢速流、闸门、断连、按会话隔离脚本），不改子模块 `gateway.py`；场景注册表 15 组 66 场景，其中 `desktop_e2e_scenarios/sc_journeys.py` 为 P0 旅程补齐（J01 预备提交首轮、J02 真实修复+重启复查、J05 Goal 侧车恢复、J07 子代理审批分别裁决、J09 审批挂起强杀恢复）与两条贯穿任务（J19 计划→压缩→重启复查、J20 挂起审批→模型热切→断流→中断续做） |
| `fixtures/` | `lsp` / `mcp` stdio 模拟服务器 |
| `contracts/` | `ops.json` / `events.json` / `payloads.json` / `roundtrips.json` 跨运行时线格式契约 JSON |
| `runner.py` 等 | 统一调度器（`runner.py` / `test_registry.py` / `test_runner.py` / `test_verify_scripts.py` / `performance.py` / `test_performance.py` 支持 `ZHUYE_PERF_BIN`、`ZHUYE_PERF_CARGO_PROFILE`、`ZHUYE_PERF_CARGO_TARGET`、`ZHUYE_PERF_TIMEOUT`、`--cold-start-only` / `ZHUYE_PERF_MODE=cold-start` 与 Linux 无头 `xvfb-run`） |
| `guest/` | UTM / Tart 来宾的一键依赖安装与离线 L5 入口 |
| `verification/` | 桌面物料清单门禁 `desktop_build.py`（`gateway` 构建并登记，`--no-build` 只跳过构建、照常校验源码身份与二进制摘要；`ZHUYE_DESKTOP_MANIFEST_DIR` 可把清单指向隔离目录供自测构造过期物料；`tests/static/desktop-material.test.sh` 锁定「身份变化/摘要不符一律拒绝且不重建」与「端到端脚本接入校验后过期物料直接失败」及「清单缺失且禁用自动构建时门禁失败并提示登记命令」）；物料清单必须在构建阶段产出（`python3 -B tests/verification/desktop_build.py gateway`），CI ubuntu 作业在 Debug 构建步骤内登记（与后续 e2e 步骤同一 `RUSTFLAGS`，cargo 增量命中不重复编译）；diff 触发的可靠性增量选择器（`reliability.json` 覆盖 `services/**`、`state/**`、`domain/**`、`desktop_ipc_bridge`、`tests/live/**` 与 GPUI 路径 + `select_reliability.py` + `test_select_reliability.py`）。`scripts/verify_all.sh` 与 `scripts/release_preflight.sh` 必须打印选择器输出；跨引擎与桌面端的行为清单 `agent_coverage.json`（20 组旅程 × 分支 × 层映射到真实场景/Rust 测试/上游 functional 与 eval，含桌面 43 / 上游 85 具名场景、`new_since_baseline` 迁移登记与带到期日的缺口/人工项）由 `check_agent_coverage.py` 离线校验（`--receipts` 核对同版本/同批次/必要断言齐全的桌面回执，`--require-verified` 要求全量通过），反例自测 `test_agent_coverage.py`；两套行为清单当前并存且各管各的：清单 `delegated` 把桌面注册表 `regressions` / `usage` 两个分组整组委派给 `tests/regressions.json` / `tests/agent_usage.json`，校验器核对委派场景确被对应清单登记、不得再映射进旅程，`--receipts` 忽略委派场景回执；锁定版引擎物料 `agent_build.py`、上游功能/网关/升级差分适配器 `agent_upstream.py`、同版跨端比对适配器 `agent_parity.py`（同一脚本任务分别交给上游 `serve` 与桌面桥，两端各自独立判定后再比较归一化投影；J04/J05/J07/J08 未接入时显式 pending 并整体退出 2；J03 当前存在真实分歧：桌面侧同一 `request_id` 重复落两条交互记录（两条写入路径都落进同一会话 JSONL，服务端只有一条），归属待最小复现确认，按不放松断言处理并保留分歧）、桌面物料清单 `desktop_build.py`、两两组合 `agent_combinations.py`（任务 `agent.*` 仅本地显式调用，未接 CI 触发） |
| 文档 | `README.md` / `AGENT_USAGE.md` / `REGRESSIONS.md` / `COVERAGE.md` / `RUNTIME_COVERAGE.md` / `PLAN.md` |

## 本地契约

### 发布门禁（分层）

全量分层门禁只在**发版前**执行；功能迭代不默认跑 `run_all.sh`，按根 [AGENTS.md](../AGENTS.md)「验证」只跑本次改动影响到的窄命令。

`tests/run_all.sh` 是发布阶段的**唯一**功能审查入口。退出码 0 表示所选套件没有阻断项；部分运行或存在跳过时，不能单凭退出码认定完整门禁通过。

| 层 | 命令 | 测什么 | 真实性 |
|---|---|---|---|
| L1 静态审查 | `bash tests/run_all.sh static` | `services` 全接线、`NavRoute` ↔ 视图、版本一致、文档新鲜度与链接/过期措辞卫生、仓库卫生、事件/操作契约三方奇偶、Agent 使用清单闭合、缺陷回归登记用例存在、文件 ≤ 800 行棘轮、遗留栈退场 | 静态 |
| L2 前端行为 | `bash tests/run_all.sh frontend` | `cargo check -p gpui --features test-support --all-targets` + `cargo test -p gpui --features test-support`（UI 行为 / 76 变体回放 / 帧预算 `perf_tests`） | 纯 Rust 无头 GPUI |
| L3 真后端能力覆盖 | `bash tests/run_all.sh backend` | `cargo fmt` / `clippy` / `cargo test --workspace --all-targets`（含 `crates/desktop-host/tests/perf_budgets.rs`） | 真 Rust 宿主机 |
| L4 发布产物 | `bash tests/run_all.sh artifact` | `.app` / `.dmg` / `.deb` / `.AppImage` / `.exe` / `.msi` 结构、版本、授权密封、无开发残留、启动冒烟 | 真产物 |
| L5 原生窗口 e2e | `bash tests/run_all.sh e2e` | macOS `CGWindow` 探针+截图 / Linux `xvfb-run` / Windows 隔离 `USERPROFILE` 原生窗口启动稳定性 | 真 GPUI 窗口 |
| L6 实模型演练 | `ZHUYE_LIVE=1 bash tests/run_all.sh live` | 无头 `desktop_ipc_bridge` + 真外部/免费模型 + 真 SSE 全链路 | 真模型（默认跳过） |

- 非 GUI 离线网关全链路（场景名单以 `live/desktop_e2e_scenarios/__init__.py` 为准，零 token、默认不进全量但独立 CI 门控）：`bash tests/run_all.sh e2e-gateway`（等价于 `bash tests/e2e_gateway/run.sh`）。使用路径覆盖结论见 [AGENT_USAGE.md](AGENT_USAGE.md)，已修复缺陷见 [REGRESSIONS.md](REGRESSIONS.md)。回执门禁要求同版本同批次且业务断言齐全：旅程场景按 `agent_coverage.json` 必需断言裁决，委派场景按并行清单裁决（`agent_usage.json` 登记的断言优先，`regressions.json` 仅登记用例时仍校验业务断言形态）。场景驱动 `desktop_e2e_lib.py` 的 `turn()` / `wait_turn_end()` 默认要求 `success` 终态，非成功或中断回合须显式声明 `expected`（`any` / `aborted` / 错误码）。端到端门禁只校验桌面物料清单、不重建产物：清单缺失时按 `ZHUYE_E2E_AUTO_BUILD` 决定自建登记或直接失败并提示 `desktop_build.py gateway` 登记命令。桥的 ready 帧自报 `scoped` 能力：只有设置 `ZHUYE_BRIDGE_SCOPED` 的桥才提供 `__flush_scoped` 排空屏障，驱动按该能力决定是否排空（Windows SSH 验收用的桥未启用作用域，照常排空会被判失败）。
- 日常发版预检可用 `bash scripts/build.sh --fast` 与 `bash tests/run_all.sh static frontend backend`（L1–L3）。

### 六层的实际口径

- 层级名单以 `run_all.sh` 的 `ALL_SUITES=(static frontend backend artifact e2e live)` 为准，共 6 层；独立无头网关门禁为 `e2e-gateway`。
- `GATE_STRICT=1` 时整层跳过或层内跳过均判失败；结果目录以 `.release-gate.lock` 互斥；报告统一落 `.test-results/release-review.md`。
- `live` 层需 `ZHUYE_LIVE=1` 显式开启，默认跳过且不发任何网络请求；上游限流判为跳过而非失败。

### 改 `tests/` 要遵守什么

- Shell 用例一律 source `lib.sh`，用 `tcase` / `tcase_log` / `tfinish` / `assert_*` 助手；隔离 `HOME` 与 `TMPDIR`，绝不污染真实 `~/.zhuye`。
- `contracts/events.json` 与 `contracts/ops.json` 为 `event-parity.mjs`、`op-parity.mjs` 及 `crates/gpui` 契约回放消费，新增 `Op` 或 `EventMsg` 变体时须三方同步更新。
- 静态校验器（`static/*.mjs`、`backend/`、`e2e/`、`artifact/`）变更时必须同步更新对应 `static/*.test.sh` 并确认全数通过。
- `guest/` 仅提供纯 Rust 系统依赖安装与 L5 来宾入口，不重定义门禁语义。

## 禁止事项

- 不要在已退役的 JS/Node/WebDriver 方向回填前端测试或依赖（不再引入 `package.json` / `node_modules` / `tauri-driver`）。
- 不要绕过 `lib.sh` 断言助手自造结果落盘与汇总格式。
- 不要改动静态校验器或门禁脚本而不跑全套 `static/*.test.sh` 自测。
- 不要把 `live` 层或依赖缺失的跳过折算成通过。

## 深入阅读

- [README.md](README.md) —— 套件系统说明
- [AGENT_USAGE.md](AGENT_USAGE.md) —— Agent 使用清单与覆盖矩阵
- [REGRESSIONS.md](REGRESSIONS.md) —— 用户可见缺陷回归登记
- [COVERAGE.md](COVERAGE.md) —— 分层能力边界；使用覆盖结论引用使用清单
- [RUNTIME_COVERAGE.md](RUNTIME_COVERAGE.md) —— 宿主运行时与无头全链路明细
- [../AGENTS.md](../AGENTS.md) —— 根契约：常用命令与功能迭代验证口径
