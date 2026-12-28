# 烛夜 ZhuYe —— 架构文档

<p align="center">
  <b>中文</b> · <a href="architecture.en.md">English</a>
</p>

> **本文覆盖**：纯 Rust GPUI 桌面应用的系统级架构——顶层布局、宿主机/UI 契约、构建流水线、状态流转与 submodule 组织。
> **面向**：需要理解内部实现或做二次开发的读者；日常改动的「需要改 X，编辑 Y」见 [codebase-map.md](codebase-map.md)。
> **分工**：[README.md](../../README.md) 讲安装与用法；根 [AGENTS.md](../../AGENTS.md) 承载开发契约与分层导航；[protocol-bridge.md](protocol-bridge.md) 是协议信封与无头通道规范。

## 1. 顶层布局

```text
ZhuYe-Desktop/
├── zhuye-agent/                  # git submodule：烛夜 agent 引擎（zhuye-* crate，只读镜像；见 SUBMODULE.md）
├── crates/
│   ├── desktop-host/           # 纯 Rust 桌面宿主运行时、services/（36 域）与 domain/ 领域层（MinimalAgent + examples/desktop_ipc_bridge）
│   ├── gpui/                   # 纯 Rust GPUI 原生前端（gpui-kit + gpui-fast）
│   │   └── src/
│   │       ├── main.rs / app/    # 二进制入口、Tokio HostRuntime、GpuiPlatformSink
│   │       ├── stores/           # AgentStore / BrowserStore + 76 变体详尽 reduce_event + 后台投影
│   │       ├── theme/ / i18n/    # ZhuyeTheme 暖石墨体系 + 内嵌 locales/strings.json（97 命名空间、3,464 条双语文案）
│   │       ├── widgets/          # Markdown / VTE PTY / Browser / Code+Diff / 徽章控件
│   │       ├── os/               # 原生菜单、托盘、热键、Dock 角标、文件框、更新检查、通知
│   │       └── ui/               # harness / conversation / input / workbench / knowledge / settings / orchestration / connect / telemetry / plugins / motion（19 NavRoute）
│   ├── plugin-api/             # 零 GUI/Wasm 桌面端插件公共契约、权限与原生 SDUI 节点 AST
│   ├── remote-ipc/             # 远程扩展 Sidecar 长度前缀 JSON IPC 协议与 MCP 契约类型
│   ├── remote-host/            # 可选 remote-connect 扩展 Sidecar（SSH/Askpass/Tailscale/P2P 服务端与 --mcp）
│   ├── browser-ipc/            # 宿主 ↔ Sidecar IPC 协议与共享内存三缓冲环
│   └── browser-host/           # 独立 CEF OSR / SHM 浏览器渲染 Sidecar
├── plugins/                    # 独立扩展清单模板（如 remote-connect/ plugin.toml、.mcp.json、commands/、skills/）
├── assets/                       # 应用图标（icons/）、macOS Entitlements.plist、Windows 清单
├── docs/                         # 架构 / 协议 / 能力矩阵 / 代码地图 / 指南 / 开发 / 规划（docs/AGENTS.md）
├── tests/                        # 分层发布门禁 L1–L6 + 无头 e2e-gateway + 统一调度器（tests/AGENTS.md）
├── scripts/                      # 原生构建 / 发版 / 图标 / 安装 / target 治理脚本（scripts/AGENTS.md）
├── Cargo.toml                    # workspace 根（plugin-api + desktop-host + gpui + browser-ipc + browser-host + remote-ipc + remote-host）
└── Cargo.lock
```

完整文件级导航不在此硬编码；模块分层详见 [crates/gpui/AGENTS.md](../../crates/gpui/AGENTS.md) 与 [crates/desktop-host/AGENTS.md](../../crates/desktop-host/AGENTS.md)，任务导向路径映射见 [codebase-map.md](codebase-map.md)。

## 2. 宿主机与协议契约

底层线格式完全遵循 `zhuye_protocol::Event` / `Submission`（见 [protocol-bridge.md](protocol-bridge.md)），并与无头 CLI 及 `examples/desktop_ipc_bridge` 共用同一份协议模型：

- **UI → 宿主机**：`crates/gpui` 经 `HostRuntime` 在独立多线程 Tokio 运行时直接调用 `zhuye_desktop_host::services::*` 函数或向 `MinimalAgent` 提交 `zhuye_protocol::Submission { id, op }`（零 WebView JSON-IPC 序列化开销）。
- **宿主机 → UI**：`MinimalAgent` 与后台线程表向抽象 trait `HostPlatformSink` 推送 `zhuye_protocol::Event`、后台会话事件、`HostEventGap`、终端输出分块与零 Base64 浏览器帧（`BrowserFramePayload` 与 `BrowserWorkbenchSnapshot`）；`GpuiPlatformSink` 将高频输出在 8ms（120Hz）窗口合批交付 `AgentStore`，控制指令与交互门（审批/提问/计划）0ms 直通。

## 3. 构建流水线

```text
           bash scripts/build.sh
                     │
                     ▼
   cargo build --release -p gpui --bin zhuye-desktop
                     │
                     ▼
        target/release/...
        ├── zhuye-desktop
        ├── bundle/macos/ZhuYe.app (+ Entitlements codesign)
        └── bundle/{dmg,deb,setup,msi,exe}/...
```

`scripts/install.sh` 消费 `zhuye-desktop` 二进制与 `ZhuYe.app`。核心 crate 通过 git submodule（`zhuye-agent/`）引用，用 `git submodule update --remote zhuye-agent` 升级（完整流程见 [SUBMODULE.md](../../SUBMODULE.md) 与 [../development/submodule-sync.md](../development/submodule-sync.md)）。

### 插件 SSOT 与多 Release 分发隔离约定

- **插件元数据与独立分发仓解耦（ZhuYe-Plugins）**：官方独立插件由独立仓库 [ZhuYe-Plugins](https://github.com/Asketisch/ZhuYe-Plugins) 发布；桌面运行时通过 `desktop-host`（`zhuye_desktop_host::services::plugins::{upstream_catalog, release_catalog, release_checksums}`）动态拉取 `catalog` Release 内的 `plugins-index.json`（校验 `SHA256SUMS.txt` 并缓存至 `$ZHUYE_HOME/cache/plugin-catalog/plugins-index.json`，按 `hosts` 含 `"desktop"` 自动发现新插件并回落纯静态策展基线），按每款插件独立 `release_tag` 下载并用 `SHA256SUMS.txt` / `<asset>.sha256` 核验后安装（缺校验 Fail-Closed）。同时支持 via `plugins/builtin-plugins.toml` + `scripts/fetch-builtin-plugins.sh` 在构建期按三元组拉取指定内置插件打入安装包，并于首次启动经 `builtin_seed` 做一次性幂等预装（不覆盖用户后续升级、停用或卸载）。
- **一体化主发布分发**：仅主客户端（`.github/workflows/release.yml` `v*`）设置 `make_latest: 'true'`，通过全 6 平台矩阵（macOS arm64/x86_64、Linux x86_64/arm64、Windows x64/arm64）直接将真实 `--features cef-osr` Sidecar（`zhuye-browser-host`）与裁剪后 CEF 158 运行时一并内置打入主安装包（`.dmg` / `.deb` / `.AppImage` / `-setup.exe` / `.msi`）；同时按平台同步构建可选扩展包 `zhuye-remote-host-v<semver>-<target>.{tar.gz,zip}`（`remote-connect`，供用户按需 via `gh-proxy.com` 下载启用远程 SSH / Tailscale 能力），并由 `scripts/gen-desktop-release-notes.py` 与 `scripts/gen-latest-json.sh` 生成结构化下载矩阵、内置 CEF OSR 说明与 `SHA256SUMS.txt`，缺包时 Fail-Closed 阻断发布。

## 4. 状态流转

```text
┌─────────────────── 纯 Rust GPUI（crates/gpui）────────────────────────┐
│ ui/harness/HarnessAppShell（TitleBar / ActivityBar / Sidebar / Main /  │
│   BottomDock / Inspector / CommandPalette / SettingsView / StatusBar） │
│   ↑ cx.observe(&agent_store) / cx.notify()                             │
│   │                                                                    │
│ stores/agent/agent_store.rs（AgentStore）—— 唯一前台状态事实来源               │
│   ├─ reducer.rs（详尽匹配 76 个 EventMsg 变体）                         │
│   ├─ session/background_sessions.rs / replay/mod.rs / pending_gates.rs             │
│   └─ 接收 HostRuntime 8ms/120Hz 批交付与 0ms 直通信号                   │
└─────────────────────────┬──────────────────────────▲───────────────────┘
                          │ Tokio spawn + Arc        │ GpuiPlatformSink
                          ▼                          │
┌─────────────────── 纯 Rust 宿主机（crates/desktop-host）────────────────┐
│ services/*（36 域直连模块） + state::MinimalAgent                        │
│   ├─ mpsc Sender<Submission> + broadcast Receiver<Event> 扇出          │
│   ├─ shell_sessions / hook_store / memory_store / workspace            │
│   └─ browser_backend / lsp_runtime / mcp / remote / quota / sandbox    │
│                                                                        │
│     ↔ zhuye_core::AgentThread + BuiltinTools + ModelRegistry +         │
│       ConfigWatcher + zhuye_rollout::JsonlRolloutWriter                │
│     （会话级装配经 zhuye-session 单源，落点 state/construct/session_deps.rs）    │
└────────────────────────────────────────────────────────────────────────┘
```

## 5. 核心子模块

`zhuye-agent/` 是烛夜 agent 引擎 `zhuye-*` crate 的**只读** git submodule 镜像（上游目录已去除 `zhuye-` 前缀，本仓根 `Cargo.toml` 同时保留 `zhuye-*` 别名与裸包名映射供内部 `workspace = true` 继承）。

升级方式：

```bash
git submodule update --remote zhuye-agent
git diff --submodule zhuye-agent
git add zhuye-agent && git commit -m "chore: bump zhuye-agent submodule"
```

完整升级适配与检查表见 [SUBMODULE.md](../../SUBMODULE.md) 与 [../development/submodule-sync.md](../development/submodule-sync.md)。

## 6. 运行时与会话不变量

**协议不变量**：

- `Event` / `Submission` 协议不变量由 `zhuye-protocol` 与 `tests/contracts/{events,ops}.json` 联合锁定（`Op` 39 变体、`EventMsg` 76 变体）。
- `crates/gpui/src/stores/reducer.rs` 禁止 `_ =>` 通配符吞并未知事件，全部 76 个 `EventMsg` 变体显式匹配。
- `Submission.id` ↔ `Event.id` 配对用于流关联；`EVENT_ID_NONE = ""` 用于生命周期事件。

**AgentThread 宿主状态不变量**：

- `MinimalAgent` 二段构造：`new_empty()` 在应用启动早期同步创建，`install_agent_thread()` 在 `HostRuntime::boot` 的异步上下文里安装 `AgentThread`。
- 慢订阅者触发 `RecvError::Lagged(n)` 时发出 `HostEventGap`（GPUI 侧对应 `ForegroundSignal::LagGap` / `BackgroundSignal::LagGap`）触发 `replay_session` 增量收敛，后台任务继续运行。
- macOS 关闭按钮通过 `configure_main_window_lifecycle` 隐藏到托盘（close-to-tray），点击 Dock 图标通过 `install_reopen_handler` 唤回主窗口。

**会话层级不变量**：

- `zhuye_desktop_host::services::sessions::list_sessions` 与 `replay_session_records` 为会话索引与 JSONL 全树回放唯一事实源。
- **切走必降级、切回必恢复**：切换会话时若旧会话存在在飞 turn 或待确认交互门，必须降级保存至 `BackgroundSessions`，切回时合并恢复，确保半截流文本、运行态和审批弹窗不丢失。

## 7. 场景命令（非常用，根篇只留日常命令）

```bash
# 发布构建与安装
bash scripts/build.sh                  # 按 OS 打默认原生包（app,dmg / deb / setup）
bash scripts/build.sh --bundles=app    # 仅 macOS .app
bash scripts/build.sh --sync-app       # 快速替换已打包 ZhuYe.app 二进制并重签
bash scripts/install.sh                # → /usr/local/bin/zhuye-desktop + ~/Applications/ZhuYe.app

# 图标再生成（源图在 submodule 内只读；产物落 assets/icons/）
bash scripts/gen-icons.sh
bash scripts/gen-icons.sh --check      # 只校验：齐全 / 尺寸 / 托盘透明底 / 新鲜度

# submodule 升级（详见 SUBMODULE.md）
git submodule update --remote zhuye-agent
git diff --submodule zhuye-agent
git add zhuye-agent && git commit -m "chore: bump zhuye-agent submodule"

# 磁盘治理
bash scripts/gc.sh                     # 智能热保留：同包同目标 Keep-Latest 去重 + 外部 .rcgu.o + 自有增量限流
bash scripts/gc.sh --dry-run           # 预览可回收空间，不删除任何文件
bash scripts/gc.sh gc-release-build    # 额外清 release/release-fast 中间构建（保留 bundle 成品）
bash scripts/gc.sh gc-deep             # 清全部 target/*/build 与 incremental（配合 sccache 回填）
```

图标 / gc / 版本同步契约见 [scripts/AGENTS.md](../../scripts/AGENTS.md)。
