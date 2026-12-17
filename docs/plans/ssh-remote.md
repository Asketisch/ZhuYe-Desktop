# 规划：SSH 远程开发（桌面端 Agent 远程驱动项目）

<p align="center">
  <b>中文</b> · <a href="ssh-remote.en.md">English</a>
</p>

> **状态**：v2 全能力（含 submodule 版本锁定与同源 `gh-proxy` 本机/远端 CLI 引导）已解耦封装至可选 `remote-connect` Sidecar 扩展（`crates/remote-ipc/` + `crates/remote-host/` / `zhuye-remote-host[.exe]` + `Asketisch/ZhuYe-Plugins` `remote-connect` 扩展包，宿主机经 `crates/desktop-host/src/remote_ext/` 按需拉起，洁净安装包默认零启动探测、零端口监听，旧独立 `zhuye-ssh-askpass` 二进制已并入扩展自举）。扩展启用后支持 **上游 `zhuye-agent` submodule 版本 SSOT 锁定与 `CliPinPolicy`**、**全量本地 `[[model_group]]` 与加密凭据自动同步**至远端 `~/.zhuye/`、**首次 `known_hosts` 公钥指纹核验/冲突阻断弹窗**、**`zhuye serve --resume` 断线会话保留/远端历史读取与一键重连**、**工作区 Files / Search / Git / Worktree / Dock / Inspector / `@` 文件补全异步双模远端代理**、**本机 `$ZHUYE_HOME/bin/zhuye` 与 SSH 远端版本不匹配自动升级 / `DesktopRelayFirst` 中继下发**、以及 **Windows -> Linux 跨平台加固**。已在 `macOS -> Linux` 实机走通 v2 全链路验收，并在 GitHub Actions 增加 `ssh-windows-e2e`（`windows-latest` 安装上游 Release 与扩展后真实 `sshd` / `ssh.exe` 闭环）。
> **待办**：物理 `Windows -> Linux` 双机实机硬件运行验收、物理 `Windows` 远端 `OpenSSH` bootstrap 实机验证及反向 `RemoteTool` 注册（`Op::RegisterTools`）。
> **目标**：桌面端经 SSH 连接远端主机，Agent 会话在远端运行（远端 `cwd`、远端工具执行、远端 rollout 持久化），桌面端 GPUI 原生界面无差别消费事件流。
> **关联**：[remote-daemon.md](remote-daemon.md)（同构形态的常驻守护与 TCP/Tailscale 蓝图）；[../architecture/capabilities.md](../architecture/capabilities.md) §1/§2；[../architecture/protocol-bridge.md](../architecture/protocol-bridge.md)。

## 1. 接缝决策

**会话层接缝**：远端运行 `zhuye serve`（常驻 stdio JSONL 服务，一进程对应一个 `AgentThread`），桌面端通过 OpenSSH 子进程 `stdin/stdout` 作为协议客户端接入。

不采用另外两条接缝的原因：

- **工具层代理**：上游内置文件与 Shell 工具均面向本机进程与文件系统，OS 沙箱（Seatbelt / Landlock）作用于本机内核，无法跨机透明代理且缺少虚拟化 `ToolContext` 的中间抽象。
- **宿主层 URL 化**：`WorkspaceState` / `AgentConfig.workspace` / `ToolContext.workspace` 全链路为 `PathBuf`，直接改造为 `ssh://` 属于引擎重大侵入改动。

选择会话层接缝的优势：`zhuye-protocol` 协议信封传输无关，`zhuye serve` 的 stdio 接口已就绪，**v1 对上游引擎零侵入**，沙箱 / 权限 / rollout / 记忆均在远端闭环，运行语义与本地一致。

## 2. 平台矩阵与远端引导

| 桌面端 → 远端 | 状态 | 说明 |
|---|---|---|
| macOS → Linux | ✅ v2 实机已验收 | 系统 OpenSSH + ControlMaster 短路径；`known_hosts` 首次弹窗、`[[model_group]]` 全量同步、远端文件/Git 代理与 `--resume` 实机全链路通过 |
| Windows → Linux | ✅ 工程与 CI 闭环，待物理双机终验 | 扩展自研 `zhuye-remote-host.exe` 内置 `ZHUYE_ASKPASS_SELF` + `CREATE_NO_WINDOW` + 系统 OpenSSH / Git Bash 自动发现（不再单独分发独立 askpass 二进制）；`windows-latest` CI 安装上游 CLI 与本地扩展后以公钥 BatchMode 走真实 `ssh.exe` 闭环（Server 2025 镜像 sshd 密码路径缺陷，见 §5），`windows_ssh_acceptance.py` 供双机直验 |
| macOS/Windows → macOS 远端 | 🟡 理论可行，待实机验证 | 上游发布 Darwin 产物，bootstrap 与 POSIX 代理流程同样适用 |
| 任意 → Windows 远端 | ⛔ 非目标场景 | 远端代理假设 POSIX shell 与 `zhuye serve` 目标 |

- **认证、公钥核验与前置**：建连/探测/bootstrap/拉历史前先经 `known_hosts.rs`（`ssh-keygen -F` + `ssh-keyscan` + `ssh-keygen -lf -`）预检公钥并在未信任或密钥冲突时弹窗提示或硬阻断（绝不在未信任前发送 `SSH_ASKPASS` 密码）。显式透传 `UserKnownHostsFile` 与 `StrictHostKeyChecking=yes`；默认空工作目录由登录 shell 解析 `$HOME`，`config_sync.rs` 将全量 `[[model_group]]` 与引用 `secret://` 经 stdin 写入远端（首次备份 `config.toml.bak` 并保留远端 `[mcp_servers]`/`[sandbox]`/`[plugins]`/`[hooks]`）。
- **submodule 版本锁定与 `gh-proxy` 本机 / 远端引导**：`domain/submodule_cli.rs` 编译期嵌入 `zhuye-agent/Cargo.toml` 版本（支持 `SubmodulePinned` / `SubmoduleStrict` / `TrackLatest` 策略与 Linux `.tar.gz`、macOS `.dmg`、Windows `.zip` 六大目标映射）；`services/connect/local_cli.rs` 提供本机 `$ZHUYE_HOME/bin/zhuye[.exe]` 一键下载安装与命令行运行；远端 SSH 支持 `BootstrapStrategy::{DesktopRelayFirst, RemoteDirectFirst, RelayOnly}`，`connect_flow.rs` 与 `bootstrap_win.rs` 在缺失、版本不匹配或无出站网络时自动经桌面端 `gh-proxy.com` / `gh-proxy.org` / `ghfast.top`（随全局 `DownloadAccelerationOptions` 与本地缓存 `cache/remote-cli/`）下载校验后通过 SSH / PowerShell 中继安装或升级。

## 3. 现已实现的代码架构

1. **扩展协议、Sidecar 与宿主机桥接**（`crates/remote-ipc/`、`crates/remote-host/`、`crates/desktop-host/src/{remote_ext,state/remote.rs}`）：
   - `crates/remote-host/src/ssh/` 承载 `transport`、`askpass`（`ZHUYE_ASKPASS_SELF`）、`known_hosts`、`config_sync`、`sessions`、`pump`、`workspace_proxy`、`cli_archive`（`.tar.gz` / `.zip` / `.dmg` 解压与缓存复用）、`bootstrap`、`bootstrap_win`、`bootstrap_relay` 与 `connect_flow`（版本校验与 `DesktopRelayFirst` 自动重试）；宿主机仅保留轻量 `remote.rs` 目标槽，通过 `remote_ext/` 与扩展进程长度前缀 JSON IPC 通信。
   - 前台插槽 `foreground_remote` 置位后，断开态拒绝静默回落本地；`ZHUYE_REMOTE_SSH_BIN` 与 `ZHUYE_REMOTE_KNOWN_HOSTS` 供自动化测试隔离使用。
2. **宿主服务面**（`crates/desktop-host/src/services/{plugins/remote_connect,connect/{local_cli,remote,remote_ops},files,search,git}/`）：
   - 插件管理提供 `remote_connect_status` / `install_remote_connect_via_mirror`（`gh-proxy.com` + `SHA256SUMS.txt`） / `install_remote_connect_local` / `toggle` / `uninstall`；连接服务暴露 `local_cli_status` / `install_local_cli*` / `run_local_cli_command`、`save_remote_host_full`、`inspect_remote_host_key`、`trust_remote_host_key`、`remote_resume_with_password`、`list_remote_history_sessions`、`remote_switch_cwd` 与 `clear_foreground_remote`。
   - `files` / `search` / `git` 全量提供 `*_async` 异步双模入口，检测 `RemoteTarget::{Ssh, TailscalePeer}` 后透明路由至扩展侧执行器。
3. **GPUI 控制视图与工作台**（`crates/gpui/src/ui/{knowledge/extensions,connect,conversation,settings,workbench,harness,input}/`）：
   - 未安装或停用 `remote-connect` 时，Sidebar `+` / `⋯` 与 `WorkspacePicker` 隐藏 SSH / Tailscale 入口，`RemotePageView` 与面板提示引导至 Extension Center 的 `RemoteConnectCard` 一键安装启用。
   - 启用后，`RemotePageView`（`mirror_accel_bar`、`remote_local_cli`、`known_hosts_dialog`、`remote_actions`、`remote_history`、`remote_ssh`）提供本机 CLI 版本卡片、`gh-proxy` 加速前缀切换（同步于设置页 `Settings`）、模型同步、自定义 `ssh` 路径、首次指纹核验弹窗、历史列表与 `--resume` 恢复；`ssh_workspace_dir` 对话框展示远端 CLI 版本不一致警告。
   - `ChatView`（`chat_remote` / `chat_header`）：顶栏展示 `SSH · host · cwd` 徽章，断线时展示阻塞回落告警横幅与一键 `--resume` 重连按钮（并支持 `known_hosts` 弹窗）。
   - `FilesPageView` / `GitPageView` / `GitWorktreeSection` / `Dock` / `Inspector` / Composer `@` & 分支选择器全量迁移至异步双模 API；远端文件页显式标识「本地 LSP 停用」，远端 Worktree 打开操作切换远端会话 `cwd`。

## 4. 后续演进与诚实边界

- **工作区边界**：远端 LSP 语言服务器尚不在本地代理，`FilesPageView` 在远端态显式禁用并提示；其余工作区文件浏览/编辑/搜索与 Git 分期/提交/分支/Worktree 均已远端化。
- **反向工具注册**：点亮 [../architecture/capabilities.md](../architecture/capabilities.md) §2 记录的 `Op::RegisterTools` / `Op::ToolExecutionResponse` / `EventMsg::ToolExecutionRequest`，允许远端 Agent 按需调桌面终端或本地预览。
- **独立侧栏分组**：按需在会话侧栏增加独立「远程」折叠分区展示活跃与断线可恢复 SSH 会话。
- **常驻 TCP/TLS 守护进化**：见 [remote-daemon.md](remote-daemon.md)。

## 5. 风险

- 纯密钥 `BatchMode` 强制依赖密钥认证与预先写入的 `known_hosts`（密码模式下亦需远端已完成首次主机指纹确认或可信赖网络），连接失败时 `askpass.rs` 会收集 `stderr` 上报具体 SSH/服务端诊断。
- Windows Server 2025 runner 镜像 sshd 对会话内新建本地账户 `get_passwd`/`lookup_sid` 恒报 1332（`ERROR_NO_MAPPING`），密码路径表现为凭据校验成功后紧跟一次空用户名 LSA 登录失败（4625 `NOUSER`/`0xc0000064`，双客户端复现），故 `ssh-windows-e2e` CI 采用 runner 密钥 + `administrators_authorized_keys` 公钥 BatchMode 驱动 `runneradmin`；`askpass` 密码链路在 Windows CI 上未覆盖，由 Unix 侧单测与双机直验兜底。
- 每个远端会话独立持有子进程边界，网络瞬断需在 UI 明确标识断开态并提供基于远端 rollout 的恢复入口。
- 远端 `zhuye` CLI 需先具备模型组配置（`~/.zhuye/config.toml`）方能启动 `serve`，否则握手阶段将如实透传服务端配置缺失报错。
