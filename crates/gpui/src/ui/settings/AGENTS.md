# crates/gpui/src/ui/settings/ —— 设置页

> **何时读我**：修改设置页外壳、侧栏导航、异步加载 / 保存或共享图标前读我；模型组 / 路由 / 提示词预览 / 分区卡片 / 模型弹窗按下表下钻。

## 子域路由

| 子目录 | 职责 | 读哪篇 |
|---|---|---|
| `groups/` | 模型组页签、预设、变体、凭据池与网页登录授权 | [groups/AGENTS.md](groups/AGENTS.md) |
| `model_dialog/` | 模型添加 / 编辑弹窗与远端模型拉取 | [model_dialog/AGENTS.md](model_dialog/AGENTS.md) |
| `routing/` | 智能路由工作台与其 UI 状态 | [routing/AGENTS.md](routing/AGENTS.md) |
| `prompts_preview/` | 内置提示词两栏预览 | [prompts_preview/AGENTS.md](prompts_preview/AGENTS.md) |
| `sections/` | 设置分区卡片（含 Agent 行为与 Tree-sitter 语言卡片） | [sections/AGENTS.md](sections/AGENTS.md) |

## 根层文件

- `SettingsView` + `settings_ops` 异步宿主加载/保存与全高自适应右栏双栏设置（常规页集成外部会话导入触发卡 `set-open-import`、行为页新增 `sections_ast` Tree-sitter 24 语言卡片、单回合最大迭代次数快捷档位（无上限 / 64 / 100 / 200 及自定义值徽章）及 `tool-defer`/`read_before_edit`/`cache_warming`/`tool_results`、`[model_discovery].tos_avoid` 免费池隐私避险与运行优化门控卡、输出脱敏开关（未表态时显示「开」，与运行时 `[sanitize]` 默认开启同口径）与 `.git` 写保护三态开关（`[sandbox].protect_git`：`beh-git-auto`/`beh-git-lock`/`beh-git-allow`））
- `view` / `nav_sidebar`：`SettingsView` 外壳与侧栏导航（含按需渲染 `PluginUiStore` 中 `settings_panel` 插槽提示入口）；`settings_ops`：异步宿主加载 / 保存
- `provider_icons`（含 `copilot.svg`、`cursor.svg` 与 `gemini-color.svg`，以及榜单通用厂商 SVG / 首字母圆角徽章解析）
- 独立拆分「子智能体/自动化」并在 `Agent` 分组按插件安装与启用状态动态显隐「知识库 (`kms`)」「远程接入 (`remote`)」，未安装或停用时自动隐藏条目且绝不挂载对应面板
- 在行为页开放「沙箱设置」「调用追踪」入口
- 关于菜单弹窗（`AboutDialog`）
- 模型/推理循环快捷键及「更新」卡片 `openRelease` 跳转与高级 TOML 参数解释
- 颜色 / 圆角 / 字号 / 间距一律消费 `theme::tokens::ZhuyeTheme` 与 `ui/primitives` 原语，禁止硬编码 `rgb(...)` / `rgba(...)`；全部 `.rs` 文件 ≤ 800 行、注释一律中文（根契约见 [../../../../../AGENTS.md](../../../../../AGENTS.md)）。

## 本层契约

- 颜色 / 圆角 / 字号 / 间距一律消费 `theme::tokens::ZhuyeTheme` 与 `ui/primitives` 原语，禁止硬编码 `rgb(...)` / `rgba(...)`；全部 `.rs` 文件 ≤ 800 行、注释一律中文（根契约见 [../../../../../AGENTS.md](../../../../../AGENTS.md)）。
- **再导出垫片是临时物**：`settings/mod.rs` 保留 `pub use <子域>::<模块>`，让 `settings::<模块>` 旧路径继续可用；`provider_icons` 为跨域共享件（`harness/sidebar` 亦引用），留在根层。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — `ui/` 路由篇与跨域契约
- [../../../AGENTS.md](../../../AGENTS.md) — `crates/gpui` 层定位、`stores` / `theme` / `i18n` 契约
