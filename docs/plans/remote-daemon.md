# 规划：远程守护进程、Tailscale 接入与移动端蓝图

<p align="center">
  <b>中文</b> · <a href="remote-daemon.en.md">English</a>
</p>

> **状态**：**Tailscale 同账号身份认证（多策略 CLI 探测 + WHOIS）、手动远端 IP/候选地址探测、配置与凭据持久化（`remote.toml` + `zhuye-secrets`）、完整多路由 P2P HTTP/WebSocket 服务端（默认端口 `4732`）及跨桌面共享工作区 UI 已作为可选扩展 `remote-connect`（`crates/remote-ipc/` + `crates/remote-host/` + `plugins/remote-connect/`）落地，洁净安装包默认零端口监听与零启动探测；独立原生移动端已作为兄弟仓库 `Asketisch/ZhuYe-Mobile`（iOS / Android）推进，本仓库内的独立 OS 后台守护进程包装仍在规划中。**
> **定位**：汇总 Tailscale 桌面端 P2P 共享工作区架构与未来常驻守护 / 移动端扩展蓝图，严格区分「仓库已落地的代码事实」与「待立项实现项」。
> **关联**：[ssh-remote.md](ssh-remote.md)（SSH 远程驱动与 `gh-proxy` 本机/远端 CLI 引导）；[../architecture/capabilities.md](../architecture/capabilities.md) §1/§2。

## 1. 仓库已实现地基（代码事实）

以下模块已收拢为独立 `remote-connect` Sidecar 扩展（`crates/remote-ipc/`、`crates/remote-host/` / `zhuye-remote-host[.exe]` 与 `plugins/remote-connect/`），由桌面宿主机 `crates/desktop-host/src/{remote_ext,services/plugins/remote_connect}.rs` 按需启停；安装并启用后激活 `RemotePageView`（`NavRoute::Remote`）、侧栏 `+` / `WorkspacePicker`、Tailscale 节点浏览 Dialog 与 `ChatView`（未安装时仅在 Extension Center 展示 `RemoteConnectCard`）：

| 组件 | 位置与职责 | 当前限制 / 事实边界 |
|---|---|---|
| **Tailscale 同账号身份、Whois 与多策略 CLI 探测** | `crates/remote-host/src/tailscale/`：多策略查找系统 `tailscale` 可执行文件（含 macOS `Tailscale.app` 路径回退）、解析 `Self.UserID`、`User` 头像/邮箱与全量 `Peer` 设备拓扑（含 `ip`/`dns_name`/`host_name` 候选端点与自身节点识别）；`verify_peer_ip` 执行 Tailnet IP（`100.64.0.0/10` / `fd7a:115c:a1e0::/48` / 回环）校验，并按 `TailscaleTrustMode::{SameUserAuto, SameUserPlusToken, TokenOnly}` 调用 `tailscale whois --json` 自动核验同账号对端 | 默认信任同 Tailscale `UserID` 设备（可在面板收紧为 `+ Token` 或 `仅 Token`）；支持在 `Peer` 列表未出现时手动输入远端 IP/地址并发起探测 |
| **持久化远端配置与密钥** | `crates/desktop-host/src/state/remote_config.rs`：`RemoteConfig`（`port`、`auto_start_daemon`、`share_workspaces`、`allow_remote_write`、`trust_mode`、`manual_peers`、`local_cli_pin_submodule`）持久化到 `$ZHUYE_HOME/remote.toml`，`auth_token` 存入 `zhuye-secrets`（`remote.auth_token`） | 仅在用户安装并启用 `remote-connect` 扩展后才按 `auto_start_daemon` 拉起 Sidecar 服务端 |
| **Tailscale P2P HTTP/WS Sidecar 服务端** | `crates/remote-host/src/server/`（含实例级 `SidecarStateInner` 状态隔离）：提供 `GET /status`、`/v1/identity`、`/v1/workspaces`、`/v1/fs/browse`、`POST /v1/fs/{list,read,write}`、`/v1/search`、`/v1/git/*`、`/v1/sessions*` 与 `GET /v1/ws/{session,pty}`，经主机 IPC 反向回调 `desktop-host`（`hosted` 隔离 `AgentThread` 与路径定界辅助）确保对端 GUI 前台工作区不受影响 | 写操作受 `allow_remote_write` 与对端工作区路径边界约束；随扩展生命周期启停，尚未包装 OS 级独立后台 daemon |
| **统一 `RemoteTarget` 路由与 P2P 客户端** | `crates/desktop-host/src/{state/remote_target.rs,remote_ext/,services/connect/tailscale_mesh.rs,services/tailscale_pty.rs}` 与 `crates/remote-host/src/p2p/`：以 `ts:<node_id>` 与 `$ZHUYE_HOME/tailscale-peers.json` 复用工作区槽位，透明代理 `files` / `search` / `git` / PTY / 会话绑定与 WS 事件泵 | `Git`、搜索、读写及交互式终端/Agent 对话均与 SSH 共享同一前端体验 |
| **GPUI 扩展安装与共享工作区界面** | `crates/gpui/src/ui/knowledge/extensions/remote_connect_card.rs`（`gh-proxy.com` 一键下载/本地构建安装/启停）、`ui/connect/{remote_tailscale_mesh,remote_tailscale_peer}.rs`、`ui/harness/dialogs/tailscale_workspace_dialog.rs`、`sidebar_ws_ops.rs`、`workspace_picker.rs`、`chat_remote.rs` | 未装扩展默认零干扰；启用后展示登录用户/头像、在线同账号设备、手动 IP 添连、打开目录、`TS` 徽章及「添加为 SSH 主机」快捷入口 |

## 2. 待规划与待实现项

### 2.1 独立常驻守护进程与 OS 服务包装

将当前「随桌面窗口生命周期运行的 P2P HTTP/WS 服务」进一步抽象为可脱离 GUI 常驻的独立后台进程：

- **生命周期管理**：补充 OS 后台托管模板（macOS `launchd`、Linux `systemd --user`、Windows Service）与 PID / 状态探活，支持关闭桌面窗口后会话继续在后台运行并随时重连挂接。
- **跨网穿透补充**：在 Tailscale WireGuard 内网直连之外，按需支持 TLS / 反向代理与多用户 RBAC 细粒度权限控制。

### 2.2 移动端（iOS / Android）接入说明

1. **发现与巡检层（后端就绪）**：移动端可通过 Tailscale MagicDNS 访问 `GET /status`、`/v1/identity` 与 `/v1/workspaces` 查看同账号桌面端在线状态、共享目录与活动会话。
2. **全功能控制层（独立仓库）**：独立纯 Rust 原生移动客户端已在兄弟仓库 `Asketisch/ZhuYe-Mobile` 中维护，直接对接本端 `/v1/ws/session` 与 `/v1/ws/pty` 双向 WebSocket 协议流（复用 `zhuye_protocol::{Submission, Event}`），桌面端保持作为执行与沙箱权威宿主机。

## 3. 明确未承诺事项

- 当前仓库**不存在**独立的 `zhuye daemon` OS 服务包装（关闭全部桌面窗口时内置 Tailscale 服务端随之停止）；原生 iOS / Android 客户端工程位于独立的 `Asketisch/ZhuYe-Mobile` 仓库，不在本仓库内打包构建。
