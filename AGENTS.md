# 烛夜 ZhuYe Agent 指南

所有文档必须是规范化的，不包含过时评论，仅保留当前有效状态。

## 项目概览

烛夜（ZhuYe）是烛夜 agent 引擎的**纯 Rust 原生桌面 GUI 应用**，基于 `longbridge/gpui-kit`（`gpui-fast` Metal / Vulkan / DX12 原生 GPU 渲染后端）与纯 Rust 宿主机运行时构建。

- 原生 UI 与状态层：`crates/gpui/`（GPUI 组件、主题系统 `ZhuyeTheme`、97 命名空间 3,464 条双语 `i18n`、76 变体详尽 `EventMsg` 归约器、高性能终端/Markdown/Browser/CodeDiff 控件、`os` 原生集成）
- 桌面宿主机与领域层：`crates/desktop-host/`（UI 无关宿主服务 `services/*`、领域子域 `domain/*`、`desktop_plugins/` WASM 桌面插件宿主、`MinimalAgent`、`HostPlatformSink`、`remote_ext/` 扩展 Sidecar 监督桥、无头桥接器 `crates/desktop-host/examples/desktop_ipc_bridge/`）
- 桌面端插件公共契约：`crates/plugin-api/`（零 GUI/Wasm 依赖：`desktop.toml` 严格清单、分级权限 `PluginPermission`、扩展点 `Contributions`、原生 SDUI `UiNode` 与防爆校验）
- 嵌入式浏览器 IPC 与 Sidecar：`crates/browser-ipc/`（宿主 ↔ Sidecar 长度前缀 JSON 协议与共享内存三缓冲环）与 `crates/browser-host/`（独立 CEF OSR / SHM 浏览器渲染 Sidecar）
- 独立远程连接扩展与 IPC：`crates/remote-ipc/`（宿主 ↔ `remote-host` 双向帧协议与共享 DTO）与 `crates/remote-host/`（独立扩展二进制 `zhuye-remote-host`：Tailscale P2P / HTTP `/status` / SSH 传输 / 自包含 `ZHUYE_ASKPASS_SELF` / MCP 工具，按 `remote-connect` 扩展按需下载，默认干净安装不含且不监听端口）
- 引擎子模块：`zhuye-*` 核心 crate 通过 git submodule 复用（见 `zhuye-agent/`），升级流程见 [`SUBMODULE.md`](SUBMODULE.md)

## AGENTS.md 体系导航

本体系按**渐进式披露**组织：根篇常驻上下文，目录级篇按需展开，系统级说明放 `docs/`。
**修改任何目录前，先读该目录（或其所在层）的 AGENTS.md。**

| 想了解什么 | 读哪个 AGENTS.md |
|---|---|
| 纯 Rust GPUI 原生前端（主题 / i18n / stores / widgets / OS 集成） | [crates/gpui/AGENTS.md](crates/gpui/AGENTS.md) |
| GPUI 状态层 `stores/` 子域（agent / replay / turns / session） | [crates/gpui/src/stores/AGENTS.md](crates/gpui/src/stores/AGENTS.md) |
| GPUI 界面层 `ui/` 域路由与各域视图（harness / conversation / input / knowledge / settings 另有独立篇） | [crates/gpui/src/ui/AGENTS.md](crates/gpui/src/ui/AGENTS.md) |
| 纯 Rust 桌面宿主与 UI 无关服务（services / runtime / session_replay） | [crates/desktop-host/AGENTS.md](crates/desktop-host/AGENTS.md) |
| 独立远程连接 Sidecar 协议与进程（Tailscale P2P / SSH） | [crates/remote-ipc/AGENTS.md](crates/remote-ipc/AGENTS.md) · [crates/remote-host/AGENTS.md](crates/remote-host/AGENTS.md) |
| 浏览器后端（Actuator / CDP / CEF 引擎 / 原生 Agent 工具） | [crates/desktop-host/src/browser_backend/AGENTS.md](crates/desktop-host/src/browser_backend/AGENTS.md) |
| AgentThread 宿主状态（MinimalAgent / state 子模块） | [crates/desktop-host/src/state/AGENTS.md](crates/desktop-host/src/state/AGENTS.md) |
| UI 无关领域服务（domain 子模块 / 上游收敛判定） | [crates/desktop-host/src/domain/AGENTS.md](crates/desktop-host/src/domain/AGENTS.md) |
| 构建发版 / 图标 / 版本同步脚本 | [scripts/AGENTS.md](scripts/AGENTS.md) |
| 发布门禁分层与应用级测试 | [tests/AGENTS.md](tests/AGENTS.md) |
| 上游核心 crate（submodule，只读镜像，不在本仓库建篇） | 下方「上游 submodule 体系索引」 · [SUBMODULE.md](SUBMODULE.md) |
| 正式文档总目录（体系分类与双语导航） | [docs/AGENTS.md](docs/AGENTS.md) |
| 架构与系统文档 | [architecture.md](docs/architecture/architecture.md) · [codebase-map.md](docs/architecture/codebase-map.md) · [capabilities.md](docs/architecture/capabilities.md) · [protocol-bridge.md](docs/architecture/protocol-bridge.md) · [user-guide.md](docs/guides/user-guide.md) · [submodule-sync.md](docs/development/submodule-sync.md) · [changelog.md](docs/development/changelog.md) · [desktop-api.md](docs/plugins/desktop-api.md) |
| 功能规划 | [hot-update.md](docs/plans/hot-update.md) · [browser-control.md](docs/plans/browser-control.md) · [ssh-remote.md](docs/plans/ssh-remote.md) · [remote-daemon.md](docs/plans/remote-daemon.md) |
| 协议上游升级（引擎三支柱落地记录 + roadmap） | [docs/plans/protocol-upstream.md](docs/plans/protocol-upstream.md) |

### 上游 submodule 体系索引（`zhuye-agent/`，只读）

| 上游想了解什么 | 读哪个 AGENTS.md |
|---|---|
| 协议契约：Op / EventMsg / Item / Submission | [crates/protocol/](zhuye-agent/crates/protocol/AGENTS.md) |
| 能力原语：模型 / 工具 / hook / 提示词 / 检索 | [crates/abilities/](zhuye-agent/crates/abilities/AGENTS.md) |
| 资源层：配置 / 权限 / 插件 / 持久化 / 文件 | [crates/resources/](zhuye-agent/crates/resources/AGENTS.md) |
| 多 agent 编排：子代理 / 讨论 / 任务 / 流水线 / 目标 | [crates/orchestration/](zhuye-agent/crates/orchestration/AGENTS.md) |
| 外部集成：MCP / LSP / 流式后端 / 安全扫描 / 模型路由 | [crates/integrations/](zhuye-agent/crates/integrations/AGENTS.md) |
| 运行时与入口：StateGraph / headless / CLI / facade / PyO3 | [crates/runtime/](zhuye-agent/crates/runtime/AGENTS.md) |
| 上游构建 · 发布 · 冒烟 · 插件打包脚本 | [scripts/](zhuye-agent/scripts/AGENTS.md) |
| 跨平台 Docker CI 容器底座 | [docker/](zhuye-agent/docker/AGENTS.md) |
| 双 SDK：Python / TypeScript | [sdks/](zhuye-agent/sdks/AGENTS.md) |
| 上游测试分层与覆盖矩阵 | [tests/](zhuye-agent/tests/AGENTS.md) |

## 常用命令

```bash
# 开发与验证（日常，统一 --features gpui/test-support 以复用同一套依赖缓存）
cargo run -p gpui --bin zhuye-desktop
cargo check -p remote-ipc -p remote-host -p browser-ipc -p browser-host -p desktop-host -p gpui --features gpui/test-support --all-targets
cargo test -p desktop-host --lib
cargo test -p gpui --lib --features test-support

# 定向测试与磁盘治理（迭代时优先 --lib 跳过 450MB 主二进制链接）
cargo test -p gpui --features test-support perf_tests -- --nocapture
bash scripts/gc.sh
```

发布构建 / 分层门禁见 [tests/AGENTS.md](tests/AGENTS.md)；图标再生成 / submodule 升级 / 磁盘治理等场景命令见 [docs/architecture/architecture.md](docs/architecture/architecture.md) §7；脚本契约见 [scripts/AGENTS.md](scripts/AGENTS.md)。

## 架构

### 分层（依赖方向自上而下）

| 层 | 位置 | 职责 |
|---|---|---|
| 原生 UI | `crates/gpui/` | 基于 `gpui-kit`（`gpui-fast`）的原生 GPUI 桌面应用：`app/`（Tokio 宿主桥 `HostRuntime` + `GpuiPlatformSink`）、`stores/`（状态与 76 变体穷尽 `reduce_event`）、`theme/`、`i18n/`、`os/`、`widgets/`、`ui/`（11 个子域视图与弹层） |
| 宿主运行时与领域层 | `crates/desktop-host/` | UI 无关桌面宿主协调与领域核心：`MinimalAgent`、`state/` 子模块、`services/`（36 个领域模块）、`domain/`（无 UI 领域服务与上游胶水）、`HostPlatformSink`、`crates/desktop-host/examples/desktop_ipc_bridge/` 无头桥 |
| 浏览器 Sidecar 与 IPC | `crates/browser-ipc/` · `crates/browser-host/` | 独立浏览渲染 Sidecar（`CefSidecarEngine` 零拷贝 `IOSurface` / SHM 三缓冲帧传输、CDP 命令透传与 CEF 动态加载探针） |
| 远程协同扩展与 IPC | `crates/remote-ipc/` · `crates/remote-host/` | 可选下载式 `remote-connect` 扩展 Sidecar（`zhuye-remote-host`）：Tailscale 同账号 P2P、HTTP `/status`、SSH 会话与 MCP 服务（未安装/未启用时零端口监听） |
| 引擎 | `zhuye-agent/` | submodule 只读镜像：烛夜 agent 引擎 `zhuye-*` crate（协议 / 能力 / 资源 / 编排 / 集成 / 运行时） |

与 submodule 重叠的实现已收敛到上游：actor / squad → `zhuye-task`，autopilot → `zhuye-stream`，pricing → `zhuye-llm`，activity 实体 → `zhuye-telemetry`，side-channel → `zhuye-core`，paths → `zhuye-config::paths`，会话级装配（`M4Deps` / 脱敏器 / coordinator）→ `zhuye-session`，配额 tracker 构建与配置热重载差异判定 → `zhuye-config`（`ZhuyeConfig::build_quota_tracker` / `ZhuyeConfig::diff`）；原独立插件所需宿主能力（`kms` / `shell_sessions` / Chrome CDP 探测）已自宿主于 `crates/desktop-host/`（收敛判定见 [crates/desktop-host/src/domain/AGENTS.md](crates/desktop-host/src/domain/AGENTS.md)）。

### 核心数据流

- `AgentThread`（submodule）消费 `Submission`，经 `MinimalAgent` 广播到 `HostPlatformSink`（GPUI `GpuiPlatformSink` 8ms/120Hz 节流批量交付与控制流 0ms 直通）。
- `crates/gpui/src/stores/` 中的 `AgentStore::ingest_foreground_batch` 驱动 `reduce_event` 更新窗口实体并触发 `cx.notify()` 重绘。
- 发送与控制动作经 `HostRuntime` 提交到 `zhuye_desktop_host::services::*`，不经过任何 WebView / JSON-IPC 序列化桥。
- 文件/会话路径一律以 `zhuye_config::paths` 与 `zhuye_rollout::path::default_base()` 为唯一事实源。

### 关键不变量

**架构红线（不可妥协）**：

1. 将共享/领域后端逻辑优先放在 `crates/desktop-host/`（`domain/`、`services/`、`state/`）与 `zhuye-agent/crates/**` 中。
2. 禁止在 `crates/desktop-host/` 中引入任何 GUI 框架（`gpui` / `gpui-kit`）依赖；UI 推送一律经过 `HostPlatformSink`。
3. TUI 和 GUI 之间不重复引擎逻辑；两者消费同一份 `zhuye-protocol` 协议信封与 `Op` / `EventMsg` 契约。
4. 禁止同时启用 `gpui-kit` 的 `gpui-fast` 与 `gpui-pre`；`tray-icon` 保持 `default-features = false`。
5. `crates/gpui/src/stores/reducer.rs` 对全部 76 个 `EventMsg` 变体保持穷尽匹配（无 `_ =>` 通配），与 `tests/contracts/events.json` 保持三方奇偶一致。
6. 数据目录以 submodule 为准（用户级 `$ZHUYE_HOME` > `$HOME/.zhuye`，工作区级 `<workspace>/.zhuye/`），路径只经 `zhuye_config::paths` 取，归档目录从 `zhuye_rollout::path::default_base()` 派生。

**协议 / 宿主状态 / 会话层级不变量**：见 [docs/architecture/architecture.md](docs/architecture/architecture.md) §6「运行时与会话不变量」。

## 开发流程检查表（改任何代码前必读）

提交前逐条走完：

1. **AGENTS.md 分层索引同步（强制）** —— 修改或新增代码时，对应目录的 AGENTS.md 必须同步更新。按下表定位：

   | 代码改动 | 同步更新 |
   |---|---|
   | GPUI Store（`crates/gpui/src/stores/`） | `crates/gpui/src/stores/AGENTS.md` 及对应子域篇（`agent/` `replay/` `turns/` `session/`） |
   | GPUI 主题 / i18n / 控件 / OS 集成（`crates/gpui/src/theme/` · `crates/gpui/src/i18n/` · `crates/gpui/src/widgets/` · `crates/gpui/src/os/` · `crates/gpui/src/app/`） | `crates/gpui/AGENTS.md` |
   | GPUI 视图（`crates/gpui/src/ui/`） | `crates/gpui/src/ui/AGENTS.md` 及对应域篇（`harness/` `conversation/` `input/` `knowledge/` `settings/`） |
   | 宿主服务 `crates/desktop-host/src/services/` / `remote_ext/` / 无头桥接器 `crates/desktop-host/examples/` 变更 | `crates/desktop-host/AGENTS.md` |
   | 远程连接扩展协议或 Sidecar（`crates/remote-ipc/` · `crates/remote-host/`） | `crates/remote-ipc/AGENTS.md` · `crates/remote-host/AGENTS.md` |
   | 宿主状态 / `crates/desktop-host/src/state/` 子模块增删 | `crates/desktop-host/src/state/AGENTS.md` |
   | 浏览器后端 `crates/desktop-host/src/browser_backend/` 子域增删 | `crates/desktop-host/src/browser_backend/AGENTS.md` 及对应子域篇 |
   | UI 无关领域子域 `crates/desktop-host/src/domain/` 模块增删 | `crates/desktop-host/src/domain/AGENTS.md` |
   | 脚本新增/移除/行为变更 | `scripts/AGENTS.md` 速览表 |
   | 门禁分层 / 覆盖矩阵结构变更 | `tests/AGENTS.md`（+ `tests/COVERAGE.md`） |
   | 升级 `zhuye-agent` submodule | 校验「上游 submodule 体系索引」各链接仍存在 |
   | 新增/移除目录或篇目 | 根导航表 + 本映射表 |

2. **后端与宿主机行为变更** —— 遵循以下顺序：
   1. 核心 crate（`zhuye-agent/crates/**` 或 `crates/desktop-host/src/domain/`）。
   2. 桌面宿主协调服务（`crates/desktop-host/src/services/<domain>`）。
   3. 原生 UI 消费层（`crates/gpui/src/{stores,ui}/`）。
   4. 若新增或修改协议契约，同步更新 `tests/contracts/{events,ops}.json`、`docs/architecture/protocol-bridge.md`、`docs/architecture/capabilities.md` 与 `docs/development/changelog.md`（并同步各自 `.en.md`）。

3. **设计系统规则** —— 所有 `crates/gpui/src/ui/` 视图必须消费 `theme::tokens::ZhuyeTheme` 与 `ui/primitives` 原语，禁止硬编码 `rgb(0x...)` / `rgba(0x...)`。

4. **验证** —— 功能迭代不跑全量门禁；只跑本次改动影响到的命令。没改 GPUI 不跑 `gpui` 测试，没改宿主不跑 `desktop-host` 测试；只改文档或注释则不跑测试（链接与文档卫生由 CI `docs-gate` 覆盖）。命中行为时用上方「常用命令」中的窄命令（如 `cargo test -p gpui --lib --features test-support` / `cargo test -p desktop-host --lib`）。发版前才跑 `bash tests/run_all.sh`；分层命令与跳过口径见 [tests/AGENTS.md](tests/AGENTS.md)。

5. **注释与提交信息** —— 注释一律中文；commit 用 `type(scope): 描述` conventional 风格。

## 约定

- **注释与提交一律中文** —— 行注释、doc-comment、测试说明等必须用中文书写；commit message 亦用中文，遵循 `type(scope): 描述` conventional 风格。
- **大文件预算** —— 自有生产与测试 `.rs` 文件严格 ≤ 800 行；`tests/static/baseline.json` 的 `file-size-budget` 当前为空（`crates/` 下零超限），严禁新增超限文件或豁免项。
- **安全与 Git 行为** —— 优先使用安全的 git 操作（`status`、`diff`、`log`）；不要重置或撤销无关的用户变更；修复根本原因；不要直接修改 `zhuye-agent/crates/**`（升级流程见 `SUBMODULE.md`）。
