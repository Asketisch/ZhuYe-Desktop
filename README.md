# 烛夜 ZhuYe

<p align="center">“折烛夜一花，倾与二君子尝。”<br><sub>——《纂异记·嵩岳嫁女》</sub></p>

<p align="center">
  <b>中文</b> · <a href="README.en.md">English</a>
</p>

<p align="center">
  <a href="https://github.com/Asketisch/ZhuYe-Desktop/actions/workflows/ci.yml"><img src="https://github.com/Asketisch/ZhuYe-Desktop/actions/workflows/ci.yml/badge.svg" alt="CI 状态"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue?style=flat-square" alt="许可证：Apache-2.0"></a>
  <a href="https://github.com/Asketisch/ZhuYe-Desktop/releases/latest"><img src="https://img.shields.io/github/v/release/Asketisch/ZhuYe-Desktop?style=flat-square" alt="最新发布版本"></a>
  <a href="#快速开始"><img src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-2ea44f?style=flat-square" alt="支持平台"></a>
  <a href="#快速开始"><img src="https://img.shields.io/badge/arch-x86_64%20%7C%20arm64-2ea44f?style=flat-square" alt="支持架构"></a>
  <img src="https://img.shields.io/badge/MSRV-1.85%2B-orange?style=flat-square" alt="最低支持 Rust 1.85+">
  <img src="https://img.shields.io/badge/Python-%E2%89%A5%203.10-blue?style=flat-square" alt="Python ≥ 3.10">
  <img src="https://img.shields.io/badge/GPUI-gpui--fast-orange?style=flat-square" alt="gpui-fast 原生 GPU 渲染">
  <img src="https://img.shields.io/badge/Rust-100%25-dea584?style=flat-square" alt="纯 Rust 实现">
  <a href="https://github.com/Asketisch/ZhuYe-Desktop/releases/latest"><img src="https://img.shields.io/github/downloads/Asketisch/ZhuYe-Desktop/total?style=flat-square&label=release%20downloads" alt="Release 总下载量"></a>
  <a href="https://github.com/Asketisch/ZhuYe-Desktop/stargazers"><img src="https://img.shields.io/github/stars/Asketisch/ZhuYe-Desktop?style=flat-square&label=stars" alt="GitHub Stars"></a>
</p>

> 烛夜（ZhuYe）独立桌面应用：**纯 Rust + GPUI 原生界面**（`longbridge/gpui-kit` + `gpui-fast`），通过纯 Rust 宿主机（`zhuye-desktop-host`）直连烛夜 agent 核心，零 WebView 与零 JS 运行时开销。

---

<p align="center"><img src="res/main.jpg" alt="烛夜官方 logo" width="1024"></p>

## 项目说明

烛夜的无头执行模式 (`zhuye exec "..."`) 与 SDK 共用同一个 `zhuye_core::AgentThread`。桌面 GUI 需要在原生窗口中以 120Hz 高帧率驱动相同的线程，并通过纯 Rust 宿主机 `crates/zhuye-desktop-host/` 与原生界面 `crates/zhuye-gpui/` 实现进程内直连，仅通过 `zhuye-agent/` git submodule 消费代理核心。

---

## 家族项目

| 项目 | 简述 | 开源地址 |
|---|---|---|
| ZhuYe | AI agent 运行时框架 | https://github.com/Asketisch/ZhuYe |
| ZhuYe-CLI | 跑在终端内的ZhuYe Harness | https://github.com/Asketisch/ZhuYe-CLI |

## 功能特性

### 会话与工作区

- 置顶 / 归档 / 按工作区折叠分组侧边栏 + 时间分桶列表
- 恢复、JSONL 全树回放（`services::sessions::replay_session_records`）、重命名、派生、归档、删除
- 每个线程独立的持久化草稿状态

### 编辑器与代理控制

- 原生 GPUI 多行输入框，完整支持 CJK 中文输入法（IME）与内嵌/浮动编辑
- `/` 斜杠命令、`@` 文件引用、`!` 命令面板与拖拽/粘贴图片附件
- 发送：`Enter` / 换行：`Shift+Enter`
- 中断：`Esc` / 中断按钮（触发 `Op::Interrupt`）
- 模型组选择器、思考强度切换、权限模式切换与规则允许表

### 聊天与工作台渲染

- 自研流式分块 Markdown + Mermaid / LaTeX SVG 光栅化 + 代码高亮 + 图片灯箱
- 通过 `GpuiPlatformSink` 120Hz 批交付与控制流 0ms 直通
- 原生 VTE + `portable-pty` GPU 栅格终端（CJK 宽字符与 SGR 鼠标）、单槽 CDP 内置浏览器画布、虚拟化 Unified/Split 代码差异审阅、工具连续调用分组卡片与回合交付物摘要（`WorkspaceChanges` / `presented` 徽章）
- 并发侧通道、`/btw` 只读旁白问答与多模型匿名盲测对比（`Arena`）三标签工作台

### 批准与用户问答交互

- **批准弹窗/内联条**：工具 / 钩子 / 计划 — 允许一次 / 始终允许 / JSON 参数内联编辑再授权（`ApproveEdited`） / 拒绝
- **问答面板**：多问题、多选、自定义文本答复
- **计划审阅与执行**：展开审阅、提交修改、切出方案

### 原生系统集成

- 无边框 / 透明合并标题栏与 macOS 红绿灯避让
- Dock 徽标（`NSDockTile`）与 Reopen 唤回主窗口
- 关闭到系统托盘（彩色徽标）与全局热键

### 宿主机与配置

- **进程内**纯 Rust 宿主机 `crates/zhuye-desktop-host/`（无守护进程、零 JSON-IPC 序列损耗），与无头端共用同一 `zhuye_core::AgentThread` 与 `zhuye_protocol` 协议模型
- UI 无关宿主服务拆分为 33 个领域模块（`crates/zhuye-desktop-host/src/services/`），集成 20 项默认/门控扩展插件、候选技能隔离审批流（`Marketplace`）、HTTP MCP OAuth 2.1 + PKCE 登录与出站域名白名单 / `strict_network` 沙箱控制
- 基于 `ZhuyeTheme` 的暖石墨暗色 / 亮色 / 一键 Monochrome 模式及 90 命名空间、3,125 条内嵌双语 i18n 文案
- 模型组（唯一接入层：`[[model_group]]`，组内可挂多条凭据）与设置持久化表单

### 模型组与额度自动切换

- 模型组是唯一接入单元：每个模型组可挂多条 `[[<组id>.credentials]]` 凭据（label / api_key / base_url / model / 配额窗口声明），在 设置 → 模型组 或 Models 页增删改
- 默认模型组一键切换（`[active].group`）：保存后热重建凭证池并强制重绑当前会话，上下文保留、无需重启
- 同组池内 401 / 429 / 5xx / 网络错误由凭证池自动轮转并配合 `CircuitBreaker` 自适应熔断与一键复位；支持 `Sticky` / `Rotate` / `Usage` / `ExpiryFirst` 四档调度策略与 `intent_routing` 意图分流，`routing` 事件在状态栏可见切换过程
- 额度耗尽自动跨模型组切换：监听 `quota_exhausted` 与耗尽特征错误 → 自动切到下一个有可用凭据的模型组并 toast 告知（设置中可关闭，60s 防抖）
- 支持免费模型清单 `tos_avoid` / `tos_sensitive` 合规过滤，配额查询支持官方用量 API：zhipu / kimi / minimax / zenmux；其余端点退化为本地 token 统计

---

## 环境要求

- Rust 工具链（stable，见 `rust-toolchain.toml`）
- Python 3.10+（运行无头网关与部分发布检查）
- macOS：Xcode 命令行工具
- Linux：X11 / Wayland / Vulkan / EGL / xkbcommon / fontconfig / PipeWire / ALSA / OpenSSL 开发库
- Windows：MSVC 构建工具（Windows 10+ DirectX 原生支持）

---

## 快速开始

### 安装预编译版本（macOS `arm64 (aarch64)` / Intel、Linux、Windows `x64 / arm64`）

```bash
bash scripts/install.sh
# 安装：
#   /usr/local/bin/zhuye-desktop           （二进制）
#   ~/Applications/ZhuYe.app                 （可启动包）
```

> **DMG 打不开提示「已损坏」？** 发布包为 ad-hoc 签名（无 Apple 开发者证书、
> 未公证）。macOS 会对一切下载的 app 打隔离标记，Gatekeeper 对没有开发者
> 身份的包统一报「已损坏，无法打开」——这是系统策略，不是包真的坏了。执行：
>
> ```bash
> xattr -cr /Applications/ZhuYe.app   # 或实际的安装路径
> ```
>
> 之后即可正常打开。应用内功能不受影响。

### 从源码构建

```bash
git clone --recursive https://github.com/Asketisch/ZhuYe-Desktop.git
cd ZhuYe-Desktop
git submodule update --init --recursive
bash scripts/build.sh        # 自动检测操作系统，输出纯 Rust 原生安装包
bash scripts/install.sh      # macOS: 安装 .app + 二进制
```

`scripts/build.sh` 检测当前操作系统并产出原生二进制与安装包：

| 操作系统   | 默认安装包      | 输出路径                                |
|----------|-------------|---------------------------------------|
| macOS    | `app,dmg`   | `target/release/bundle/{macos,dmg}/`（`arm64 (aarch64)` 输出 `_arm64.dmg`） |
| Linux    | `deb`       | `target/release/bundle/deb/`          |
| Windows  | `setup`     | `target/release/bundle/setup/`（Inno Setup 6 向导，可选 `--bundles=setup,msi,exe`） |

常用参数：
```bash
bash scripts/build.sh --fast          # release-fast 配置文件（无 LTO，快约 2 倍）
bash scripts/build.sh --universal     # macOS 通用 arm64+x86_64 二进制
bash scripts/build.sh --bundles=app   # 覆盖安装包列表
bash scripts/build.sh --dry-run       # 打印命令不执行
bash scripts/build.sh --help
```

### 开发模式与验证套件

```bash
cargo run -p zhuye-gpui --bin zhuye-desktop            # 启动纯 Rust GPUI 桌面应用
cargo check --workspace --all-targets                   # 全工作区类型与借用检查
cargo test -p zhuye-desktop-host                         # 领域层 + 宿主机测试
cargo test -p zhuye-gpui --features test-support        # GPUI 前端无头行为 + 帧预算测试
bash tests/run_all.sh static frontend backend           # 发布门禁（L1–L3）
bash tests/e2e_gateway/run.sh                           # 无头 36 场景离线全链路门禁
```

---

## 目录结构

```
ZhuYe-Desktop/
├── zhuye-agent/              # ZhuYe 仓库的 git submodule（zhuye-* 核心 crate，只读镜像）
├── crates/
│   ├── zhuye-desktop-host/   # 纯 Rust 桌面宿主与领域层（MinimalAgent + domain/ + 33 域 services + examples/desktop_ipc_bridge）
│   └── zhuye-gpui/           # 纯 Rust GPUI 原生前端（theme / i18n / stores / widgets / ui / os）
├── assets/                   # 应用图标、macOS Entitlements.plist 与 Windows 清单
├── archive/tauri/            # 原 Tauri 2 + React 19 历史代码归档（只读）
├── Cargo.toml                # workspace 根（zhuye-desktop-host + zhuye-gpui）
├── docs/                     # 架构 · 协议桥 · 代码地图 · 能力矩阵 · 更新日志
└── scripts/                  # build.sh · install.sh · gen-icons.sh · create_tag.sh · gc.sh
```

---

## 宿主机与 GPUI 直连架构

纯 Rust 前端 `crates/zhuye-gpui` 经 `HostRuntime` 在独立 Tokio 运行时直连 `crates/zhuye-desktop-host/src/services/`（33 个领域模块）及 `MinimalAgent`：

- 控制与提交动作：`zhuye_desktop_host::services::*` 强类型异步函数 + `Op` 直传 `AgentThread`。
- 事件扇出：`HostPlatformSink` → `GpuiPlatformSink` 120Hz 批交付与控制流 0ms 直通 → `AgentStore::ingest_foreground_batch`（详尽覆盖 64 个 `EventMsg` 变体）。

协议信封与无头通道规范：[`docs/protocol-bridge.md`](docs/protocol-bridge.md)。

---

## 路线图

| 阶段 | 功能切片 | 状态 |
|---|---|---|
| **M1.x** | 骨架 + 协议桥 + 三窗格布局 + 编辑器 + 弹窗 + 状态栏 | ✅ 完成（commit `2c73335` … `76d7717`） |
| **M2.x** | 真实 AgentThread 后端 + 4 项产品联动（托盘/菜单/快捷键/Dock）+ macOS 关闭到托盘 | ✅ 完成（commit `65bff4b`） |
| **M3.x** | 22 个内置工具 + Streamdown + 上下文环 + 多会话 LRU + 配方 + 定时任务 + 深度链接 | 🔧 进行中 |
| **C1..C4** | 托盘完善、全局热键、Dock + 徽标、双二进制安装 | ✅ 部分完成 |
| **D1..D3** | 远程守护进程 + iOS 应用 + IM 桥 + 工作流画布 | 📅 已规划 |

完整历史：[`docs/changelog.md`](docs/changelog.md)。

---

## 升级代理核心（submodule）

当烛夜上游仓库（submodule `zhuye-agent`，GitHub：Asketisch/ZhuYe）发布新版本时：

```bash
git submodule update --remote zhuye-agent
git diff --submodule zhuye-agent
git add zhuye-agent && git commit -m "chore: bump zhuye-agent submodule"
```

`zhuye-agent/` 是只读镜像，不要直接编辑；改动请提交到烛夜上游仓库（ZhuYe）后升级 submodule（完整流程见 [`SUBMODULE.md`](SUBMODULE.md)）。

完整运行手册：[`docs/multi-agent-sync-runbook.md`](docs/multi-agent-sync-runbook.md)。

---

## 文档导航

| 文档 | 用途 |
|---|---|
| [`docs/codebase-map.md`](docs/codebase-map.md) | 面向任务的"需要改 X，编辑 Y"映射 |
| [`docs/protocol-bridge.md`](docs/protocol-bridge.md) | 宿主机 ↔ zhuye-protocol 协议信封规范 |
| [`docs/architecture.md`](docs/architecture.md) | 顶层布局 + 状态流转 |
| [`docs/user-guide.md`](docs/user-guide.md) | 终端用户手册 |
| [`docs/changelog.md`](docs/changelog.md) | 版本更新日志 |
| [`docs/gui/`](docs/gui/) | 历史设计文档（M1 快照） |
| [`docs/multi-agent-sync-runbook.md`](docs/multi-agent-sync-runbook.md) | 核心子模块升级检查表 |
| [`docs/mobile-ios-tailscale-blueprint.md`](docs/mobile-ios-tailscale-blueprint.md) | iOS + Tailscale 设置（已规划） |
| [`docs/headless-daemon.md`](docs/headless-daemon.md) | 守护进程生命周期 CLI（已规划） |
| [`AGENTS.md`](AGENTS.md) | 仓库 Agent 契约 |
| [`docs/index.html`](docs/index.html) | 渲染后的文档站点（浏览器打开） |

---

## 许可证

[Apache-2.0](LICENSE) — 安全漏洞请勿公开提交,流程见 [`SECURITY.md`](SECURITY.md)。
