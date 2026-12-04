# 烛夜（ZhuYe Desktop）完整用户使用文档

<p align="center">
  <b>中文</b> · <a href="README.en.md">English</a>
</p>

> 适用于 **烛夜（ZhuYe）纯 Rust 原生桌面客户端**（当前版本 `0.0.8`），基于 `zhuye-gpui`（`gpui-kit` / `gpui-fast` 原生 Metal / Vulkan / DX12 GPU 渲染）、`zhuye-desktop-host` 纯 Rust 宿主机运行时，以及 `zhuye-agent` 核心引擎构建。
>
> **架构说明**：仓库根目录旧文档 [docs/user-guide.md](../user-guide.md) 与 [docs/gui/USER_GUIDE.md](../gui/USER_GUIDE.md) 对应已归档的上一代 WebView 快照（现存于 `archive/tauri/`）。**本目录 `docs/user-manual/` 严格面向当前纯 Rust GPUI 原生应用，所有界面标签、快捷键、路由入口、配置键、能力边界均已对照源码核验。**

---

## 文档导航地图

| 章节 | 主题 | 核心内容 |
|---|---|---|
| [01 · 安装、构建与目录结构](01-install-and-launch.md) | 装机起步 | 系统要求、`scripts/build.sh` / `install.sh` 源码打包与安装、macOS Gatekeeper 处理、启动参数、`$ZHUYE_HOME` / `~/.zhuye` 与项目级 `.zhuye/` 目录全解析、更新检查与清理 |
| [02 · 界面布局、快捷键与导航体系](02-interface-and-navigation.md) | 工作台总览 | 主界面四区壳层（标题栏 / 左侧栏 / 主区 / 右侧 Dock / 底部终端 / 状态栏）、全局收件箱、主题外观（深浅色/单色与语义/密度/分栏 Diff）、中英文双语与菜单同步、macOS 托盘与 `Cmd+Shift+Space` 热键、`Cmd/Ctrl+K` 25 项命令面板、18 个视图路由与 15 个设置分区全索引 |
| [03 · 工作区、Git Worktree 与会话管理](03-workspaces-and-sessions.md) | 项目与上下文 | 添加/移除/别名与置顶工作区、未归属模式、`~` 根目录提示、附加目录、Git Worktree 隔离分支对话与合并、侧栏时间分桶与搜索、置顶/Fork/导出 Markdown/删除、子代理只读查看、外部会话导入向导、后台多会话保活切换 |
| [04 · 对话交互、Markdown 渲染与 Composer 输入区](04-chat-and-composer.md) | 日常高频使用 | Hero 首页与起步卡片、Chat / Trajectory 双视图、流式 Markdown + Tree-sitter 代码复制 + Mermaid 图表 + LaTeX + Lightbox 灯箱、Thinking 与工具分组、本轮改动卡 TurnChanges、Turn 回退/重生成/Fork、输入锁与 Queue/Steer 队列、`+` 菜单、`@` 文件与 Git 引用、`!` 内联 Shell、全部 `/` 斜杠命令、图片/文件粘贴与拖拽 |
| [05 · 审批、提问、计划模式与悬浮胶囊](05-approvals-plans-and-questions.md) | 人机协同 | 权限审批横幅与卡片、MCP Elicitation 动态确认、`ask_user` / `ask_user_question` 多题交互与密钥脱敏、Plan 只读计划模式全流程（`EnterPlanMode` → 草稿同步 → `ExitPlanMode` 执行/逐项确认/打回修订）、右上角 Todo / Goal / Plan 悬浮胶囊 |
| [06 · 右侧工作台、原生终端、浏览器与模型榜单](06-right-dock-and-workbench.md) | 高效联动 | Dock 多标签（检查器 / 变更 / 文件 / 浏览器 / 代理 / 用量 / 计划 / 榜单）、3D 硅晶核心上下文沙盘与压缩明细、底部多标签原生 PTY 终端、全屏 Files 编辑器（BM25 搜索 / LSP 诊断 / Hunk 裁决）、全屏 Git 工作流与 PR 列表、CDP 受控浏览器与设备模拟/端口扫描、Pareto 模型榜单 |
| [07 · 模型接入、智能路由、额度与提示词](07-models-routing-and-prompts.md) | 模型与调度 | `[[model_group]]` 架构、常用推荐预设与 4 种 Wire API 格式（OpenAI / Responses / Anthropic / Google AI / Ollama）、从端点拉取与模型能力弹窗（智能配置 / 多模态 / Effort 映射）、多凭据池健康诊断、`model = "free"` 免费发现、Smart-Switch 配额轮询与自动切组、`model-routing` TierRouter 智能分级、6 档推理深度、Prompts 提示词库 |
| [08 · 插件、技能、MCP、LSP 与知识记忆](08-extensions-and-knowledge.md) | 扩展与增强 | **Plugin v2 全指南**（六大能力槽、9 个内置门控/运行时插件 + `user_config` 热重载、14 个仓库扩展插件构建与安装、Marketplace 市场）、Skills（`skills.sh` / `~/.zhuye/skills/` / `.agents/skills/`）、用户自定义命令、MCP 服务与延迟加载、LSP 诊断开关、Memory（Markdown / SQLite FTS5）与会话笔记、KMS 本地 Wiki 与 `/dream`、全局与项目级 `AGENTS.md` / `persona.toml` / 偏好学习 |
| [09 · 多智能体编排、自动化任务与目标模式](09-orchestration-and-automation.md) | 团队与自动化 | Agent 定义与活跃切换、Subagent Specs 与异步泳道、Tasks 列表 / 3 列看板与 Teams 团队、Squad 小队与 Leader 一键委派、Cron 定时调度与 Autopilot 巡航、Discussion 多方讨论与 DAG Pipeline、Side-Channel 旁路并发查询、Goals 自校验目标循环模式 |
| [10 · 安全沙箱、可观测性、配置参考与排障](10-security-observability-and-config.md) | 安全与排障 | 三档审批策略与三档工作模式、持久化权限规则 `permissions.toml`、OS 沙箱（Seatbelt / Landlock）与联网控制、Prompt Guard 注入防护与输出脱敏、Hooks 15 种生命周期事件、Usage 统计与 91 天热力图、Traces（Calls / Spans / Activity / Media）、Remote 远端接入状态说明、`config.toml` 全配置段与环境变量表、常见故障排查 |

---

## 按使用场景快速阅读

- **刚装好软件，想快速跑通第一次对话**
  1. 看 [01 · 安装、构建与目录结构](01-install-and-launch.md) 完成安装与 macOS Gatekeeper 放行；
  2. 看 [07 · 模型接入、智能路由、额度与提示词](07-models-routing-and-prompts.md) 在「设置 → 模型设置」填好供应商与 API Key（或配置免费模型 `model = "free"`）；
  3. 看 [03 · 工作区、Git Worktree 与会话管理](03-workspaces-and-sessions.md) 打开项目文件夹，再看 [04 · 对话交互、Markdown 渲染与 Composer 输入区](04-chat-and-composer.md) 开始对话。

- **日常高强度编码、审查 Git 变更与运行终端**
  - 重点阅读 [04 · 对话交互](04-chat-and-composer.md)（`@` 文件引用、`!` 内联命令、TurnChanges Diff 撤回）、[05 · 审批与计划模式](05-approvals-plans-and-questions.md)（`/plan` 与工作模式切换）、[06 · 右侧工作台](06-right-dock-and-workbench.md)（Files 编辑器、Git 工作流、原生 PTY 终端、受控浏览器）。

- **为团队或个人定制扩展能力（插件 / Skills / MCP / 知识库）**
  - 重点阅读 [08 · 插件、技能、MCP、LSP 与知识记忆](08-extensions-and-knowledge.md)，完整覆盖插件安装/启用/门控、MCP 一键接入、LSP 诊断、`MEMORY.md` 与 KMS Wiki。

- **搭建多智能体流水线、定时任务或自动化目标闭环**
  - 重点阅读 [09 · 多智能体编排、自动化任务与目标模式](09-orchestration-and-automation.md)（Subagents、Kanban 任务板、Squad、Cron/Autopilot、Discussion/Pipeline、Goals）。

- **配置安全策略、沙箱边界或排查费用/模型调用异常**
  - 重点阅读 [10 · 安全沙箱、可观测性、配置参考与排障](10-security-observability-and-config.md)。

---

## 核心特性全景矩阵

| 能力域 | 内置核心能力 | 入口位置 |
|---|---|---|
| **原生渲染引擎** | 纯 Rust GPUI Metal/Vulkan/DX12 渲染；120Hz 批量帧泵；零 WebView / 零 JSON IPC | 启动即用 |
| **多会话与工作区** | 多项目切换、别名/置顶、未归属对话、附加目录、Git Worktree 隔离分支、后台多线程持续运行、Markdown 导出、外部会话导入 | 左侧栏、`Cmd/Ctrl+N`、`⌘K` |
| **富媒体对话与输入** | 流式 Markdown、Tree-sitter 高亮复制、Mermaid 流程图/时序图/饼图、LaTeX 公式、图片灯箱、Enter 锁防误发、Queue/Steer、`/` 命令与 `!` Shell、剪贴板截图转 PNG | 对话主区、Composer |
| **人机交互与计划** | 工具/Hook 权限审批、MCP Elicitation、`ask_user` / `ask_user_question`、Plan 只读起草与打回修订、右上角胶囊、全局收件箱 | 顶部收件箱、聊天区、右侧 Dock「计划」 |
| **一体化工程工作台** | 3D 硅晶核心上下文沙盘、Split/Unified Diff 审查与 Hunk 回退、Files 编辑器（BM25 + LSP）、Git 暂存提交与 PR 列表、CDP 受控浏览器、原生 PTY 多标签终端、Pareto 模型榜单 | 右侧 Dock、底部终端 `Cmd/Ctrl+``、`⌘K` |
| **多模型与智能路由** | `[[model_group]]` 多组与多凭据池、OpenAI/Responses/Anthropic/Google/Ollama 格式、免费模型自动发现、`smart-switch` 主动额度轮询与故障切换、`model-routing` 智能分级 | 设置 → 模型设置 / 智能路由、`/model` |
| **插件与生态扩展** | Plugin v2（6 能力槽 + WASM/本地插件）、9 大内置门控与运行时插件、14 个源码随附插件、Skills（含 `skills.sh`）、MCP 服务与目录、LSP、Memory、KMS Wiki、个性化 `AGENTS.md` | 左侧栏「插件」、设置 → 扩展与能力分区 |
| **编排与自动化** | Agents & Subagents（含异步泳道）、Tasks 看板与 Teams、Squad 委派、Cron 定时与 Autopilot、Discussion 讨论与 DAG Pipeline、Side-Channel 旁路并发、Goals 自校验循环 | 左侧栏「自动化」、`/goal`、设置 → 子智能体/自动化 |
| **安全与可观测** | Ask/Auto/FullAccess 策略、`permissions.toml`、Seatbelt/Landlock 系统沙箱与断网控制、Prompt Guard、Output Sanitize、15 种 Hooks、Usage 热力图、Traces 全链路与 Media | 权限/沙箱/Hooks 视图、Usage、Traces |
