# 08 · 插件（Plugin v2）、技能、MCP、LSP 与知识记忆

<p align="center">
  <b>中文</b> · <a href="08-extensions-and-knowledge.en.md">English</a>
</p>

本章详细介绍烛夜（ZhuYe）的可扩展生态与知识增强体系，涵盖 **Plugin v2 插件系统**、**Skills 技能与 `skills.sh`**、**用户斜杠命令**、**MCP 服务**、**LSP 诊断**、**持久记忆 Memory 与会话笔记**、**KMS 本地 Wiki 与 `/dream`**，以及 **个性化 `AGENTS.md` / `persona.toml`**。

---

## 8.1 插件系统（Plugin v2）完全指南

烛夜原生搭载上游 `zhuye-plugin`（Plugin v2）体系，同时在纯 Rust 桌面宿主中集成了**内置门控与运行时插件面板**、**外部目录/WASM 插件挂载**与**热重载**。

### 1. 插件的六大能力槽

一个标准插件是一个包含清单文件 `plugin.toml`（同时兼容 `.claude-plugin/plugin.json` 格式）的目录，可声明并挂载以下任意组合的 6 类能力（其中任意一项失败仅告警跳过，不会阻塞其余能力挂载）：

| 能力槽 | 声明字段 | 形式与作用 |
|---|---|---|
| **斜杠命令** | `commands` | `commands/*.md` 提示词模板，自动挂载为 `/<plugin>:<cmd>` 命令 |
| **子代理** | `agents` | `agents/*.md` 角色定义，自动注册 `call_<role>` 派生工具 |
| **技能** | `skills` | `skills/<name>/SKILL.md`，通过 `load_skill` 按需加载进上下文 |
| **钩子** | `hooks` | 事件驱动 `hooks.json`（调用 Shell 子进程或 WASM 组件拦截/注入） |
| **MCP 服务** | `mcp_servers` | `.mcp.json`，自动拉起 stdio / streamable-http 工具服务（以 `plugin:*` 标记） |
| **WASM 工具** | `wasm_tools` | 实现 `zhuye:plugin` WIT 接口的 `.wasm` 二进制工具（支持 `@0.1.0` 与可读取用户配置的 `@0.2.0`） |

### 2. 核心原则：「安装（Install）」与「启用（Enable）」分离

- **安装**：将插件复制到 `~/.zhuye/plugins/cache/<marketplace>/<plugin>/<version>/`，并在 `~/.zhuye/plugins/installed_plugins.json` 中登记安装记录（支持作用域 `local > project > user > managed`，同 ID 多作用域共存时高优先级胜出；`project` 在 v0 语义尚未封闭，默认使用 `user`；`managed` 受企业策略锁定禁止卸载或禁用）。
- **启用**：真正控制插件是否挂载进引擎的唯一权威配置是 `~/.zhuye/config.toml` 的 **`[plugins].enabled_plugins`**（开启列表）与 **`[plugins].disabled_plugins`**（禁用列表），条目格式为完整 ID `<manifest.name>@<marketplace>`。
- ⚠️ **目录名 ≠ 插件 ID**：本地安装时 marketplace 固定为 `inline`，而前缀采用 `plugin.toml` 里的 **`name`** 字段而非文件夹名称。例如目录 `plugins/plugin-demo/` 的清单 `name = "demo"`，因此启用 ID 是 **`demo@inline`**。

### 3. 9 大内置门控与进程内运行时插件

在桌面客户端打开左侧栏 **「插件」**（或「设置 → 插件」），顶部区块 **「内置门控与运行时插件」** 展示全部 9 个与桌面引擎深度集成的内置插件（支持一键开关、状态标签查看与在线参数配置）：

| 插件名 | 默认状态 | 类型 | 核心能力与注意事项 |
|---|---|---|---|
| `web-search` | **默认开启** | 工具门控 | 挂载 `web_search` 联网搜索工具（需配合 `[web_search]` Brave API Key）；禁用后从注册表彻底移除而非仅隐藏 |
| `notebook` | **默认开启** | 工具门控 | 挂载 `.ipynb` 单元格编辑工具 `notebook_edit`，联动 `read_before_edit` 保护 |
| `smart-switch` | **默认开启** | 门控后台 | 每 **300 秒**轮询声明了 `check_via` 的编码套餐/余额 API，耗尽前主动冷却、充值后自动恢复，并广播组耗尽信号 |
| `model-routing` | **默认开启** | **进程内 RuntimePlugin（支持热重载）** | 启用 `TierRouter` 智能分级、复杂度 `effort` 映射、`fallbacks` 降级、配额冷却钩子与 `models.dev` 24h 刷新 |
| `background-watch` | **默认开启** | **进程内 RuntimePlugin（支持热重载）** | 挂载零轮询等待 `background_wait` 与终止工具 `background_kill`，并在回合空闲期后台任务结束时自动唤醒模型汇报（可展开参数面板配置 `auto_wake_on_finish`、`include_failed`、`default_wait_timeout_ms`、`kill_tool_enabled`） |
| `tool-defer` | 默认关闭 | 工具门控 | 挂载 `deferred_call`，将大量 MCP 工具改为按需公告、执行前再加载完整 Schema（亦可直接在「设置 → 行为与工具」开关） |
| `verify-hooks` | 默认关闭 | 门控钩子 | 通过插件快捷启用 `verification` 与 `test_runner` 验证钩子对 |
| `lsp` | 默认关闭 | 粗粒度门控 | LSP 语言服务器集成总开关（仍需在 `config.toml` 配好 `[lsp_servers]` 规则方能启动） |
| `goal-queue` | 默认关闭 | 门控（桌面端提示） | 桌面端已内置原生 `Goals` 目标视图与 `/goal`、Composer `Queue/Steer` 排队机制，当前 `MinimalAgent` 未额外注册独立 `goal`/`queue` 工具，建议直接使用 `/goal` 与 `NavRoute::Goals` |

- **展开参数配置与热重载**：对于声明了 `[user_config]` 表单的插件（如 `model-routing`、`background-watch` 及带 `user_config` 的外部/WASM `@0.2.0` 插件），点击卡片右侧 **「配置参数」** 即可用可视化表单修改参数，点击 **「保存配置」** 自动校验并写入 `[plugins.config.<name>]`；进程内 `RuntimePlugin` 与磁盘声明插件会**立即热重载**，纯工具门控插件切换启用后需重启会话生效。

### 4. 源码随附的 14 个上游官方插件

`zhuye-agent/plugins/` 目录下随仓库提供了 14 个即拿即用的插件（含 5 个纯清单/内置对齐插件与多个需先编译二进制的功能插件）：
- **`plugin-demo/`**（ID：`demo@inline`）：全能力示例插件，一次性演示全部 6 种能力槽；
- **`browser/`**（`browser@inline`）：Agent 自动化浏览器 MCP 桥（提供 `navigate` / `snapshot` / `click` / `fill` / `screenshot` / `tabs` 等工具）。使用前需在仓库执行 `bash zhuye-agent/scripts/build_browser_plugin.sh` 编译并挂载二进制；
- **`computer-use/`**（`computer-use@inline`）：桌面屏幕截图与鼠标/键盘控制（基于 `xcap` + `enigo`；需先用 Cargo 编译二进制；macOS 需在系统设置中授予终端/应用「屏幕录制」与「辅助功能」权限）；
- **`git-tools/`**（`git-tools@inline`）：Git 工作流工具与 Stop 自动检查点快照（需先编译）；
- **`shell/`**（`shell@inline`）：常驻后台 Shell 会话池，适合长期启动 REPL 或 Dev Server 并增量读取 stdin/stdout（需先编译）；
- **`kms/`**（`kms@inline`）：独立插件版 KMS CLI 能力核心（需先编译；桌面端已在「设置 → 知识库」直接集成同等面板）；
- 其余目录 `background-watch/`、`goal-queue/`、`lsp/`、`model-routing/`、`notebook/`、`smart-switch/`、`verify-hooks/`、`web-search/` 与桌面内置门控插件一一对应。

### 5. 在扩展中心安装本地插件与市场插件

在 **「插件（`NavRoute::Marketplace`）→ 插件页签」**：
- **安装本地插件**：点击右上角 **「安装本地插件…」** 选择包含 `plugin.toml` 的目录（例如构建好的 `zhuye-agent/plugins/browser`），客户端会将其安装为 `<name>@inline` 并在下方「已安装插件」中展示；随后打开右侧启用开关即可激活（请确保目录内 `plugin.toml` 合法；若界面未立刻显示可点击「重新扫描」）。
- **从仓库地址安装**：在输入框填入 `owner/repo` 或完整 GitHub 仓库地址，点击 **「从仓库安装」** 自动拉取并安装；
- **浏览「插件市场（Marketplaces）」页签**：查看 `~/.zhuye/plugins/marketplaces.json` 中已登记市场内的可装插件清单与一键安装。

> ⚠️ **两条重要使用提示**：
> 1. 当前桌面端 GUI「插件市场」页签仅展示和从已注册市场安装，尚未内置图形化「添加 Marketplace 源」表单；如需新增第三方 GitHub / 本地目录市场，请先通过命令行执行 `zhuye plugin marketplace add <name> --from github --repo owner/repo`（之后点击界面「重新扫描」即可刷新列表）。
> 2. **切勿轻易对重要源码文件夹使用 `directory` 类型市场并执行移除**：`zhuye plugin marketplace add --from directory` 会直接将源目录登记为安装位置，后续执行 `zhuye plugin marketplace remove` 会对该路径递归删除文件（`remove_dir_all`），请务必先用 `zhuye plugin marketplace ls` 核实 `install_location`。

### 6. CLI `zhuye plugin` / `marketplace` 常用速查

当需要批量脚本化运维或离线打包时，上游 `zhuye` CLI 同样共享同一套 `~/.zhuye/plugins/` 状态：

```bash
zhuye plugin install zhuye-agent/plugins/plugin-demo   # 安装本地插件，ID 为 demo@inline
zhuye plugin enable demo@inline                        # 写入 [plugins].enabled_plugins
zhuye plugin list                                      # 列出已安装插件及启用状态
zhuye plugin info demo@inline                          # 查看作用域与安装路径
zhuye plugin show demo@inline                          # 打印原始 plugin.toml
zhuye plugin disable demo@inline                       # 仅禁用（写入 disabled_plugins）
zhuye plugin uninstall demo@inline --yes               # 从 cache 与账本彻底卸载
zhuye plugin marketplace add my-mkt --from github --repo me/zhuye-plugins
zhuye plugin marketplace ls
zhuye plugin marketplace refresh
```

---

## 8.2 Skills 技能系统与 `skills.sh` 市场

在 **「插件 → 技能」** 或 **「设置 → 技能」** 中管理与安装 Skill：

### Skill 发现位置与工作原理

- 扫描目录：**`~/.zhuye/skills/<name>/SKILL.md`**、工作区 **`<workspace>/.agents/skills/<name>/SKILL.md`**（通用目录），以及内置/插件挂载的技能；
- **内置技能包开关**：可在「设置 → 行为与工具」一键开启 `[active].bundled_skills`（默认关闭，开启后注入 15 个内置编码向 Skill）；
- **轻量元数据 + 按需加载**：每轮仅向模型展示名称与简要说明，支持 **触发词** 与 **路径自动激活（`when_paths`）**，模型需要时经 `load_skill` 按需读取完整指南（可在界面手动点击「加载 / 卸载」调试）。

### 从 `skills.sh` 市场与 GitHub 安装

- **关键词搜索 `skills.sh`**：在顶部搜索框输入关键字（如 `react`、`pdf`、`find-skills`、`tauri`）后回车，直接检索 2,000+ 社区技能目录并一键「安装」到 `~/.zhuye/skills/`（整目录包含脚本与参考资料，无需重启立即生效）；
- **从 GitHub 仓库直接安装**：若仓库根目录直接包含 `SKILL.md`，填入 `owner/repo` 即可安装。

---

## 8.3 用户自定义斜杠命令

在 **`~/.zhuye/commands/*.md`**（全局）或 **`<workspace>/.zhuye/commands/*.md`**（项目级）下放入任意 `.md` 提示词文件（例如 `review.md`）：
- 在 Composer 输入 **`/`** 即自动出现在补全列表末尾（分类为「用户命令」）；
- 选中发送时，模板正文将直接作为本轮命令发送给 Agent（支持与内置、插件命令混合搜索）。

---

## 8.4 MCP（Model Context Protocol）服务管理

通过 **`Cmd/Ctrl+K` → MCP** 或 **「设置 → MCP 服务器」** 进入，包含三个子页签：

1. **已配置服务（Servers）**：
   - 查看全部在 `config.toml` `[mcp_servers]` 中配置以及由插件自动挂载（以 `plugin:` 开头）的 MCP 实例；
   - 展示传输协议（`stdio` 或 `http`）、命令行/URL 详情与运行状态（`running` / `stopped`）；
   - 点击 **「+ 新增」** 可选择 `stdio`（命令 + 参数）或 `http`（URL）快速追加配置并保存；非插件来源的服务可直接删除。
2. **离线精选目录（Catalog）**：
   - 内置常见 MCP 服务器目录与安装说明，提供「安装」按钮一键写入配置。
3. **Resources 与 Prompts**：
   - 实时枚举当前活跃 MCP 服务暴露的可用 Resources（含 URI）与 Prompts 原语。

> 💡 **MCP 工具精简优化**：若你同时连接了大量 MCP 服务（工具数量超过几十个导致首轮 Prompt 过大），可在「设置 → 行为与工具」开启 **`tool-defer`（按需延迟加载 MCP 工具架构）**，降低日常上下文开销。

---

## 8.5 LSP 语言服务器诊断集成

烛夜支持在代码审查与文件编辑器中直接接入项目现有的 LSP 语言服务器（例如 `rust-analyzer`、`typescript-language-server`）：
1. 在 `~/.zhuye/config.toml` 中配置 `[lsp_servers]`（指定语言/后缀与启动命令）；
2. 确保内置插件列表中的 **`lsp`** 启用状态开启（默认关闭）；
3. 打开 **全屏 Files 工作台（`⌘K` → 文件）** 时，顶部与右侧诊断区会自动显示按文件后缀绑定的 LSP 启用开关（持久化保存在 `gpui-prefs.json` 的 `lsp_enabled`），开启后文件底部实时展示行级错误与警告诊断。

---

## 8.6 Memory 持久记忆与只读会话笔记

通过 **`Cmd/Ctrl+K` → 打开记忆** 或 **「设置 → 记忆」**：

- **双作用域记忆编辑器**：分别查看并直接编辑 **项目级记忆（`<workspace>/.zhuye/MEMORY.md`）** 与 **用户级记忆（`~/.zhuye/MEMORY.md`）**（模型也会经内置 `memory` 工具自动读写 `## <key>` 条目）；
- **存储后端**：默认采用 Markdown + BM25 分节检索；若启动前设置了环境变量 **`ZHUYE_MEMORY_BACKEND=sqlite`**，引擎自动启用 `memory.db`（SQLite + FTS5 中文全文检索，并支持自动迁移旧 Markdown）；
- **只读会话笔记**：位于 `~/.zhuye/notes/` 的会话关联结构化笔记可在界面一并查阅。

---

## 8.7 KMS 本地多 Wiki 知识库与 `/dream` 洞察合成

在 **「设置 → 知识库（KMS）」** 中，可构建面向个人或团队的离线 Markdown 知识维基：

1. **多 Wiki 分库**：输入新 Wiki 名称点击创建（也可随时删除不需要的库）；上方标签条点击切换不同 Wiki（显示页数统计）；
2. **全文搜索**：顶部搜索框对所有 Wiki 页面正文执行即时搜索，展示匹配的 `wiki/page` 徽章与首行上下文摘要；
3. **页面增删改**：选中某个 Wiki 后，点击已有页面加载正文，或在底部输入新页面名与 Markdown 正文点击 **「保存」**；
4. **`/dream` 洞察合成**：在底部输入框用分号 `;` 分隔输入多条零散笔记或会话洞察，点击执行 **`/dream`**，引擎会合成整理成结构化知识页面并保存到对应 Wiki，弹出成功通知。

---

## 8.8 个性化（`AGENTS.md` / Persona / 偏好学习）

打开 **「设置 → 个性化」**：
- **Persona / 偏好注入总开关**：控制是否在对话启动时注入个性设定（对应 `config.toml` 中的 `[active].persona`，默认开启）；
- **全局用户自定义指令（`~/.zhuye/AGENTS.md`）**：在多行文本框编辑并点击保存（实时显示字节数统计）。该文件与各个项目根目录的 `AGENTS.md` 合并注入到模型上下文中；
  - 若项目 `AGENTS.md` 极大，可在 `~/.zhuye/desktop.json` 中可选设置 `"agents_md_max_bytes"` 控制截断字节上限（默认不截断、完整注入）；
- **人格档案 `persona.toml`**：在 `~/.zhuye/persona.toml` 或 `<workspace>/.zhuye/persona.toml` 中编写 `name`、`voice`、`principles`、`soul` 字段，在系统提示词中生成 `## Persona` 段落（工作区优先覆盖全局）；
- **自动偏好学习**：模型经内置 `preference` 工具学到的习惯会先以 `pending` 状态存放在 `~/.zhuye/preferences.json`，经用户 CLI `zhuye preference accept <key>` 确认后才会注入系统提示词。
