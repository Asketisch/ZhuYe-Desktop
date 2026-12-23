# crates/gpui/src/ui/harness/dialogs/ —— 外壳弹窗

> **何时读我**：修改「关于」弹窗、外部会话导入向导或 SSH 远程工作区建连 / 目录挑选弹窗前读我。

## 核心文件导航

- `ssh_workspace_dialog`・`ssh_workspace_dir`・`ssh_workspace_state`・`ssh_workspace_async`・`ssh_workspace_tests`・`ssh_workspace_bootstrap_tests`（仅在启用 `remote-connect` 后由侧栏/选择器唤起的两步式 SSH 远程工作区建连与目录挑选弹窗，异步加载主机并通过 Sidecar `known_hosts` 核验与自动 bootstrap 后绑定打开）
- `tailscale_workspace_dialog`・`tailscale_workspace_tabs`（仅在启用 `remote-connect` 后唤起的同 Tailscale 账号跨桌面 P2P 设备目录浏览器：支持切换同账号在线节点、手工输入 `IP[:port]` 直接探测节点、查看共享工作区或浏览文件系统目录并一键挂载打开；无 `path` 浏览仅列对端共享工作区根清单（`currentDir` 为空），须点选目录或输入路径后才允许打开）
- `import_dialog`・`import_dialog_parts`・`import_dialog_state`・`import_dialog_tests`（`import_dialog_fixtures` 测试专用 serde_json 转义 JSONL fixture）外部会话发现・筛选・预演・批量导入向导弹窗与一键跳转
- `about_dialog`（`AboutDialog` 关于弹窗，由 `nav_shell_actions` 唤起）

## 本层契约

- 颜色 / 圆角 / 字号 / 间距一律消费 `theme::tokens::ZhuyeTheme` 与 `ui/primitives` 原语，禁止硬编码 `rgb(...)` / `rgba(...)`；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 本子域模块经 `harness/mod.rs` 的 `pub use dialogs::…` 垫片仍可用旧路径 `harness::<模块>` 访问；调用方迁到 `harness::dialogs::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — `harness/` 路由篇
- [../../AGENTS.md](../../AGENTS.md) — `ui/` 路由篇与跨域契约
