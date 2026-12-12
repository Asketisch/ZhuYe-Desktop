# 规划：SSH 远程开发（桌面端 Agent 远程驱动项目）

<p align="center">
  <b>中文</b> · <a href="ssh-remote.en.md">English</a>
</p>

> **状态**：v1 核心回路已在纯 Rust `desktop-host` 与 `gpui` 实现（Host 注册表 + SSH 登录 shell 传输 + 握手 + 前台插槽提交路由 + 事件泵 + 断开清理 + 远端一键安装 `zhuye` CLI），`tests/` L3 已以 stub `ssh`（`ZHUYE_REMOTE_SSH_BIN`）全链路覆盖；当前在导航与设置入口**受控隐藏**，待实机 SSH 验收后开放。
> **待办**：实机验收（`macOS -> Linux` 与 `Windows -> Linux`）；后续增量（反向 `RemoteTool` 注册、文件/Git 面板远端化、侧栏「远程」分组、`serve resume` 切回恢复、`known_hosts` 首连引导）。
> **目标**：桌面端经 SSH 连接远端主机，Agent 会话在远端运行（远端 `cwd`、远端工具执行、远端 rollout 持久化），桌面端 GPUI 原生界面无差别消费事件流。
> **关联**：[remote-daemon.md](remote-daemon.md)（同构形态的常驻守护与 TCP/Tailscale 蓝图）；[../architecture/capabilities.md](../architecture/capabilities.md) §2「有意不接线与受控隐藏」；[../architecture/protocol-bridge.md](../architecture/protocol-bridge.md)。

## 1. 接缝决策

**会话层接缝**：远端运行 `zhuye serve`（常驻 stdio JSONL 服务，一进程对应一个 `AgentThread`），桌面端通过 OpenSSH 子进程 `stdin/stdout` 作为协议客户端接入。

不采用另外两条接缝的原因：

- **工具层代理**：上游内置文件与 Shell 工具均面向本机进程与文件系统，OS 沙箱（Seatbelt / Landlock）作用于本机内核，无法跨机透明代理且缺少虚拟化 `ToolContext` 的中间抽象。
- **宿主层 URL 化**：`WorkspaceState` / `AgentConfig.workspace` / `ToolContext.workspace` 全链路为 `PathBuf`，直接改造为 `ssh://` 属于引擎重大侵入改动。

选择会话层接缝的优势：`zhuye-protocol` 协议信封传输无关，`zhuye serve` 的 stdio 接口已就绪，**v1 对上游引擎零侵入**，沙箱 / 权限 / rollout / 记忆均在远端闭环，运行语义与本地一致。

## 2. 平台矩阵与远端引导

| 桌面端 → 远端 | 状态 | 说明 |
|---|---|---|
| macOS → Linux | ✅ 设计主场景 | 系统自带 OpenSSH；密钥免密 + 远端 `zhuye`（支持 bootstrap 一键安装） |
| Windows → Linux | 🟡 可用，前置较多 | Windows OpenSSH 客户端为可选组件（缺失时给出引导或通过 `ZHUYE_REMOTE_SSH_BIN` 指定 Git 自带 `ssh`）；带口令私钥需 `ssh-agent` |
| macOS/Windows → macOS 远端 | 🟡 理论可行，待实机验证 | 上游发布 Darwin 产物，bootstrap 流程同样适用 |
| 任意 → Windows 远端 | ⛔ 非目标场景 | 未验证且暂不承诺支持 |

- **共同前置**：全程使用 `ssh -o BatchMode=yes -o ConnectTimeout=10` 密钥免密（不支持交互式密码）；**首次连接前 `known_hosts` 需已包含目标主机**，否则 BatchMode 会直接拒绝主机密钥确认。
- **远端免 sudo 一键安装**：`crates/desktop-host/src/state/remote/bootstrap.rs` 经 `ssh` 向远端发送 POSIX sh 脚本（全部远端执行统一经登录 shell `sh -lc`，保证 `~/.local/bin` 进入 `PATH`），探测 OS/架构后拉取上游 release 包安装并自检版本。

## 3. 现已实现的代码架构

1. **宿主机状态与传输**（`crates/desktop-host/src/state/remote.rs`、`crates/desktop-host/src/state/remote/`）：
   - `RemoteManager` 维护活跃 `RemoteSessionHandle`（子进程、`stdin`、异步事件泵与 `CancellationToken`）。
   - 主机注册表持久化于 `$ZHUYE_HOME/remote-hosts.json`（经 `zhuye_config::paths::data_path(&["remote-hosts.json"])` 读写，避免修改上游 `ZhuyeConfig` schema）。
   - 前台插槽 `foreground_remote` 置位后，`submit` / `submit_op` 将 `Submission` 写入远端 `zhuye serve` 的 `stdin`；远端 `stdout` 逐行解码为 `zhuye_protocol::Event`，前台注入 `session_tx`、后台注入 `background_tx`。
   - `ZHUYE_REMOTE_SSH_BIN` 允许测试注入 stub OpenSSH 二进制。
2. **宿主服务面**（`crates/desktop-host/src/services/connect/remote.rs`）：
   - `list_remote_hosts` / `save_remote_host` / `remove_remote_host` / `test_remote_host` / `bootstrap_remote_host`
   - `remote_connect` / `remote_bind` / `remote_disconnect` / `list_remote_sessions`
3. **GPUI 控制视图**（`crates/gpui/src/ui/connect/{remote_page,remote_ssh}.rs`）：
   - `NavRoute::Remote` 对应 `RemotePageView`（含主机 CRUD、连通探测、CLI 引导安装与活跃远程会话绑定/断开），当前在导航与设置入口保持受控隐藏，待真机验收通过后放开展示。

## 4. 后续演进与诚实边界

- **工作区边界**：远端工作区尚未适配本地文件树、代码编辑器与 Git 面板，切换至远端会话时相关侧栏/文件面板应显式呈现「远端暂不支持」状态。
- **反向工具注册**：点亮 [../architecture/capabilities.md](../architecture/capabilities.md) §2 记录的 `Op::RegisterTools` / `Op::ToolExecutionResponse` / `EventMsg::ToolExecutionRequest`，允许远端 Agent 按需调桌面终端或本地预览。
- **切回恢复与列表分组**：补齐 `zhuye serve --resume` 断线/切回续接与会话侧栏「远程」分组。
- **常驻 TCP/TLS 守护进化**：见 [remote-daemon.md](remote-daemon.md)。

## 5. 风险

- SSH BatchMode 强制依赖密钥认证与预先写入的 `known_hosts`，连接失败错误文案需直指密钥与首次手动 `ssh` 检查项。
- 每个远端会话独立持有子进程边界，网络瞬断需在 UI 明确标识断开态并提供基于远端 rollout 的恢复入口。
- 远端 `zhuye` CLI 与桌面嵌入式引擎协议主版本若存在偏差，建连探测阶段需给出兼容警告。
