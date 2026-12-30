# crates/gpui/src/ui/harness/sidebar/ —— 会话侧栏

> **何时读我**：修改会话侧栏（会话历史、工作区分组、会话刷新与实时同步、添加工作区菜单）前读我。

## 核心文件导航

- `Sidebar`（含 `refresh_seq`、`observe_window_activation`、融合 `AgentStore::live_session_snapshots`、并发拉取已登记 Tailscale 工作区的对端实时/历史会话 `remote_peer_sessions` / `remote_running_ids` / `remote_pending_flags` 与宿主 `remote_session_summaries`、`sidebar_ops`、`sidebar_ws_grouping` 隔离本地、`ssh://{host}{path}` 与 Tailscale `ts://{node_id}{path}` 工作区分组、`sidebar_ws_row`、`sidebar_live_sync_tests` + `sidebar_isolation_tests` + `sidebar_ws_remote_tests`）观察 `AgentStoreHandle` 实时更新运行态；可折叠「工作区」区块头部 `+` 菜单仅在 `remote-connect` 扩展已安装启用时展示「连接 SSH 远程工作区」与「浏览 Tailscale 同账号设备」入口（默认未安装时仅展示本机文件夹入口），点击远端 `+` 与 `sidebar_ws_ops` 的 `⋯` 菜单协同 `NavController` 切换本地/远端工作区。
- 检索旁会话刷新・按钮下方垂直操作菜单及底栏整行长条设置入口

## 本层契约

- 颜色 / 圆角 / 字号 / 间距一律消费 `theme::tokens::ZhuyeTheme` 与 `ui/primitives` 原语，禁止硬编码 `rgb(...)` / `rgba(...)`；全部 `.rs` 文件 ≤ 800 行、注释一律中文。
- 本子域模块经 `harness/mod.rs` 的 `pub use sidebar::…` 垫片仍可用旧路径 `harness::<模块>` 访问；调用方迁到 `harness::sidebar::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — `harness/` 路由篇
- [../../AGENTS.md](../../AGENTS.md) — `ui/` 路由篇与跨域契约
