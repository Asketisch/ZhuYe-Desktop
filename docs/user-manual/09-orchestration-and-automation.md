# 09 · 多智能体编排、自动化任务与目标模式

<p align="center">
  <b>中文</b> · <a href="09-orchestration-and-automation.en.md">English</a>
</p>

当单次对话不足以完成大规模重构、定时巡检、多人视角评审或循环自动修 Bug 时，可以使用烛夜的多智能体（Multi-Agent）与自动化编排能力，包括 **Agent/Subagent 定义管理**、**Tasks 与 Teams 任务板**、**Squad 小队委派**、**Cron 与 Autopilot 自动巡航**、**Discussion 多方讨论与 DAG Pipeline**、**Side-Channel 旁路并发** 与 **Goals 自校验闭环**。

---

## 9.1 Agents 定义与 Subagents 子代理（`设置 → 子智能体`）

打开 **「设置 → 子智能体（`agents`）」**，包含三个子标签页：`Defs`（Agent 定义）、`Subagents`（子代理规格）与 `Lanes`（实时泳道监控）：

### 1. Agent 定义 CRUD 与切换活跃 Agent（`Defs`）

- **活跃 Agent 切换**：顶部显示当前会话绑定的**活跃 Agent**（默认 `"default"`，持久化存储在 `~/.zhuye/desktop.json` 的 `active_agent` 字段，确保同一 Agent 定义及其私有 `.zhuye/agent-memory/<name>/MEMORY.md` 记忆路径与 CLI `--agent` 完全对齐）；点击列表卡片的 **「设为活跃」** 按钮可切换活跃 Agent 并立即重绑当前会话；
- **创建与编辑定义**：点击新建按钮填写以下字段并保存为 `.zhuye/agents/*.md`：
  - **名称（`name`）** & **描述（`description`）**；
  - **专属模型（`model`，可选）**：为该角色固定指定某个模型组或模型（留空则继承全局活跃模型）；
  - **可派生（`spawnable`）**：是否允许主协调器派生它作为子代理；
  - **只读（`readonly`）**：设为只读后该 Agent 仅能探索代码和汇报，无权改动文件（适合代码审查/架构探针角色）；
  - **系统提示词（`system_prompt`）**：该 Agent 的角色人设与指令正文。

### 2. 子代理 Markdown Specs 与异步执行（`Subagents` & `Lanes`）

- 在 `Subagents` 标签页可管理用户级（`~/.zhuye/subagents/*.md`）与项目级（`<workspace>/.zhuye/subagents/*.md`）的子代理规格文件；
- 点击 **「新建」** 会预置一份 YAML frontmatter + 正文模板（包含 `name`、`role`、`mode` 等字段），保存后即可供主对话派生或删改项目级规格；
- **异步子代理（`mode = async`）与动态工具（`call_<role>`）**：模型在对话中按需异步派出子代理后，可在右侧 Dock 的 **`Agents` 页签** 与设置的 **`Lanes` 子标签页** 实时追踪各个子代理的运行状态、迭代轮数或手动停止，并在侧栏点击子代理行只读查阅其完整推演历史。

---

## 9.2 Tasks 看板、Teams 团队与 Squad 小队（`自动化 → Tasks / Squad`）

点击左侧栏底部 **「自动化（`NavRoute::Automation`）」** 或打开 **「设置 → 自动化」**，前两个标签页聚焦团队级任务拆解与分工执行：

### 1. Tasks 任务看板（列表 / 三列 Kanban）

- **按任务列表 ID 隔离（List ID）**：顶部输入框默认绑定当前活跃会话 ID，可切换查看任意指定列表；
- **双视图切换**：支持在 **3 列 Kanban 看板**（Pending 待办 / In Progress 进行中 / Completed 已完成）与 **清单列表** 间切换；
- **完整任务卡片控制**：
  - 点击新建按钮创建任务（标题 `subject`、描述 `description`、指派人 `owner`）；
  - 对每个任务卡片按状态执行：**Claim（认领）**、状态流转（`Pending` ↔ `In Progress` ↔ `Completed`）、**Stop（强制停止）**、**Release（释放认领）**、**Output（查看该任务产出的结果预览）**、**Delete（删除）**。
- **快捷创建团队（Team）**：在任务看板同页输入团队名一键生成 `TeamFile`（自动配置 `team-lead@<name>`），便于团队协同上下文追踪。

### 2. Squad 小队与 Leader 自动委派（`Squad`）

当你想组织一支包含队长和多名专职成员的持久化编码小队：
1. 在 **「Squad」** 页签输入小队名创建 Squad（自动生成带 `leader_actor` 的小队规格），或从已有小队列表中点击选中；
2. 面板支持展示小队成员与结构，并可点击 **「一键委派下一任务（Delegate Next）」** —— 自动从待办队列中选取优先级匹配的未认领任务指派给该小队的 `team-lead` 执行；
3. 支持在不再需要时删除指定 Squad 规格。

---

## 9.3 Cron 定时调度与 Autopilot 自动巡航（`自动化 → Schedule`）

在自动化中心第 3 个页签 **「Schedule（定时调度与自动巡航）」**：

### 1. Cron 定时任务（Schedule）

- **标准 5 段 Cron 表达式**：例如 `0 * * * *`（每小时）、`*/15 * * * *`（每 15 分钟）等；
- **任务表单**：填写任务名称（可选）、Cron 表达式与到点后自动向 Agent 投递执行的提示词（Prompt）；
- **状态与操作**：
  - 顶部徽章汇总展示 `启用数 / 总数 · 调度器状态`；
  - 每条任务支持一键 **启用 / 暂停**、**立即触发一次（Run Now）** 与 **删除**。

### 2. Autopilot 自动巡航

- **巡航配置**：设置独立 Cron 表达式（如 `0 */2 * * *`）与巡航任务模板（Prompt Template，例如定时检查仓库未处理 Issue、自动跑测试巡检），点击保存；
- **运行历史**：下方列表实时展示历次 Autopilot 自动拉起执行的时间、状态与摘要结果。

---

## 9.4 多智能体 Discussion 讨论与 DAG Pipeline 流水线（`自动化 → Workflows`）

第 4 个页签 **「Workflows（讨论与流水线）」** 提供两种结构化多 Agent 协作流：

### 1. 多智能体讨论（Discussion）

- 点击选择本地讨论配置文件（TOML/JSON 定义多方角色、立场与轮次规则）；
- 点击运行后多个 Agent 围绕主题轮流发言、交叉质疑与收敛，运行结束后页面直接呈完整 **Markdown 讨论转录报告** 并归档进历史记录列表。

### 2. DAG Pipeline 有向无环图流水线

- **TOML 编排与保存**：在内置流水线表单中填写流水线名称与依赖拓扑 TOML 定义（声明多步骤节点的上下游依赖与 Agent 角色），点击保存；
- **携带主题一键执行**：填入当前输入主题 `topic` 并点击运行，系统按 DAG 依赖并发/顺序推进各阶段任务并在运行后展示阶段输出。

---

## 9.5 Side-Channel 引擎旁路并发通道（`自动化 → SideChannel`）

第 5 个页签 **「SideChannel」** 允许你在主会话繁忙甚至未打断主上下文历史的前提下，向内核发起**独立旁路查询**：

- **启动旁路任务**：指定目标 Agent 名（如 `explorer`）并输入只读分析任务 Prompt 点击开始；
- **实时查询与取消**：面板列出当前全部旁路通道及其 `running` / 完成状态与 ID，支持对运行中的旁路点击 **「取消」**（`Op::CancelSideChannel`）；
- **严格设计约束**：旁路通道**不写入主会话 rollout 对话记录**，因此若在 `config.toml` 开启了 `[tool_journal].strict = true`，旁路中尝试执行任何非只读工具都将被内核严格拒绝 —— 请将旁路通道用于只读探索、代码搜寻或辅助研判。

---

## 9.6 目标模式（Goals Mode，`/goal` 与 `NavRoute::Goals`）

当面对需要“写完→跑测试→若失败自己改→直到全绿”的闭环型复杂工程任务时，普通单回合问答容易中途早停；开启 **「目标模式（Goals Mode）」** 会由内核持续接管循环推进与自校验：

### 1. 进入目标模式

- **方式 A**：在对话框输入 `/goal <你的目标描述>`，或仅输入 `/goal` 跳转到全屏目标控制页；
- **方式 B**：从对话右上角活跃时的 **Goal 胶囊**点击跳转进入目标监控视图。

### 2. 参数配置与控制台

在 **Goals 全屏页（`NavRoute::Goals`）**：
- **目标描述（必填）**：清晰定义完成标准（如“修复 `zhuye-gpui` 全部 clippy 告警并通过测试”）；
- **自动校验命令（`verify_cmd`，可选）**：例如 `cargo test -p zhuye-gpui --features test-support` —— 每轮 Agent 收口前自动运行该命令验证结果是否真正达标；
- **最大轮次 / 预算上限（`budget`，可选）**：限制最多自动推进多少轮，防止无限空转。

### 3. 运行时控制与校验日志

进入 Goal 模式后：
- 右上角出现 **Goal 悬浮胶囊**实时显示状态：`推进中`、`已暂停`、`受阻`、`达到预算`、`已完成`；
- 页面内部支持 **暂停（Pause）**、**恢复（Resume）**、**退出目标模式（Exit Goal Mode）**；
- 底部按轮次记录每回 **校验判决结果（`GoalVerdict`）** 与失败日志，方便回溯 Agent 在第几轮修好了什么问题、又卡在哪条测试上。
