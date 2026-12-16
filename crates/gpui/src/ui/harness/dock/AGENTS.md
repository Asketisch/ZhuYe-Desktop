# crates/gpui/src/ui/harness/dock/ —— 右侧 Dock 与底部终端

> **何时读我**：修改右侧 Dock 页签、新标签页启动器、Dock 顶部标签簇、计划页签或底部终端前读我。

## 核心文件导航

- `DockPanel` + `dock_ops`（含检查器在内所有页签均可关闭、关闭末页签自动收起右侧栏；`dock_launcher` + `dock_launcher_items` 提供空白「新标签页」顶部搜索/URL 直达框、工作区文件模糊预览及 7 项响应式双列 Grid 启动器（不含与标题栏重复的终端卡片）与「打开」原位替换；`Files` / `Review` 与文件搜索严格作用域于当前工作区，空白/无工作区会话保持为空；`Review` 展示工作区红删绿增 Diff 且变更文件默认折叠）与 `ui/mod.rs` 根级指针跟踪实现右侧栏跟手缩放与分隔线双击复位
- `dock_header` 顶部标签簇（保留恢复关闭/加宽/全屏，移除冗余浏览器与模型榜单快捷小按钮）
- `PlanDockView` 随草稿/终稿就绪自动浮出并实时监听状态
- 文件标签页中文化并右侧预览
- 底部 `BottomTerminalDock` 纯净多标签终端支持 `+` 新建与关闭，并监听工作区变更自动同步打开当前本地目录或 SSH 远端目录对应 PTY 终端

## 本层契约

- 颜色 / 圆角 / 字号 / 间距一律消费 `theme::tokens::ZhuyeTheme` 与 `ui/primitives` 原语，禁止硬编码 `rgb(...)` / `rgba(...)`；全部 `.rs` 文件 ≤ 500 行、注释一律中文。
- 本子域模块经 `harness/mod.rs` 的 `pub use dock::…` 垫片仍可用旧路径 `harness::<模块>` 访问；调用方迁到 `harness::dock::<模块>` 后逐项移除垫片。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — `harness/` 路由篇
- [../../AGENTS.md](../../AGENTS.md) — `ui/` 路由篇与跨域契约
