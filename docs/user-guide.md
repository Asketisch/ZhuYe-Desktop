# 烛夜 ZhuYe —— 用户指南

> **本文覆盖**：烛夜桌面端的安装、启动、数据目录、日常使用与故障排查。
> **面向**：终端用户；开发者相关内容见根 [AGENTS.md](../AGENTS.md)、[architecture.md](architecture.md) 与 [README.md](../README.md)。

烛夜（ZhuYe）桌面端是**纯 Rust + GPUI 原生应用**（`gpui-kit` / `gpui-fast` GPU 渲染，零 WebView、零 JS 运行时），适用于 macOS / Linux / Windows。

## 1. 环境要求

- Rust 工具链（stable，版本以根目录 [`rust-toolchain.toml`](../rust-toolchain.toml) 为准）
- Python 3.10+（仅运行无头网关门禁与部分发布检查时需要）
- macOS：Xcode 命令行工具
- Linux：X11 / Wayland / Vulkan / EGL / xkbcommon / fontconfig / PipeWire / ALSA / OpenSSL 开发库
- Windows：MSVC 构建工具（Windows 10+，DirectX 原生支持）

## 2. 安装

### 预构建包

从 [GitHub Releases](https://github.com/Asketisch/ZhuYe-Desktop/releases) 下载对应平台的安装包（macOS `arm64 (aarch64)` `_arm64.dmg` 与 Intel `_x86_64.dmg` / Linux `.deb`、`.AppImage` / Windows `x64`・`x86`・`arm64` `-setup.exe` 安装向导与 `.msi`），按平台常规方式安装。

### 从源码构建并安装

```bash
git clone --recursive https://github.com/Asketisch/ZhuYe-Desktop.git
cd ZhuYe-Desktop
git submodule update --init --recursive
bash scripts/build.sh        # 自动检测操作系统，产出原生二进制与安装包
bash scripts/install.sh      # macOS：安装二进制 + ZhuYe.app
```

`scripts/install.sh` 默认安装到：

- `/usr/local/bin/zhuye-desktop`（命令行入口，`--prefix=` 可改）
- `~/Applications/ZhuYe.app`（macOS 应用包，`--app-dir=` 可改）

构建参数（`--fast` 快速构建 / `--universal` macOS 通用二进制 / `--bundles=` 覆盖打包目标 / `--sync-app` 快速替换已装 .app）与产物路径表见 [README.md](../README.md)「从源码构建」一节；脚本契约详见 [scripts/AGENTS.md](../scripts/AGENTS.md)。

### 开发模式

```bash
cargo run -p zhuye-gpui --bin zhuye-desktop
```

## 3. 启动与系统集成

- 双击 `ZhuYe.app`，或从终端运行 `zhuye-desktop`（PATH 已装时）。
- macOS 关闭窗口默认**隐藏到系统托盘**（close-to-tray，托盘带彩色徽标）；点击 Dock 图标会唤回主窗口。
- 原生菜单、托盘、全局热键、Dock 角标（未读/运行态）、文件对话框与系统通知均已内置。
- 退出请在托盘菜单或应用菜单中选择退出；强制结束进程可能留下未落盘的会话尾部（会话恢复机制会合并处理，但仍建议正常退出）。

## 4. 数据目录

| 目录 | 路径 | 内容 |
|---|---|---|
| 用户级 | `$ZHUYE_HOME`（若设置，其下直接放 `config.toml`），否则 `~/.zhuye` | 配置、会话 rollout、记忆、权限规则、技能、浏览器隔离 profile 等 |
| 工作区级 | `<workspace>/.zhuye/` | 项目级 memory / skills / 会话数据 |
| 通用技能目录 | `~/.agents/skills`、`<workspace>/.agents/skills` | 业界通用 agent 技能目录约定（同名时工作区优先于用户级，`.zhuye` 优先于 `.agents`） |

路径的唯一事实源在引擎 `zhuye_config::paths`；会话归档目录从 `zhuye_rollout` 派生。烛夜 CLI（[ZhuYe-CLI](https://github.com/Asketisch/ZhuYe-CLI)）与桌面端共享同一份数据目录与模型注册表，可来回切换而不丢状态。

## 5. 功能总览

| 功能区 | 说明 |
|---|---|
| 会话 | 置顶 / 归档 / 按工作区折叠的侧栏 + 时间分桶列表；恢复、JSONL 全树回放、重命名、派生、删除；每线程独立持久化草稿；切走会话自动降级保存、切回合并恢复 |
| 输入 | 原生多行编辑器（完整 CJK IME 支持）、`/` 斜杠命令、`@` 文件引用、`!` 命令面板、拖拽/粘贴图片附件、提示词选择、模型组与思考强度切换、权限模式切换 |
| 聊天渲染 | 自研流式 Markdown + Mermaid / LaTeX SVG + 代码高亮 + 图片灯箱；工具连续调用分组卡片、回合交付物摘要与 `presented` 核心交付徽章（`WorkspaceChanges`）；120Hz 批交付渲染 |
| 审批与问答 | 工具 / 钩子 / 计划审批弹窗与内联条（允许一次 / 始终允许 / 内联编辑 JSON 参数再授权 `ApproveEdited` / 拒绝）；多问题多选问答面板；计划审阅与执行 |
| 终端 | 原生 VTE + `portable-pty` GPU 栅格终端页签（CJK 宽字符、SGR 鼠标） |
| 浏览器 | 底部停靠「浏览器」页签：受控浏览器的实时画面、地址栏导航与设备尺寸模拟，可用鼠标键盘直接操作（见 [plans/browser-control.md](plans/browser-control.md)） |
| 编排与扩展 | 子代理、任务板 / 团队、目标模式、定时任务、流水线；侧通道 + `/btw` 旁白问答 + 多模型匿名盲测对比（`Arena`）；20 项默认/门控插件、候选技能隔离审批队列（`Marketplace`）、HTTP MCP OAuth PKCE 登录/撤销与受控 `PluginUiHints` 插槽 |
| 安全与沙箱 | 工具权限规则、16 事件 Hooks 守卫、OS 沙箱（Seatbelt / Landlock）+ 出站域名白名单（`network_allowlist`）与 `strict_network` 严格开关、`.git` 写保护三态开关、`zhuye-audit` 审计日志与 `privacy-masking` 出站/流式可逆脱敏 |
| 观测 | Inspector（token / 凭证池 / 计划 / todo / 侧通道 / `spill-locator` 溢出工件读取）、Traces（model-io + Span 树 + `Plugins` 插槽页签）、会话统计与记忆溯源热度 |
| 模型组与额度 | 模型组为唯一接入单元，组内多凭据自动轮转与 `CircuitBreaker` 熔断监控/手动复位；支持 `Sticky` / `Rotate` / `Usage` / `ExpiryFirst` 调度策略、`intent_routing` 意图分流与免费模型池 `tos_avoid` 避险过滤；额度耗尽自动跨组切换（可关闭，60s 防抖）；zhipu / kimi / minimax / zenmux 官方用量 API 查询 |

能力接线状态（✅ / 🟡 / ⛔）的权威清单是 [capabilities.md](capabilities.md)；完整功能列表与操作细节见 [README.md](../README.md)「功能特性」。

## 6. 应用内更新检查

- 菜单「检查更新」：探测 GitHub Releases 最新版本，结果以 toast 提示（有新版本 / 已是最新 / 失败原因）。
- 设置页「检查更新」卡片：显示当前版本，可手动触发检查并查看结果。
- 当前为**只检查**：应用不会自动下载或安装更新；新版本请到 [GitHub Releases](https://github.com/Asketisch/ZhuYe-Desktop/releases) 下载安装包覆盖安装。发布产物附带 `latest.json`（各平台 SHA-256 与下载地址）与 `SHA256SUMS.txt` 校验清单。
- 检查端点可用环境变量 `ZHUYE_UPDATE_URL` 覆盖（默认 GitHub API `releases/latest`）。应用内下载安装（OTA）为规划中的后续项，见 [plans/hot-update.md](plans/hot-update.md)。

## 7. 跨平台状态

| 平台 | 状态 |
|---|---|
| macOS `arm64 (aarch64)` / `x86_64` | ✅ 构建 + 发布门禁 |
| Linux `x86_64` | ✅ 构建 + 发布门禁 |
| Windows `x64` / `x86` | ✅ 构建 + L5 原生窗口 + 发布门禁 |
| Windows `arm64` | ✅ 交叉构建 + L4 静态产物门禁（无原生 ARM64 Runner 运行态） |

依据：L4 产物门禁对 `.app` / `.dmg` / `.deb` / `.AppImage` / `-setup.exe` / `.msi` / `.exe` 做结构、PE 机器码、Inno Setup 静默安装（可执行宿主）与版本校验；L5 原生窗口冒烟在 macOS（WindowServer 探针 + 截图 + 存活检查）、Linux（`xvfb-run`）、Windows `x64` / `x86`（隔离 `USERPROFILE`）真实启动应用。门禁分层见 [../AGENTS.md](../AGENTS.md)「发布门禁」。

## 8. 故障排查

- **macOS 打开 DMG 提示「已损坏，无法打开」** —— 发布包为 ad-hoc 签名（无 Apple 开发者证书、未公证），Gatekeeper 会对下载的包统一报「已损坏」，这是系统策略而非包损坏。执行：

  ```bash
  xattr -cr /Applications/ZhuYe.app   # 或实际安装路径
  ```

- **`binary not found: .../target/release/zhuye-desktop`**（运行 `install.sh` 时）—— 先构建：`bash scripts/build.sh --bundles=app`（或按平台默认目标）。
- **构建报找不到 `zhuye-*` crate** —— submodule 未拉取：`git submodule update --init --recursive`。
- **更新检查失败 / 离线环境误报** —— 检查是否可达 `api.github.com`；内网环境可用 `ZHUYE_UPDATE_URL` 指向自建端点，或忽略该提示（不影响其它功能）。
- **浏览器页签空白** —— 本机需装有 Chrome / Edge / Chromium；被控端使用本机浏览器，不会自动下载。可用品与诊断见 [plans/browser-control.md](plans/browser-control.md)。

版本历史见 [changelog.md](changelog.md)。
