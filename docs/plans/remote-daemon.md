# 规划：远程守护进程、Tailscale 接入与移动端蓝图

<p align="center">
  <b>中文</b> · <a href="remote-daemon.en.md">English</a>
</p>

> **状态**：**Tailscale 同账号身份认证、配置与凭据持久化（`remote.toml` + `zhuye-secrets`）、完整多路由 P2P HTTP/WebSocket 宿主机服务端（默认端口 `4732`）及跨桌面共享工作区 UI 已落地；独立 OS 后台守护进程包装与移动端原生 App 仍在规划中。**
> **定位**：汇总 Tailscale 桌面端 P2P 共享工作区架构与未来常驻守护 / 移动端扩展蓝图，严格区分「仓库已落地的代码事实」与「待立项实现项」。
> **关联**：[ssh-remote.md](ssh-remote.md)（SSH 远程驱动与 `gh-proxy` 本机/远端 CLI 引导）；[../architecture/capabilities.md](../architecture/capabilities.md) §1/§2。

## 1. 仓库已实现地基（代码事实）

以下模块已编译进 `zhuye-desktop-host` 与 `zhuye-desktop`（GPUI），其中 UI 控制面位于 `RemotePageView`（`NavRoute::Remote`）、侧栏 `+` / `WorkspacePicker`、Tailscale 节点浏览 Dialog 与 `ChatView`：

| 组件 | 位置与职责 | 当前限制 / 事实边界 |
|---|---|---|
| **Tailscale 同账号身份与 Whois 校验** | `crates/desktop-host/src/domain/{tailscale,tailscale_whois}.rs`：解析 `Self.UserID`、`User` 头像/邮箱与全量 `Peer` 设备拓扑；`verify_peer_ip` 执行 Tailnet IP（`100.64.0.0/10` / `fd7a:115c:a1e0::/48` / 回环）校验，并按 `TailscaleTrustMode::{SameUserAuto, SameUserPlusToken, TokenOnly}` 调用 `tailscale whois --json` 自动核验同账号对端 | 默认信任同 Tailscale `UserID` 设备（可在面板收紧为 `+ Token` 或 `仅 Token`） |
| **持久化远端配置与密钥** | `crates/desktop-host/src/state/remote_config.rs`：`RemoteConfig`（`port`、`auto_start_daemon`、`share_workspaces`、`allow_remote_write`、`trust_mode`、`local_cli_pin_submodule`）持久化到 `$ZHUYE_HOME/remote.toml`，`auth_token` 存入 `zhuye-secrets`（`remote.auth_token`） | 应用启动安装 `AgentThread` 后若启用 `auto_start_daemon` 且在 Tailnet 运行即自动拉起服务端 |
| **Tailscale P2P HTTP/WS 宿主机服务端** | `crates/desktop-host/src/tailscale_server/`（经 `status_server.rs` 门面暴露）：提供 `GET /status`、`/v1/identity`、`/v1/workspaces`、`/v1/fs/browse`、`POST /v1/fs/{list,read,write}`、`/v1/search`、`/v1/git/*`、`/v1/sessions*` 与 `GET /v1/ws/{session,pty}`（经 `construct_hosted_thread` 创建隔离托管 `AgentThread`，通过 `*_at` 路径定界辅助确保对端 GUI 前台工作区不受影响） | 写操作受 `allow_remote_write` 与对端工作区路径边界约束；尚未包装 OS 级无窗口独立 daemon |
| **统一 `RemoteTarget` 路由与 P2P 客户端** | `crates/desktop-host/src/state/{remote_target.rs,tailscale_remote/}`、`services/connect/tailscale_mesh.rs`、`services/tailscale_pty.rs`：以 `ts:<node_id>` 与 `$ZHUYE_HOME/tailscale-peers.json` 复用工作区槽位，透明代理 `files` / `search` / `git` / PTY / 会话绑定与 WS 事件泵（含双 `MinimalAgent` 回环 P2P 端到端测试） | `Git`、搜索、读写及交互式终端/Agent 对话均与 SSH 共享同一前端体验 |
| **GPUI 同账号共享工作区界面** | `crates/gpui/src/ui/connect/remote_tailscale_mesh.rs`、`ui/harness/dialogs/tailscale_workspace_dialog.rs`、`sidebar_ws_{ops,row}.rs`、`workspace_picker.rs`、`chat_remote.rs` | 展示登录用户/头像、在线同账号设备与打开目录、`TS` 工作区徽章及「添加为 SSH 主机」快捷入口 |

## 2. 待规划与待实现项

### 2.1 独立常驻守护进程与 OS 服务包装

将当前「随桌面窗口生命周期运行的 P2P HTTP/WS 服务」进一步抽象为可脱离 GUI 常驻的独立后台进程：

- **生命周期管理**：补充 OS 后台托管模板（macOS `launchd`、Linux `systemd --user`、Windows Service）与 PID / 状态探活，支持关闭桌面窗口后会话继续在后台运行并随时重连挂接。
- **跨网穿透补充**：在 Tailscale WireGuard 内网直连之外，按需支持 TLS / 反向代理与多用户 RBAC 细粒度权限控制。

### 2.2 移动端（iOS / 平板）接入蓝图

1. **发现与巡检层（后端就绪）**：移动端可通过 Tailscale MagicDNS 访问 `GET /status`、`/v1/identity` 与 `/v1/workspaces` 查看同账号桌面端在线状态、共享目录与活动会话。
2. **全功能控制层（架构预留，缺原生客户端工程）**：移动端客户端直接对接现有 `/v1/ws/session` 双向 WebSocket 协议流（复用 `zhuye_protocol::{Submission, Event}`），展示流式输出、Diff 与待审批 Takeover 卡片，并保持桌面端作为执行与沙箱权威宿主机。

## 3. 明确未承诺事项

- 当前仓库**不存在**独立的 `zhuye daemon` OS 服务包装（关闭全部桌面窗口时内置 Tailscale 服务端随之停止），也**不存在**可构建打包的原生 iOS / Android 客户端工程或构建脚本。
