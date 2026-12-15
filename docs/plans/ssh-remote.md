# 规划：SSH 远程开发（桌面端 Agent 远程驱动项目）

<p align="center">
  <b>中文</b> · <a href="ssh-remote.en.md">English</a>
</p>

> **状态**：v2 全能力已在纯 Rust `desktop-host` 与 `gpui` 落地（v1 全部能力 + **全量本地 `[[model_group]]` 与加密凭据自动同步**至远端 `~/.zhuye/`、**首次 `known_hosts` 公钥指纹核验/冲突阻断弹窗**、**`zhuye serve --resume` 断线会话保留/远端历史读取与一键重连**、**工作区 Files / Search / Git / Worktree / Dock / Inspector / `@` 文件补全异步双模远端代理**（远端文件页显式提示本地 LSP 停用；远端 Worktree 打开切换远端会话 `cwd`）、**Windows -> Linux 跨平台加固**（独立 `zhuye-ssh-askpass` 二进制 + `ZHUYE_ASKPASS_SELF` 兜底、`CREATE_NO_WINDOW`、`UserKnownHostsFile`、`ssh`/`ssh-keygen`/`ssh-keyscan` 自动发现）），已在 `macOS -> Linux` 实机走通 v2 全链路验收，并在 GitHub Actions 增加 `ssh-windows-e2e`（`windows-latest` 安装上游 Release 后真实 `sshd` / `ssh.exe` 闭环；CI 采用 runner 密钥 + `administrators_authorized_keys` 公钥 BatchMode——Server 2025 镜像 sshd 对会话内新建账户 `lookup_sid` 恒 1332、密码路径恒 4625 `NOUSER`，`askpass` 密码链路由 Unix 侧单测与双机直验覆盖）。
> **待办**：物理 `Windows -> Linux` 双机实机硬件运行验收、侧栏独立「远程」分组及反向 `RemoteTool` 注册（`Op::RegisterTools`）。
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
| Windows → Linux | ✅ 工程与 CI 闭环，待物理双机终验 | 自研 `zhuye-ssh-askpass.exe` + `ZHUYE_ASKPASS_SELF` + `CREATE_NO_WINDOW` + 系统 OpenSSH / Git Bash 自动发现；`windows-latest` CI 安装上游 CLI 并以公钥 BatchMode 走真实 `ssh.exe` 闭环（Server 2025 镜像 sshd 密码路径缺陷，见 §5），`windows_ssh_acceptance.py` 供双机直验 |
| macOS/Windows → macOS 远端 | 🟡 理论可行，待实机验证 | 上游发布 Darwin 产物，bootstrap 与 POSIX 代理流程同样适用 |
| 任意 → Windows 远端 | ⛔ 非目标场景 | 远端代理假设 POSIX shell 与 `zhuye serve` 目标 |

- **认证、公钥核验与前置**：建连/探测/bootstrap/拉历史前先经 `known_hosts.rs`（`ssh-keygen -F` + `ssh-keyscan` + `ssh-keygen -lf -`）预检公钥并在未信任或密钥冲突时弹窗提示或硬阻断（绝不在未信任前发送 `SSH_ASKPASS` 密码）。显式透传 `UserKnownHostsFile` 与 `StrictHostKeyChecking=yes`；默认空工作目录由登录 shell 解析 `$HOME`，`config_sync.rs` 将全量 `[[model_group]]` 与引用 `secret://` 经 stdin 写入远端（首次备份 `config.toml.bak` 并保留远端 `[mcp_servers]`/`[sandbox]`/`[plugins]`/`[hooks]`）。
- **远端免 sudo 自动与一键安装**：`crates/desktop-host/src/state/remote/bootstrap.rs` 与 `bootstrap_relay.rs`、`connect_flow.rs` 协同工作——`browse_remote_dirs` 顺带探测远端 `zhuye` 状态与 OS/架构，建连或 `--resume` 遇到 `zhuye` 缺失（`not found` / exit 127）时自动触发安装并注入 `REMOTE_PATH_PRELUDE`（确保 `~/.local/bin` 在 `sh -lc` 下可解析）。脚本随全局 `DownloadAccelerationOptions` 优先通过 `gh-proxy.com` 拉取 `/releases/latest/download/SHA256SUMS.txt`（失败再回退 `releases.atom` / `/releases/latest` 重定向 / GitHub API），下载并校验 Linux `.tar.gz` 或 macOS `.dmg`（`hdiutil attach` 无头提取）安装至 `~/.local/bin` 后自检 `--version`；若远端处于无出站网络内网或缺少 `curl`/`wget`（exit 6/7），自动由桌面端经 `gh-proxy.com` 下载校验后通过 SSH `stdin` 推送安装。

## 3. 现已实现的代码架构

1. **宿主机状态与传输**（`crates/desktop-host/src/state/remote.rs`、`crates/desktop-host/src/state/remote/`）：
   - 拆分子模块：`transport`（跨平台 `ssh`/`ssh-keygen`/`ssh-keyscan` 解析、`CREATE_NO_WINDOW`、`< 100` 字节 Unix ControlMaster、`REMOTE_PATH_PRELUDE`）、`askpass`（Unix `0o700` 脚本 + Windows `zhuye-ssh-askpass.exe` 零特殊字符损坏）、`known_hosts`（指纹预检/冲突阻断/原子写入）、`config_sync`（全量 `[[model_group]]` + `zhuye secrets set` stdin 同步）、`sessions`（`RemoteConnState::Connected`/`Disconnected`、远端 `sessions/**/*.jsonl` 列表与 rollout 拉取）、`pump`（意外 EOF 保留句柄并合成 `TurnAborted` + `Error(remote_ssh_disconnected)`）、`workspace_proxy`（POSIX 工作区边界防护与命令执行）、`bootstrap` & `bootstrap_relay`（`gh-proxy.com` 加速安装 + 桌面端中继兜底）、`connect_flow`（建连阶段推送与缺失自动 bootstrap 重试）。
   - 前台插槽 `foreground_remote` 置位后，断开态拒绝静默回落本地；`ZHUYE_REMOTE_SSH_BIN` 与 `ZHUYE_REMOTE_KNOWN_HOSTS` 供自动化测试隔离使用。
2. **宿主服务面**（`crates/desktop-host/src/services/{connect/{remote,remote_ops},files,search,git}/`）：
   - 连接服务新增 `save_remote_host_options`、`inspect_remote_host_key`、`trust_remote_host_key`、`remote_resume_with_password`、`list_remote_history_sessions`、`remote_switch_cwd` 与 `clear_foreground_remote`。
   - `files` / `search` / `git` 全量提供 `*_async` 异步双模入口，检测 `foreground_remote_target` 后透明路由至远端 SSH 工作区/Git 执行器。
3. **GPUI 控制视图与工作台**（`crates/gpui/src/ui/{connect,conversation,workbench,harness,input}/`）：
   - `RemotePageView`（`known_hosts_dialog`、`remote_actions`、`remote_history`、`remote_ssh`）：支持模型同步开关、自定义 `ssh` 路径、空 `cwd` 默认 `$HOME`、首次指纹核验弹窗、历史列表与 `--resume` 恢复。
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
