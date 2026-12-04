# 01 · 安装、构建与目录结构

<p align="center">
  <b>中文</b> · <a href="01-install-and-launch.en.md">English</a>
</p>

本章说明如何从构建脚本或源码安装与运行烛夜（ZhuYe Desktop），处理平台安全提示，了解命令行启动参数，并掌握用户级与项目级数据目录中每个文件的作用。

---

## 1.1 系统与环境要求

### 运行桌面端

| 平台 | 图形与系统后端要求 | 说明 |
|---|---|---|
| **macOS** | 支持 Metal 的 Apple Silicon（arm64）或 Intel（x86_64） | 推荐系统：macOS 13+；源码附带 `Info.plist` 与 `.entitlements` |
| **Linux** | Vulkan GPU 驱动 + X11 / Wayland 会话 | 系统沙箱基于 Landlock（内核不支持时给出状态诊断）；发行打包需 `dpkg-deb`（`.deb`）或可选 `appimagetool`（`.AppImage`） |
| **Windows** | DirectX 12（DX12）兼容 GPU 驱动（Windows 10/11） | 可选 WiX Toolset 用于生成 `.msi` 安装包 |

### 从源码编译或运行扩展插件

- **Rust 工具链**：Rust 1.85+（Workspace 使用 `edition = "2024"`）；
- **基础工具**：`git`、C/C++ 编译器（`cc` / Xcode Command Line Tools / MSVC），以及部分原生依赖所需的 `cmake` / `pkg-config`；
- **浏览器**：若要使用内置受控浏览器面板（或 `browser` 插件），本机需安装 Chrome / Chromium 浏览器；
- **子模块初始化**：构建前确保已初始化 `zhuye-agent/` 子模块（若尚未检出，可执行 `git submodule update --init --recursive`）。

---

## 1.2 从源码运行与打包安装

### 日常开发直跑

在仓库根目录执行：

```bash
cargo run -p zhuye-gpui --bin zhuye-desktop
```

### 使用构建脚本 `scripts/build.sh`

`scripts/build.sh` 会自动检测当前操作系统，编译 `zhuye-gpui`（可执行产物名 `zhuye-desktop`）并打包为各平台原生分发产物：

```bash
# 当前平台默认打包（macOS: app,dmg | Linux: deb | Windows: exe）
bash scripts/build.sh

# 使用 release-fast 配置（关闭 LTO，编译约快 2 倍，适合本地频繁调试）
bash scripts/build.sh --fast

# 离线与锁定依赖构建
bash scripts/build.sh --offline --locked

# macOS 构建通用二进制（arm64 + x86_64 Universal）
bash scripts/build.sh --universal

# 覆盖打包目标清单
# macOS 可选: app,dmg | Linux 可选: deb,appimage | Windows 可选: exe,msi
bash scripts/build.sh --bundles=app,dmg

# 指定 rustc 目标三元组
bash scripts/build.sh --target=x86_64-apple-darwin

# macOS 快速替换既有 ZhuYe.app 内的二进制并重签（开发迭代提速）
bash scripts/build.sh --sync-app

# 仅打印命令不实际执行
bash scripts/build.sh --dry-run
```

常用环境变量覆盖：

- `SIGNING_IDENTITY`：macOS 代码签名身份，默认为 `-`（ad-hoc 本地签名）；
- `CARGO_BUILD_ARGS`：追加到 `cargo build` 的额外参数（空格分隔）。

> 注：旧版本脚本的 `--no-frontend` 参数已不再需要，若误传仅会打印提示信息并忽略。

### 使用安装脚本 `scripts/install.sh`

打包完成后可将二进制与 macOS `.app` 安装到用户目录：

```bash
# 默认安装可执行文件到 /usr/local/bin/zhuye-desktop，
# 并在 macOS 上将 ZhuYe.app 复制到 ~/Applications/ZhuYe.app
bash scripts/install.sh

# 自定义安装路径
bash scripts/install.sh --prefix=$HOME/.local/bin --app-dir=/Applications

# 演练模式（仅打印命令）
bash scripts/install.sh --dry-run
```

`install.sh` 支持通过 `ZHUYE_INSTALL_BIN` 与 `ZHUYE_INSTALL_APP` 环境变量指定交叉编译产物的源路径；若目标二进制尚未构建，脚本会提示先运行 `bash scripts/build.sh --bundles=app`。

---

## 1.3 macOS 首次启动 Gatekeeper 处理

使用默认 ad-hoc 签名（`SIGNING_IDENTITY=-`）构建或下载未经 Apple 公证（Notarize）的 `.app` / `.dmg` 后，首次双击打开可能出现“应用已损坏”或“无法验证开发者”提示。此时只需在终端清除隔离属性后重新打开：

```bash
xattr -cr ~/Applications/ZhuYe.app
```

（若安装到 `/Applications/ZhuYe.app`，请相应替换路径。）

---

## 1.4 启动参数与窗口行为

### 命令行参数

二进制 `zhuye-desktop` 支持以下参数：

```bash
zhuye-desktop --help      # 或 -h：打印版本与用法后退出
zhuye-desktop --version   # 或 -V：打印当前版本号（如 zhuye-desktop 0.0.8）后退出
zhuye-desktop             # 启动桌面 GUI 窗口
```

### 窗口与进程行为

- 初始窗口默认尺寸为 **1280 × 840**，默认位置为屏幕坐标 `(120, 80)`（标题栏与窗口控制按平台原生适配；macOS 使用隐藏标准标题栏并融合自绘交通灯区域）。
- **macOS 关闭窗口不退出进程**：按 `Cmd+W` 或关闭主窗口会隐藏应用（`cx.hide()`）并驻留在菜单栏托盘与 Dock 中，后台会话与定时任务持续运行；点击托盘图标、使用托盘菜单「打开主窗口」或按全局热键 `Cmd+Shift+Space` 可随时重新唤出，完全退出需按 `Cmd+Q` 或在托盘选择退出。
- **Linux / Windows 关闭即关闭窗口**：当前实现中按下 `Cmd/Ctrl+W` 会移除主窗口。

---

## 1.5 数据目录结构（用户级与项目级）

烛夜所有持久化文件均以 `zhuye_config::paths` 与 `zhuye_rollout::path::default_base()` 为唯一路径来源：

- **用户级数据根目录**：优先读取非空环境变量 **`$ZHUYE_HOME`**，未设置时默认 **`~/.zhuye/`**（即用户主目录下的 `.zhuye` 文件夹）；
- **项目级配置目录**：任意工作区根目录下的 **`<workspace>/.zhuye/`**（项目级定义通常优先于用户级，或与其合并）。

### 用户级目录 `~/.zhuye/` 文件清单

| 路径 | 用途 | 写入主体 |
|---|---|---|
| `~/.zhuye/config.toml` | 主配置文件（活跃组、模型组、路由、沙箱、Hooks、MCP、LSP、插件启用/参数等） | 设置界面 / 人工编辑（支持热重载） |
| `~/.zhuye/gpui-prefs.json` | 桌面 UI 偏好（主题、语言、UI 布局状态、草稿 `drafts`、LSP 按语言开关、置顶列表、工作区别名、逐会话审批策略/模式/提示词选择、提示音等） | 客户端自动原子写入 |
| `~/.zhuye/desktop.json` | 桌面宿主级偏好：`active_agent`（默认 `"default"`）、`agents_md_max_bytes`（`AGENTS.md` 单文件注入上限）、`menu_locale`（原生菜单与托盘语言） | 客户端设置页 / 切换活跃 Agent |
| `~/.zhuye/workspaces.json` | 已添加工作区列表与最近工作区记录（启动时恢复最近非隐藏且仍存在的目录） | 工作区操作 |
| `~/.zhuye/permissions.toml` | 用户级持久化工具权限规则（`allow` / `ask` / `deny`） | 权限页 / 审批「始终允许」 |
| `~/.zhuye/approval_allowlist.json` | 兼容审批白名单记录 | 审批服务 |
| `~/.zhuye/AGENTS.md` | 全局用户指令（在设置 → 个性化中编辑，会与工作区 `AGENTS.md` 合并注入） | 设置 → 个性化 / 人工编辑 |
| `~/.zhuye/persona.toml` | 用户级人格档案（`name` / `voice` / `principles` / `soul`） | 人工编辑 |
| `~/.zhuye/preferences.json` | 模型自动学习到的用户偏好及确认状态（`pending` / `active` / `rejected`） | `preference` 工具 / CLI |
| `~/.zhuye/agents/*.md` | 用户级 Agent 定义文档（Markdown + YAML frontmatter） | 设置 → 子智能体 |
| `~/.zhuye/subagents/*.md` | 用户级子代理规格文档 | 子智能体面板 / 人工编写 |
| `~/.zhuye/prompts/*.md` | 用户级自定义提示词模板 | 提示词页 / 人工编写 |
| `~/.zhuye/commands/*.md` | 用户级自定义 `/` 斜杠命令模板 | 人工编写 |
| `~/.zhuye/skills/` | 用户级技能目录（含本地安装与 `skills.sh` 安装的技能文件夹） | 扩展中心 → 技能 / 手动放入 |
| `~/.zhuye/plugins/` | 插件目录：`installed_plugins.json`（安装账本）、`marketplaces.json`（已注册市场）、`cache/`（已安装插件源码/二进制/WASM） | 插件系统 |
| `~/.zhuye/exports/` | 会话导出目录（侧栏导出 Markdown 的默认保存位置） | 会话导出功能 |
| `~/.zhuye/notes/` | 只读会话笔记存储目录 | 会话笔记服务 |
| 会话归档目录（位于 `~/.zhuye/` 下的 rollout 归档根目录） | 每个会话的完整 JSONL 对话与工具/轨迹事件流 | 引擎自动落盘 |

### 项目级目录 `<workspace>/` 文件清单

| 路径 | 用途 |
|---|---|
| `<workspace>/AGENTS.md` | 工作区级项目说明（可通过 `/init` 命令由 Agent 自动生成或增量更新） |
| `<workspace>/.zhuye/permissions.toml` | 项目级权限规则（与用户级规则合并生效） |
| `<workspace>/.zhuye/persona.toml` | 工作区级 Persona（优先级高于全局 `~/.zhuye/persona.toml`） |
| `<workspace>/.zhuye/agents/*.md` | 工作区级 Agent 定义 |
| `<workspace>/.zhuye/subagents/*.md` | 工作区级子代理 Markdown 规格 |
| `<workspace>/.zhuye/prompts/*.md` | 工作区级提示词模板 |
| `<workspace>/.zhuye/commands/*.md` | 工作区级自定义 `/` 斜杠命令 |
| `<workspace>/.zhuye/` 内关联文件（含 `.agents/skills/`） | 工作区通用技能目录（`.agents/skills/` 与 `~/.zhuye/skills/` 均可被技能发现扫描到） |

> 💡 **迁移或备份数据**：所有个人配置、会话记录、记忆、插件、自定义规则都存放在 `~/.zhuye/`（或 `$ZHUYE_HOME`）内。重装或换机时完整备份该目录即可保留全部数据。

---

## 1.6 自动更新检查

桌面端内置了轻量更新检查器（位于「设置 → 常规」底部卡片，以及原生应用菜单的「检查更新」）：

1. 应用通过系统 `curl` 访问 Release API（默认地址为 `https://api.github.com/repos/Asketisch/ZhuYe-Desktop/releases/latest`）。
2. 如需指向自建镜像或私服发布清单，可在启动前设置环境变量 **`ZHUYE_UPDATE_URL`**。
3. 客户端会对比远端版本号（跳过 prerelease）与当前版本 `0.0.8`：
   - 若有新版本，会在卡片显示可用版本号与版本页面跳转按钮（调用系统默认浏览器打开 Release 页面下载新包）；
   - 当前版本已最新或检查失败时，会显示对应状态说明。

---

## 1.7 构建缓存清理与卸载

- **清理 Rust 构建缓存与冗余产物**：仓库内提供磁盘治理脚本：
  ```bash
  bash scripts/gc.sh --help
  ```
- **彻底卸载桌面端与数据**：
  1. 删除应用程序包或可执行文件（例如 `~/Applications/ZhuYe.app`、`/usr/local/bin/zhuye-desktop`）；
  2. 如需清除所有本地配置、会话历史、缓存与插件，删除 `~/.zhuye/`（或自定义 `$ZHUYE_HOME` 指向的目录）。
