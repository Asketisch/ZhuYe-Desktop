# 测试覆盖矩阵（纯 Rust GPUI + Desktop Host）

> 本文档说明 `tests/run_all.sh` 六层发布门禁与 `e2e-gateway` 离线全链路各自覆盖的能力边界、真实性分级与已知缺口。Agent 使用路径是否齐全，以 [AGENT_USAGE.md](AGENT_USAGE.md) 为准，不以场景数量代替覆盖结论。已修复的用户可见缺陷见 [REGRESSIONS.md](REGRESSIONS.md)。分层哲学见 [AGENTS.md](AGENTS.md)。

## 1. 分层总览

| 层 | 入口 | 覆盖对象 | 真实性 | 阻断条件 |
|---|---|---|---|---|
| L1 `static` | `tests/static/run.sh` | 宿主机 `services` 全接线、GPUI `NavRoute` 路由全接线、自有 `.rs` ≤ 800 行棘轮、i18n 字典与生产字面量键、76 变体 `EventMsg` / 46 变体 `Op` 契约奇偶、`ZhuyeTheme` 令牌纪律、文档卫生、工作区版本一致、Agent 使用清单闭合、缺陷回归登记用例存在 | 静态源码审查 | 任一检查项 FAIL 或门禁自测失败 |
| L2 `frontend` | `tests/frontend/run.sh` | `cargo check -p gpui --all-targets` + `cargo test -p gpui --features test-support --all-targets`，含 `ui/fullstack` 带生产事件泵的界面用例 | 纯 Rust 无头 GPUI（真实组件 + Store + Reducer + 生产事件泵） | 任一用例失败（含 `contract_tests`、全栈用例与 `perf_tests`） |
| L3 `backend` | `tests/backend/run.sh` | `cargo fmt --check`、`clippy`、`cargo test`（`-p plugin-api -p browser-ipc -p browser-host -p remote-ipc -p remote-host -p desktop-host -p gpui --features gpui/test-support --all-targets` + 同特征 `--doc`）、`ignored.awk` + 集成目标完整性 | 真实 Rust 宿主机 + 远程/浏览器 Sidecar + `MinimalAgent` 隔离实例 | fmt/clippy/test 失败、未登记 ignored、缺失集成目标 |
| L4 `artifact` | `tests/artifact/run.sh` | `.app` / `.dmg` / `.deb` / `.AppImage` / `.exe` / `.msi` 目录结构、`Cargo.toml` 版本一致、签名与授权密封、安装升级卸载冒烟、内置 CEF 本地页面首帧与 CDP、启动冒烟 | 真实发布包体 | `ARTIFACT_REQUIRED=1` 时缺包即败；包内结构/签名/启动失败 |
| L5 `e2e` | `tests/e2e/run.sh` | 原生窗口启动冒烟：macOS `CGWindow` 探针与截图，随后确认进程仍在；Linux `xvfb-run` 与 Windows 隔离 `USERPROFILE` 只确认进程 3 秒后仍存活 | 真实 GPUI 原生窗口启动 | 崩溃、窗口未就绪；`E2E_REQUIRED=1` 时缺依赖按失败算 |
| L6 `live` | `tests/live/run.sh` | `desktop_ipc_bridge` + 真实免费/外部模型 + 真实 SSE 全链路（默认跳过，需 `ZHUYE_LIVE=1`） | 真实外部模型与网络 | 显式启用下场景超时或断言失败 |
| 离线全链路 `e2e-gateway` | `tests/e2e_gateway/run.sh` | `desktop_ipc_bridge` + 桌面侧 `DesktopScriptedGateway`（真实 HTTP/SSE，默认严格请求校验）。场景名单以 `tests/live/desktop_e2e_scenarios/__init__.py` 为准。每个场景的墙钟耗时写入 `$RESULT_DIR/desktop-e2e-timing.log` | 真实纯 Rust 宿主 + 本地 HTTP/SSE | 任一场景失败或超时 |

Agent 使用路径的覆盖结论只看 [AGENT_USAGE.md](AGENT_USAGE.md) / [agent_usage.json](agent_usage.json)：每一项必须对应真实运行的测试，并且断言落到行为或界面状态。网关场景条数、L2 用例条数都不能单独当作「全部 Agent 使用已覆盖」的结论。

跨引擎行为矩阵 [verification/agent_coverage.json](verification/agent_coverage.json) 与使用清单当前并存、各管各的：矩阵只把桌面注册表中自有场景（43 个）映射进 20 组旅程；`regressions` / `usage` 两个分组（23 个场景）由清单 `delegated` 整组委派给 [regressions.json](regressions.json) / [agent_usage.json](agent_usage.json)，`check_agent_coverage.py` 核对委派场景确被对应清单登记且不得重复归属，回执门禁忽略委派场景回执。

---

## 2. 静态契约与纪律覆盖（L1）

- **模块与路由全接线**（`tests/static/analyze.mjs`）：
  - 校验 `crates/desktop-host/src/services/mod.rs` 声明的宿主服务模块均存在对应 `.rs` 实现；
  - 校验 `crates/gpui/src/ui/nav.rs` 中的 `NavRoute` 变体在 `crates/gpui/src/ui/mod.rs` 均有消费视图且无占位存根。
- **代码规模与纪律**：
  - 校验 `crates/{plugin-api,browser-ipc,browser-host,remote-ipc,remote-host,desktop-host,gpui}` 下所有自有生产、测试与示例 `.rs` 文件均 ≤ 800 行（`tests/static/baseline.json` 中 `file-size-budget` 为空数组 `[]`）；
  - 校验 `crates/gpui/src/ui/` 严格消费 `ZhuyeTheme` 与 `ui/primitives`，禁止硬编码十六进制颜色 `rgb(0x...)` / `rgba(0x...)`；
  - 校验 `crates/gpui/locales/strings.json` 中英映射完整性，以及生产源码中 `tr` / `tr_vars` / `i18n::t` / `PendingToast::key` 字面量键均在词典有定义；
  - 校验生产代码无 `dbg!` / `todo!` / `unimplemented!` 与硬编码密钥，工作区成员清单版本统一，且 `plugins/remote-connect/plugin.toml` 为独立合法 SemVer。
- **跨运行时契约奇偶**：
  - `event-parity.mjs`：76 个 `EventMsg` 变体在 `zhuye-protocol`、`crates/gpui/src/stores/reducer.rs`（穷尽无 `_ =>`）与 `tests/contracts/events.json` 三方一致；
  - `op-parity.mjs`：46 个 `Op` 变体在 `zhuye-protocol` 与 `tests/contracts/ops.json` 双边一致；
  - `manifest-parity.mjs`：校验根目录 `Cargo.toml` 对 `zhuye-agent/Cargo.toml` 继承键的同步关系；
  - `doc-hygiene.mjs`：校验正式文档与 `tests/*.md` 的相对链接、`docs/AGENTS.md` 目录覆盖、双语配对与术语卫生。
- **使用清单与缺陷登记**：
  - `agent-usage.mjs` 锁定 [AGENT_USAGE.md](AGENT_USAGE.md) 的清单项、测试名与断言口径；
  - `regressions.mjs` 锁定 [REGRESSIONS.md](REGRESSIONS.md) 的缺陷编号，并确认登记的测试文件与用例存在。两份登记分开维护。
- **构建脚本契约（`tests/static/*.test.sh` 自测层）**：
  - `build-toolchain-selfheal.test.sh`：抽取 `scripts/build.sh` 的 `macos_cxx_stdlib_probe` / `repair_macos_cxx_stdlib` 真实实现（不复制代码），校验 macOS 工具链自愈契约 —— 正常工具链下幂等空操作、标准库头不可用时经 `CPLUS_INCLUDE_PATH` 回退 SDK 内 libc++ 后 `<atomic>`/`<map>`/`<cassert>`/`<type_traits>` 必须可编译、无可用候选时 Fail-Closed（非零退出 + 处置指引），并禁止出现安装完整 Xcode 的动作。

---

## 3. 前端无头行为覆盖（L2）

L2 运行 `cargo test -p gpui --features test-support --all-targets`，主要覆盖：

- **协议回放与状态机不变量**（`stores/contract_tests.rs`）：逐条回放 `tests/contracts/events.json` 全部 76 个 `EventMsg` 变体并验证归约器幂等与 `ops.json` / `roundtrips.json` 契约。契约回放不算 Agent 使用覆盖；
- **Store 与多会话协调**（`stores/agent/agent_store.rs`、`stores/browser_store.rs`、`stores/preferences_tests.rs` 等）：前后台会话切换、事件序列缺口自愈、browser IME 坐标与 SHM/LivePreview 同步；
- **全栈界面用例**（`crates/gpui/src/ui/fullstack/`）：走 `boot_for_test_with_pump`、可分块假模型与共享等待，断言消息列表、审批卡、排队、未完成提示和回放对照。用户能看见的路径必须在这一层或使用清单登记的全栈用例里出现；
- **界面端到端组件测试**（`#[gpui_kit::test]`）：包括菜单动作与弹窗闭环、Settings 行为页/Agent 页与 Command Palette、`GoalsPageView`、`TracePageView`、受控浏览器面板与横幅等；
- **帧预算基准**（`stores/perf_tests.rs`）：消息树展开与批量事件渲染帧预算。

---

## 4. 真实宿主与边界说明（L3 / L4 / L5 / `e2e-gateway`）

- **L3 真实宿主隔离**：所有 `desktop-host` 单元测试通过 `MinimalAgent::new_empty_isolated()` 隔离进程级 `$ZHUYE_HOME`、工作区目录与纯内存 `ActivityLog`，覆盖配置差异热重载、MCP/LSP 增量重载、插件 `PluginProfile`、PKCE OAuth、Rollout 索引与水合、配额追踪、SemVer 升级探测、受控浏览器 sidecar IPC 与共享内存三缓冲环（含动态 4K+ 扩容及内部 CDP 请求过滤）；
- **大数据性能预算**：`crates/desktop-host/tests/perf_budgets.rs` 校验证据化 500 会话索引与 5,000 行回放水合上限；
- **网关端到端**：驱动无头桥与宿主协议、工具、模式、编排、跨进程恢复。看不见界面的路径放在这一层。使用路径是否闭合仍以使用清单为准；
- **L5 真窗口**：只做启动冒烟。仓库里有 `macos_ax_driver.swift`，但 `tests/e2e/run.sh` 与 `macos_window_smoke.sh` 都不调用它。中文输入、窗口裁切、系统代理、屏幕阅读器不放进这一层硬做；
- **SSH 与 Tailscale 远程扩展覆盖**：`remote-connect` 已解耦为按需下载插件（默认洁净安装零监听、无自启探测）；已启用扩展后，L2（`remote_connect_card_tests` + `remote_page_tests` + `remote_mesh_cli_tests` + `remote_resume_tests` + `ssh_workspace_*_tests` + `sidebar_ws_remote_tests`）覆盖安装卡片/门控切换/`known_hosts` 首连信任与冲突拦截/断线保留/`chat-remote-resume` `--resume` 重连与 Tailscale 手动 IP 探测；L3（`remote-ipc` / `remote-host`（含 `server/auth_tests.rs` 反代 loopback N1、非回环 WHOIS H1 与共享关闭脱敏 N3，及 `p2p/tests.rs` WS `Authorization: Bearer` L1r） / `desktop-host::{remote_ext,services::plugins::remote_connect}`（含 `tests_scope.rs` N3/L5 前置过滤分页） + `crates/remote-host/tests/ssh_askpass_exec.rs` `ZHUYE_ASKPASS_SELF` 纯二进制特殊字符无损传递）+ `e2e-gateway` 远端场景，以及 `macOS -> Linux` 实机（`windows_ssh_acceptance.py`）和 CI `ssh-windows-e2e`（`windows-latest` 安装上游 CLI + `zhuye-remote-host.exe` 扩展后走真 OpenSSH 服务闭环）。
- **明确不在本轮用端到端覆盖的项**：安装包结构与签名、中文输入法、窗口裁切、系统代理、屏幕阅读器、真实模型回答质量、物理双机 Tailscale 现场验收。这些在 [AGENT_USAGE.md](AGENT_USAGE.md) 登记为排除项，或留在对应单元测试 / 人工验收。

相关文档：[AGENTS.md](AGENTS.md) · [AGENT_USAGE.md](AGENT_USAGE.md) · [REGRESSIONS.md](REGRESSIONS.md) · [PLAN.md](PLAN.md) · [RUNTIME_COVERAGE.md](RUNTIME_COVERAGE.md) · [能力对照矩阵](../docs/architecture/capabilities.md)
