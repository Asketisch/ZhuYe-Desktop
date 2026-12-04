# 10 · 安全沙箱、可观测性、配置参考与排障

<p align="center">
  <b>中文</b> · <a href="10-security-observability-and-config.en.md">English</a>
</p>

本章系统梳理烛夜（ZhuYe）的四层安全防护体系（审批策略、持久化规则、OS 系统沙箱与守卫/脱敏）、15 种 Hooks 生命周期事件、Usage 与 Traces 全链路可观测中心、Remote 远端状态说明、`config.toml` 全段落参考与环境变量总表，以及常见故障排查清单。

---

## 10.1 权限审批策略与工作模式

为了兼顾开发效率与防误删风险，烛夜区分 **会话级审批策略（`ApprovalPolicy`）** 与 **工作模式（Working Mode）**：

### 1. 三档审批策略（写入 `gpui-prefs.json`，逐会话记住）

可在 Composer 权限选择器切换：
- **`Ask`（逐次询问）**：所有写操作、Shell 命令及外部扩展调用均弹窗审批（适合极高敏感度生产仓库）；
- **`Auto`（智能默认）**：常见只读与安全的普通开发流程自动通过，危险 Shell、越界写、高风险与外部工具触发审批；
- **`FullAccess`（完全权限 / 免确认）**：放行绝大多数常规执行动作。切换至 `FullAccess` 时桌面端会强制弹出 **二次安全确认模态框（`FullAccessDialog`）**，防止误触打开。

> 💡 **外部工具强制安全下限（Floor）**：凡来自 MCP Server、外部 Plugin 与 Runtime 的工具，引擎内核一律强制套用最小门禁 `Prompt`，不允许工具声明把主程序的最低审批下限擅自降为 `Auto`。

### 2. 三档工作模式（`/mode <auto|prompt|plan>`）

- **`auto`**：正常交互执行模式，常规安全权限按策略自动决定；
- **`prompt`**：严格人工确认倾向，更多敏感执行动作前暂停提示；
- **`plan`**：**只读规划模式**（禁止所有改文件、写磁盘与执行副作用命令的工具，仅允许读源码检索和 `PlanWrite` 起草方案）。

---

## 10.2 持久化权限规则、注入守卫、输出脱敏与安全审计

打开 **`Cmd/Ctrl+K` → 权限**（或「设置 → 行为与工具」下方）：

### 1. 权限规则增删查（`permissions.toml`）

- 规则按三个来源作用域合并展示：**`config`（来自 `config.toml` `[[permissions.rule]]`，优先级最高）**、**`project`（`<workspace>/.zhuye/permissions.toml`）** 与 **`user`（`~/.zhuye/permissions.toml`，桌面 GUI 默认写入）**；
- 在顶部表单填写：
  - **动作**：`allow`（放行）/ `ask`（询问）/ `deny`（禁止）；
  - **工具名**：如 `Bash`、`read`、`edit`、`mcp__...`；
  - **匹配模式**：针对 Bash 可填命令通配符如 `git *`、`cargo test *`，其他工具填工具参数 glob，点击添加即落盘生效。

### 2. 提示词注入防护（Prompt Guard）与输出脱敏（Sanitize）

可在「设置 → 行为与工具」开启或关闭，并在权限视图查看拦截计数：
- **Prompt Guard（默认开启）**：实时检测工具返回文本与外部抓取网页中的恶意提示词注入片段，统计展示 **已拦截工具定义数** 与 **已拦截输出数**；配合 `[provenance].mode`（`observe` / `enforce` / `off`）追踪被污染外部来源；
- **输出脱敏（Output Sanitize）**：开启后自动对对话及日志中的潜在敏感密钥/Token 字符串执行打码保护。

### 3. 依赖安全扫描（Security Audit）

权限视图底部的审计卡片支持一键触发依赖安全扫描（如基于项目清单或 `cargo audit` 的漏洞扫描），完成后在下方回显摘要报告。

---

## 10.3 OS 系统沙箱（macOS Seatbelt / Linux Landlock）

在 **`NavRoute::Sandbox`**（以及「设置 → 行为与工具」顶部快捷开关）：

- **内核级文件隔离**：所有 `bash` 工具命令默认运行在系统级沙箱中（macOS 使用 **Seatbelt** 沙箱配置，Linux 使用 **Landlock** 内核安全模块）；所有文件路径类工具参数均过 `resolve_sandbox_dir` 校验，严格禁止逃逸出工作区（抛出 `PathEscape`）；
- **可视化状态诊断**：
  - 展示当前识别的沙箱后端名、执行状态（**已强制生效** vs **直通 Passthrough**）、出站网络状态（**允许联网** vs **仅本机 Local Only**）与受保护路径清单；
  - 若检测到环境变量覆盖标志（如 `ZHUYE_SANDBOX`），会以黄色警告徽章明显标出；
- **两个实时开关按钮**：
  - **启用 / 禁用系统沙箱（`os_level`）**：写入 `config.toml` 的 `[sandbox].os_level`；
  - **允许 / 限制沙箱联网（`allow_network`）**：控制沙箱内运行的代码测试或脚本是否能访问外网，写入 `[sandbox].allow_network`。

---

## 10.4 Hooks 生命周期事件与管理（`设置 → 钩子`）

打开 **「设置 → 钩子（`NavRoute::Hooks`）」** 可启停已在配置与插件中注册的各个 Hook，并展开内置 **15 种内核 Hook 事件参考表**（供排查或编写 `hooks.json` 使用）：

| 事件名称 | 触发时机 | 允许的决策动作 |
|---|---|---|
| `pre_tool_use` | 工具执行前拦截，可允许、阻断或改写参数 | `allow` / `block` / `inject_message` |
| `post_tool_use` | 工具成功执行后通知或注入补充上下文 | `allow` / `block` / `inject_message` |
| `post_tool_use_failure` | 工具执行失败后审计通知 | `allow` |
| `stop` | 回合准备停机结束前校验（如自动测试不通过可打回要求继续） | `allow` / `block` / `inject_message` |
| `session_start` | 会话启动或重建完成后触发 | `allow` |
| `user_prompt_submit` | 用户提交输入进入执行队列前拦截 | `allow` / `block` / `inject_message` |
| `pre_compact` | 上下文压缩触发前 | `allow` / `block` / `inject_message` |
| `post_compact` | 上下文压缩完成后（信息通知） | `allow` |
| `session_end` | 会话结束关闭通知 | `allow` |
| `task_created` | 编排任务创建后通知 | `allow` |
| `task_completed` | 编排任务标记完成后触发 | `allow` |
| `task_updated` | 编排任务其他字段变更后触发 | `allow` |
| `before_model_call` | 发起模型调用前触发，支持路由切模型/改 `effort` 或拒绝 | `allow` / `block` / `inject_message` / `switch_model` |
| `on_model_pool_exhausted` | 模型凭据池全部耗尽/冷却时触发跨组降级切换 | `allow` / `switch_model` |
| `after_model_call` | 模型单次流式请求成功后触发，供额度记账或主动冷却 | `allow` / `cooldown_credential` |

---

## 10.5 Usage 用量统计与 Traces 可观测性中心

### 1. Usage 用量与费用分析（`⌘K` → 用量 / 设置 → 使用统计）

- **汇总指标卡**：输入 Token、输出 Token、缓存命中率、压缩累计节省 Token、记忆读写次数（Reads / Writes）、预估费用（USD）；
- **91 天活动热力图**：类似代码托管平台的按天活跃强度矩阵；
- **按模型用量明细**：列出排行前列的模型调用次数、累计 Token 与费用占比进度条；
- **当前实时会话 & 费率参考表**：同页提供当前会话即时统计与主流模型官方费率换算参考。

### 2. Traces 全链路可观测性中心（`NavRoute::Trace`）

包含 4 个专业可观测性标签页：
1. **Calls（LLM 请求明细）**：列举最近 30 个会话，选中任意会话查看其全部 LLM 调用时间线、耗时、使用模型、Token 明细与结束原因；
2. **Spans（Span 耗时树）**：读取最近 7 天日志，按天还原每次工具执行、模型流式输出与 Hook 的结构化耗时树；
3. **Activity（实时活动流）**：查看宿主机内部高频行为与遥测活动事件流；
4. **Media（媒体工作台）**：自动扫描并预览项目/数据目录下关联的图像媒体资产。

---

## 10.6 Remote 远程接入面板说明

桌面端保留了面向移动端与远端开发兼容的 **`NavRoute::Remote`** 视图（包含 4 个管理卡片）：
1. **iOS 设备 / 远端 Daemon**：配置共享端点主机、端口（默认 `4732`）与共享认证 Token；
2. **Tailscale 网络与状态服务器**：探测本机 Tailscale 在线状态、IPv4/DNS 及生成暴露 JSON-RPC 的桌面 Daemon 命令提示；
3. **SSH 远程主机与远端会话**：登记常用 SSH 服务器（别名、IP、默认端口 `22`、用户名、远端工作目录）并绑定/断开远端会话；
4. **只读 HTTP `/status` 服务器**：查看端口监听状态与探测。

> 注：Remote 视图当前作为桌面端的底层兼容入口保留，部分功能及自动化入口仍在随上游规划演进（详见仓库 `docs/plans/ssh-remote.md`），未列入普通用户侧栏默认入口。

---

## 10.7 `config.toml` 配置段参考与环境变量总表

修改 `~/.zhuye/config.toml` 后支持热重载（在 **「设置 → 高级」** 内置支持语法高亮的原始 TOML 编辑器，提交时会在服务端执行 `ZhuyeConfig::load_from_str` 严格校验，错误无法写坏配置）。旧版 v1 配置文件会在加载时自动幂等迁移为 `config_version = 2`（`[[model_group]]` 与 `[subagent_models]`）。

### `config.toml` 核心配置段一览

| 配置段 | 用途说明 |
|---|---|
| `[active]` | `group`（活跃模型组 ID）、`persona`（是否注入个性化，默认开）、`bundled_skills`（内置 15 技能开关，默认关）、`tools` / `disallowed_tools`（全局工具白/黑名单） |
| `[[model_group]]` | 模型接入数组（`id` / `label` / `endpoint` / `base_url` / `api_key` / `model` / `temperature` / `max_tokens` / `timeout_secs` / `[[model_group.credentials]]` 多凭据与额度） |
| `[model]` & `[context_windows]` | 默认 `context_window`、`reasoning_effort`（`low`..`ultra`）；`[context_windows]` 按模型名覆盖上下文长度 |
| `[model_discovery]` | `model = "free"` 免费模型清单发现规则配置 |
| `[routing]` & `[routing.main]` | `max_attempts`（默认 `10`）、`fallbacks` 跨组降级清单、6 档复杂度目标模型 |
| `[plugins]` & `[plugins.config.<name>]` | `enabled_plugins` / `disabled_plugins` 权威列表与各插件 `user_config` 参数 |
| `[sandbox]` | `os_level`（Seatbelt/Landlock 开关，默认开启）、`allow_network`（是否允许联网） |
| `[[permissions.rule]]` | 随主配置下发的工具权限白/黑/问规则（`tool` / `action` / `shell_pattern`） |
| `[prompt_guard]` / `[sanitize]` / `[provenance]` | 提示词注入防护、输出敏感脱敏与来源污染追踪策略（`observe` / `enforce` / `off`） |
| `[compact]` / `[dynamic_context]` / `[cache_warming]` | 自动压缩参数、动态尾部状态开关（默认关）、Prompt Cache TTL 主动保温（默认关，因自发产费需显式开启） |
| `[tool_results]` / `[tool_journal]` / `[turn_scheduling]` | 工具输出内联上限（默认溢出落盘并附读取路径）、严格工具日志（`strict = true`）、串行回合调度（`serial = true`） |
| `[token_budget]` / `[task_budget]` | Token 用量提醒预算；每根任务树与子代理共享的 `total_tokens` / `deadline_seconds` / `subagent_dispatches` / `final_answer_tokens` 限制 |
| `[mcp_servers]` / `[lsp_servers]` | MCP 服务器定义（stdio/http/OAuth）与 LSP 语言服务器命令 |
| `[hooks]` / `[goal]` / `[web_search]` | Hook 启停、Goal 默认参数、Brave Search API Key 等 |

### 常用环境变量一览

| 环境变量 | 作用 |
|---|---|
| `ZHUYE_HOME` | 覆盖默认数据目录 `~/.zhuye/`，将配置、会话、记忆、插件等整目录迁移至指定位置 |
| `ZHUYE_MODEL` | 运行前强行覆盖模型规格；设为 `mock` 或 `mock/...` 可离线零网络调试 |
| `ZHUYE_PROVIDER` | 运行前强行覆盖活跃模型组 ID |
| `OPENAI_API_KEY` / `ANTHROPIC_API_KEY` | 仅针对组 ID 为 `openai` / `anthropic` 的凭据兜底（其余自定义组不读 env） |
| `OLLAMA_HOST` / `OLLAMA_API_KEY` | 仅针对组 ID 为 `ollama` 的服务地址与密钥兜底 |
| `GEMINI_API_KEY` / `GOOGLE_API_KEY` | 仅针对组 ID 为 `google` 的密钥兜底（前者优先） |
| `ZHUYE_MEMORY_BACKEND` | 记忆存储后端：默认 `markdown`；设为 `sqlite` 开启 `memory.db`（FTS5 中文全文检索） |
| `ZHUYE_MODELS_DEV_REFRESH` | `models.dev` 社区目录 24 小时后台刷新开关；设为 `0` 完全关闭联网刷新 |
| `ZHUYE_UPDATE_URL` | 自定义更新检查器请求的目标 Release JSON API 地址 |
| `ZHUYE_SANDBOX` | 沙箱覆盖标志（由内部/测试沙箱调度使用，GUI 沙箱页会在检测到时显示提示徽章） |
| `RUST_LOG` | 诊断日志过滤级别（如 `warn,zhuye=info` 或 `debug`） |

---

## 10.8 常见问题排查（FAQ）

1. **macOS 双击 `.app` 报错“已损坏”或“无法验证开发者”**
   - 原因：未公证的 ad-hoc 签名被 macOS Gatekeeper 隔离。
   - 解决：终端执行 `xattr -cr ~/Applications/ZhuYe.app` 后再打开（参见 [第 01 章](01-install-and-launch.md)）。

2. **首次发消息提示未配置模型或认证失败**
   - 确认已在「设置 → 模型设置」勾选/配置了一个有效的模型组，填对 API 格式（例如 OpenAI Chat / Anthropic / Google / Ollama）及有效 `API Key`，并可用列表右侧测试图标验证连通性；无密钥可配置免费网关组并设 `model = "free"`。

3. **安装了第三方插件，但在对话里找不到命令/工具？**
   - 检查三处：1)「安装」不等于「启用」—— 确认 `~/.zhuye/config.toml` 的 `[plugins].enabled_plugins` 含有精确的 `<manifest.name>@inline`（注意用的是清单内的 `name` 而非文件夹名）；2) 若插件含原生组件（如 `browser` / `computer-use` / `shell` / `git-tools`），是否已先在对应目录完成 Cargo 二进制编译；3) 纯工具门控型插件改变开关后需新建或重启会话生效。

4. **右侧浏览器面板能看网页，但让 Agent 自动点击网页却说没有浏览器工具？**
   - 桌面端受控浏览器画面展示（`browser_backend`）开箱即用，但把操作工具暴露给 Agent 需要启用 `browser@inline` 插件：先运行 `bash zhuye-agent/scripts/build_browser_plugin.sh` 构建二进制，再通过「插件 → 安装本地插件」挂载并启用 `zhuye-agent/plugins/browser`。

5. **为何在 Side-Channel 旁路任务中修改文件的请求被拒绝？**
   - 旁路通道按设计不写 rollout 会话日志；当配置启用了 `[tool_journal].strict = true` 时，内核要求非只读工具必须先成功落盘审计日志，因此会拒绝旁路内的写入操作。请在旁路中使用只读分析任务，或关闭 `strict` 工具日志要求。

6. **按 `Cmd+W` 后窗口消失，如何找回运行中的会话？**
   - 在 macOS 下 `Cmd+W` 默认是隐藏应用到托盘并保活后台任务。按全局热键 **`Cmd+Shift+Space`** 或点击 macOS 顶部系统托盘图标即可秒级唤回，所有对话与后台进程均完好无损。

7. **手改 `config.toml` 后哪些立即生效，哪些需要重开会话？**
   - 模型组、智能路由 `model-routing`、`background-watch`、外部挂载插件、`[cache_warming]` 与持久化权限规则支持**热重载**；纯工具门控开关（如 `web-search` / `notebook` / `tool-defer` / `lsp` / `verify-hooks`）与部分仅建会话时读取的配置（如 `[turn_scheduling]`）变更后请开启新会话或重启应用。
