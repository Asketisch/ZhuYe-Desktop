# 规划：远程守护进程、Tailscale 接入与移动端蓝图

<p align="center">
  <b>中文</b> · <a href="remote-daemon.en.md">English</a>
</p>

> **状态**：**基础探测、内存配置与只读 HTTP `/status` 已实现；独立常驻守护进程与移动端客户端仍在规划中。**
> **定位**：汇总原无头守护（daemon）与 Tailscale + 移动端接入规划，严格区分「仓库已落地的代码事实」与「待立项实现项」。
> **关联**：[ssh-remote.md](ssh-remote.md)（SSH 远程驱动项目，已完成会话层接入并开放入口）；[../architecture/capabilities.md](../architecture/capabilities.md) §1/§2。

## 1. 仓库已实现地基（代码事实）

以下模块已编译进 `zhuye-desktop-host` 与 `zhuye-desktop`（GPUI），其中 UI 卡片位于 `RemotePageView`（`NavRoute::Remote`，已在设置页与命令面板中开放）：

| 组件 | 位置与职责 | 当前限制 / 事实边界 |
|---|---|---|
| **Tailscale 状态探测** | `crates/desktop-host/src/domain/tailscale.rs`：`detect()` 调用 `tailscale status --json=true`（1.5s 超时），解析 `dns_name` / `host_name` / `tailnet_name` / IPv4 / IPv6，生成 `suggested_remote_host`（`<dns_name>:4732`）；未安装或未运行时优雅降级 | 默认常量 `DEFAULT_DAEMON_PORT = 4732`；`daemon_command_preview()` 当前输出命令行连接提示 |
| **进程内远端配置状态** | `crates/desktop-host/src/state/remote_config.rs`：`RemoteConfig`（`host`、`port`、可选 `auth_token`、`auto_connect`）与 `RemoteStatus` | **仅进程内存保存**，应用重启即重置；尚未接入文件或系统钥匙串持久化 |
| **只读 HTTP `/status` 服务器** | `crates/desktop-host/src/status_server.rs`（经 `services::connect::remote::status_server_*` 暴露）：`GET /status` 返回桌面 Agent 只读运行快照 JSON，支持 `?token=` 或 `Authorization: Bearer` 校验（错误返回 `401`，非 `/status` 返回 `404`，非 `GET` 返回 `405`） | 仅提供只读诊断快照，不接受 `Submission` / `Op` 提交 |
| **远程接入 UI 页面** | `crates/gpui/src/ui/connect/{remote_page,remote_daemon}.rs`：`RemotePageView` 集中承载配置编辑、Tailscale 状态展示、`/status` 启停开关与 SSH 远程面板 | 已在设置页（`Agent -> 远程接入`）与命令面板（⌘K `nav.remote`）开放（未占主侧栏快捷按钮） |

## 2. 待规划与待实现项

### 2.1 独立常驻守护进程与系统服务包装

将现有宿主机能力从「GUI 进程内嵌单实例」扩展为可选脱离桌面窗口运行的常驻守护进程（参考 CLI 子命令形态）：

- **传输升级**：在 SSH stdio `zhuye serve`（见 [ssh-remote.md](ssh-remote.md)）之外，补齐桌面守护监听 TCP / WebSocket（结合 Tailscale WireGuard 隧道或 TLS + Bearer Token 鉴权），使移动端与无头客户端可长连接复用 `zhuye_protocol::{Submission, Event}`。
- **生命周期管理**：补充 OS 后台托管模板（macOS `launchd`、Linux `systemd --user`、Windows Service）与 PID / 状态探活，支持关闭桌面窗口后会话继续在后台运行并随时重连挂接。
- **持久化与安全**：将 `RemoteConfig` 迁出纯内存结构——`host` / `port` 落 `$ZHUYE_HOME/remote.toml`，高敏共享密钥 / token 存入系统 Keychain（OS keyring）。

### 2.2 移动端（iOS / 平板）接入蓝图

1. **发现层**：基于 Tailscale MagicDNS（`RemotePageView` 复制 `suggested_remote_host`）免内网穿透、免公网端口暴露直连个人 Tailnet 节点。
2. **只读巡检层（已具雏形）**：移动端访问 `http://<magic-dns>:4732/status?token=...` 查看桌面运行会话、当前阶段、活跃模型与待处理门控数量。
3. **全功能控制层（规划中）**：移动端轻量客户端接入常驻守护双向 JSONL / WebSocket 通道，展示流式输出、Diff 与待审批 Takeover 卡片，并发送 `ReviewDecision` / `AskUser` 应答，保持桌面端为执行与沙箱权威宿主机。

## 3. 明确未承诺事项

- 当前仓库**不存在**独立的 `zhuye daemon` 可执行二进制，也**不存在**可构建打包的原生 iOS / Android 客户端工程或构建脚本。
- `RemotePageView` 中的 Daemon 配置与 `/status` 状态服务仍局限于进程内只读巡检，完整的常驻后台守护与移动端双向控制通道尚未实现。
