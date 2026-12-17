# crates/gpui/src/ui/harness/sidebar/ —— 会话侧栏

> **何时读我**：修改会话侧栏（会话历史、工作区分组、会话刷新与实时同步、添加工作区菜单）前读我。

## 核心文件导航

- `Sidebar`（含 `refresh_seq` 请求序号防并发/延迟 `refresh_sessions` 竞态覆盖、全量历史拉取、`observe_window_activation` 冷却窗切回刷新、融合 `AgentStore::live_session_snapshots` 与宿主 `remote_session_summaries` 实时前后台本地/远端会话、`sidebar_ops` 导入后展开揭示、`sidebar_ws_grouping` 隔离本地路径、`ssh://{host}{path}` 与 Tailscale 同账号 `ts://{node_id}{path}` 远程控制工作区分组、`sidebar_ws_row` 为 SSH/Tailscale 工作区渲染 `Server` 图标 + `SSH`/`TS` 徽标 + 悬停提示 + `sidebar_live_sync_tests` + `sidebar_isolation_tests` + `sidebar_ws_remote_tests`）观察 `AgentStoreHandle` 实时更新运行态并给运行中会话前面的状态灯渲染呼吸特效 + 清晰雄鸡徽记与 `HARNESS` 徽标・新会话・外部会话导入入口（`sb-import-sessions`）・自动化・插件 + 可折叠「工作区」大区块（头部折叠、`ListChevronsUpDown/DownUp` 一键展开/收起全部工作区会话、`+` 添加工作区按钮（点击弹出本地文件夹、SSH 远程工作区与 Tailscale 同账号设备浏览三入口菜单 `sb-ws-add-menu`）、当前工作区圆点指示、默认单行紧凑点击展开、点击远端 `+` 经 `open_remote_workspace_new_chat` / `open_tailscale_workspace_new_chat` 保持活跃目录无损进入新会话、`⋯` 菜单归入 `sidebar_ws_ops`（复用 `NavController` 切换本地/远端目录即退居旧会话，含 `sb-ws-act-ssh` 入口））+ 工作区下方可折叠「会话」全量历史总览（含 5 条「显示更多」折叠与工作区目录超 5 个折叠、`WS_GROUP_FOLD_LIMIT`、以及头部 `MessageCirclePlus` 创建无工作区会话入口，按作用域前缀防状态冲突；运行中 Turn 或活跃后台进程均点亮呼吸灯）
- 检索旁会话刷新・按钮下方垂直操作菜单及底栏整行长条设置入口

## 本层契约

- 颜色 / 圆角 / 字号 / 间距一律消费 `theme::tokens::ZhuyeTheme` 与 `ui/primitives` 原语，禁止硬编码 `rgb(...)` / `rgba(...)`；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 本子域模块经 `harness/mod.rs` 的 `pub use sidebar::…` 垫片仍可用旧路径 `harness::<模块>` 访问；调用方迁到 `harness::sidebar::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — `harness/` 路由篇
- [../../AGENTS.md](../../AGENTS.md) — `ui/` 路由篇与跨域契约
