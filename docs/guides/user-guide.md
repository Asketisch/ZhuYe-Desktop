# 烛夜 ZhuYe —— 用户指南

<p align="center">
  <b>中文</b> · <a href="user-guide.en.md">English</a>
</p>

> **本文覆盖**：烛夜桌面端的安装、启动、数据目录、功能总览、更新检查与故障排查。
> **面向**：终端用户；开发与架构细节见根 [AGENTS.md](../../AGENTS.md)、[architecture.md](../architecture/architecture.md) 与 [README.md](../../README.md)。

烛夜（ZhuYe）桌面端是**纯 Rust + GPUI 原生应用**（`gpui-kit` / `gpui-fast` 原生 GPU 渲染，零 WebView、零 JS 运行时），适用于 macOS / Linux / Windows。

## 1. 环境要求

- Rust 工具链（stable，通道配置见根目录 [`rust-toolchain.toml`](../../rust-toolchain.toml)，主仓与 `zhuye-agent` 子模块均声明 MSRV 1.89）
- Python 3.10+（仅运行无头网关门禁、图标生成或部分发布检查时需要）
- macOS：Xcode 命令行工具
- Linux：X11 / Wayland / Vulkan / EGL / xkbcommon / fontconfig / PipeWire / ALSA / OpenSSL 开发库
- Windows：MSVC 构建工具（Windows 10+，DirectX 原生支持）

## 2. 安装

### 预构建包

从 [GitHub Releases](https://github.com/Asketisch/ZhuYe-Desktop/releases) 下载对应平台的安装包（macOS `arm64 (aarch64)` `_arm64.dmg` 与 Intel `_x86_64.dmg` / Linux `x86_64`・`arm64 (aarch64)` `.deb` 与 `.AppImage` / Windows `x64`・`arm64` `-setup.exe` 安装向导与 `.msi`），按平台常规方式安装。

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

构建参数（`--fast` 快速构建 / `--universal` macOS 通用二进制 / `--bundles=` 覆盖打包目标 / `--sync-app` 快速替换已装 `.app`）与产物路径表见 [README.md](../../README.md)「从源码构建」一节；脚本契约详见 [scripts/AGENTS.md](../../scripts/AGENTS.md)。

### 开发模式

```bash
cargo run -p gpui --bin zhuye-desktop
```

## 3. 启动与系统集成

- 双击 `ZhuYe.app`，或从终端运行 `zhuye-desktop`（已安装至 `PATH` 时）。
- macOS 关闭窗口默认**隐藏到系统托盘**（close-to-tray，托盘带彩色徽标）；点击 Dock 图标会唤回主窗口。
- 原生菜单、系统托盘、全局热键、Dock 角标（未读/运行态）、原生文件对话框与系统通知均已内置。
- 退出请在托盘菜单或应用菜单中选择退出；强制结束进程可能留下未完结的会话记录（恢复机制会按 `InputDisposition` 审计并提示待核实状态，仍建议正常退出）。

## 4. 数据目录

| 目录 | 路径 | 内容 |
|---|---|---|
| 用户级 | `$ZHUYE_HOME`（若设置，其下直接放 `config.toml`），否则 `~/.zhuye` | 配置、会话 rollout、记忆、权限规则、技能、OAuth 密库、浏览器隔离 profile（`cef-profile` / `browser-profile`）等 |
| 工作区级 | `<workspace>/.zhuye/` | 项目级 memory / skills / 候选技能隔离区 / 计划草稿等 |
| 通用技能目录 | `~/.agents/skills`、`<workspace>/.agents/skills` | 通用 agent 技能目录约定（同名时工作区优先于用户级，`.zhuye` 优先于 `.agents`） |

路径的唯一事实源在引擎 `zhuye_config::paths`；会话归档目录从 `zhuye_rollout::path::default_base()` 派生。烛夜 CLI（[ZhuYe-CLI](https://github.com/Asketisch/ZhuYe-CLI)）与桌面端共享同一份数据目录与模型注册表，可来回切换而不丢状态。

## 5. 功能总览

| 功能区 | 说明 |
|---|---|
| 会话 | 置顶 / 归档 / 按工作区折叠分组的侧栏 + 时间分桶列表；恢复、JSONL 全树回放、重命名、派生（Fork）、外部会话导入、删除；每线程独立持久化草稿；切走会话自动降级保活至后台运行、切回无缝恢复 |
| 输入 | 原生多行编辑器（完整 CJK IME 支持）、`/` 斜杠命令（合并内置/插件/用户命令）、`@` 文件引用、`!` 本地命令面板、剪贴板截图（含 TIFF/BMP/SVG 转码）与文件附件、两级提示词选择器（工具 → 模型变体）、模型组与思考强度切换、权限模式切换 |
| 聊天渲染 | 自研流式 Markdown + Mermaid / LaTeX SVG 光栅化 + 语法高亮 + 图片灯箱；工具连续调用与思考混合活动折叠分组、回合交付物摘要与 `presented` 核心交付徽章（`WorkspaceChanges`）；120Hz 批交付渲染与一键回到底部 |
| 审批与问答 | 工具 / 钩子 / 计划审批弹窗与内联条（允许一次 / 始终允许 / 内联编辑 JSON 参数再授权 `ApproveEdited` / 拒绝）；多题问答选项卡与历史卡片；全 schema MCP Elicitation 表单/URL 面板；计划审阅与执行 |
| 终端 | 原生 `alacritty_terminal` + `portable-pty` GPU 栅格终端页签（CJK 宽字符、SGR 鼠标） |
| 浏览器 | 底部停靠「浏览器」多标签页签与 Chat/Agents 实时预览卡：**安装包默认内置 CEF OSR Sidecar**（开箱即享零拷贝流畅渲染），开发构建或按需回退支持本机 Chrome/Edge/Chromium **CDP**，内置 13 项原生 `browser_*` 工具与 `@playwright/cli` 协同（见 [../plans/browser-control.md](../plans/browser-control.md)） |
| 编排与扩展 | 子代理（异步挂起与来源徽章）、任务板 / 团队 / Squad、目标模式、定时任务、流水线；侧通道 + `/btw` 旁白问答 + 多模型匿名盲测对比（`Arena`）；24 项内置门控/运行时插件（支持 `Standard` / `Pure` 预设一键切换）、官方 Release 插件与端侧 GGUF 模型加速下载、`code-search` 代码检索、候选技能隔离审批队列、HTTP MCP OAuth 2.1 + PKCE |
| 安全与沙箱 | 三层工具权限规则、16 事件 Hooks 守卫、OS 沙箱（Seatbelt / Landlock + seccomp）+ 出站域名白名单（`network_allowlist`）与 `strict_network`、`.git` 写保护三态开关、`zhuye-audit` 审计日志、`PromptGuard` 防注入与 `privacy-masking` 双向脱敏 |
| 观测 | Inspector（上下文 3D 硅晶沙盘与 400 格华夫矩阵、溢出工件读取、Todo、凭证池）、Leaderboard 模型性价比 Pareto 前沿榜、Traces（`model-io` + Span 树 + `Plugins` 提示）、Usage（KPI/趋势/热力图/费率卡）与记忆溯源热度 |
| 模型组与额度 | 模型组（`[[model_group]]`）为唯一接入单元，支持 18 组品牌聚合预设（预设不预置默认模型，API 格式下拉按平台实际协议过滤并联动官方 Base URL，切换区域保持当前协议）与网页 OAuth 授权、组内多账号凭据轮转与 `CircuitBreaker` 熔断监控/复位、`Sticky` / `Rotate` / `Usage` / `ExpiryFirst` 调度策略、`intent_routing`、`tos_avoid` 避险过滤、跨组额度自动切换与 13 家官方用量/余额查询 |

能力接线状态（✅ / 🟡 / ⛔）的权威清单见 [../architecture/capabilities.md](../architecture/capabilities.md)；宿主机 36 域服务与协议规范见 [../architecture/protocol-bridge.md](../architecture/protocol-bridge.md)。

## 6. 应用内更新检查

- 菜单「检查更新」与设置页「检查更新」卡片均探测 GitHub Releases 最新版本（默认面向全球与中国大陆用户优先经 `gh-proxy.com` 加速并自动回退 GitHub 直连与无 API 配额限制的 `latest.json`，可在设置页「更新」或扩展中心切换「自动镜像故障转移 / 直连优先」），展示当前版本、最新版本或错误信息。
- 当前版本为**只检查不自动安装**；发布包随附 `latest.json` 与 `SHA256SUMS.txt` 校验清单，新版本请前往 [GitHub Releases](https://github.com/Asketisch/ZhuYe-Desktop/releases) 下载覆盖安装。
- 检查端点与代理前缀可分别通过环境变量 `ZHUYE_UPDATE_URL`、`ZHUYE_GITHUB_PROXY` 覆盖；应用内下载校验与安装规划见 [../plans/hot-update.md](../plans/hot-update.md)。

## 7. 跨平台状态

| 平台 | 状态 |
|---|---|
| macOS `arm64 (aarch64)` / `x86_64` | ✅ 构建 + L4/L5 门禁 |
| Linux `x86_64` / `arm64 (aarch64)` | ✅ 构建 + L4/L5（`xvfb-run`）门禁（`arm64` 于 `ubuntu-24.04-arm` 发布流水线构建并完成 L4 审计） |
| Windows `x64` / `arm64` | ✅ 构建 + L4/L5 原生窗口（含 `windows-11-arm`）门禁 |

门禁分层说明见 [../../tests/AGENTS.md](../../tests/AGENTS.md)。

## 8. 故障排查

- **macOS 打开 DMG 提示「已损坏，无法打开」** —— 发布包采用 ad-hoc 签名（未经过 Apple 公证），Gatekeeper 对下载应用默认阻拦。执行以下命令解除隔离属性后即可正常打开：

  ```bash
  xattr -cr /Applications/ZhuYe.app   # 或实际安装路径
  ```

- **`binary not found: .../target/release/zhuye-desktop`**（运行 `install.sh` 时）—— 先执行原生构建：`bash scripts/build.sh --bundles=app`（或按平台默认目标）。
- **构建提示找不到 `zhuye-*` crate** —— submodule 未初始化：`git submodule update --init --recursive`。
- **更新检查失败 / 离线环境报错** —— 默认会先尝试 `gh-proxy.com` 再回退 `api.github.com` 与 `latest.json`；若为离线内网或需自定义代理，可在设置页切换「直连优先」、设置 `ZHUYE_GITHUB_PROXY` 或将 `ZHUYE_UPDATE_URL` 指向自建清单端点。
- **浏览器面板提示缺少运行时或无法启动** —— 正式安装包已默认内置 CEF OSR 运行时无需额外下载；若在源码开发构建环境下遇到回退提示，可运行 `scripts/build.sh` 打完整包、设置 `ZHUYE_CEF_DIR`，或确保本机已安装 Chrome / Edge / Chromium（可用 `ZHUYE_BROWSER_EXECUTABLE` 指定可执行文件路径）。

版本历史见 [../development/changelog.md](../development/changelog.md)。
