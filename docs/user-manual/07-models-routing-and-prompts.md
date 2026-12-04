# 07 · 模型接入、智能路由、额度与提示词

<p align="center">
  <b>中文</b> · <a href="07-models-routing-and-prompts.en.md">English</a>
</p>

烛夜引擎自 Config v2 起彻底统一了模型接入单元：**模型组（`[[model_group]]`）**。本章涵盖如何配置厂商与自定义端点、拉取模型清单与配置多模态/思考能力、多凭据池与健康检查、免费模型、套餐额度智能切换、智能路由与分级策略，以及提示词模板管理。

---

## 7.1 核心概念：模型组（`[[model_group]]`）与 `<group_id>/<model>`

在烛夜中，所有模型均通过 **模型组（Model Group）** 注册：
- **组 ID（`id`）**：唯一且不含斜杠 `/`（禁止使用保留字 `mock`）；组 ID 同时就是 **凭据池名称** 与模型规格前缀；
- **模型规格写法**：`<group_id>/<model_name>`（例如 `openai/gpt-5`、`bigmodel-coding/glm-4.7`、`ollama/qwen3:32b`）；
- **4 种兼容 Wire API 线格式（`endpoint`）**：
  1. `openai`（支持标准 OpenAI Chat Completions；若开启 `responses_api = true` 则走 Responses API）；
  2. `anthropic`（支持官方及第三方免 Key Anthropic 兼容网关如 LM Studio）；
  3. `google`（Google Gemini `streamGenerateContent`；官方端点使用 `x-goog-api-key`，自定义 `base_url` 使用 Bearer）；
  4. `ollama`（本地 Ollama；专属支持 `keep_alive_secs`、`num_ctx`、`num_gpu` 三项本地推理参数）。

### 活跃模型解析优先级（从高到低）

1. 环境变量 `ZHUYE_PROVIDER`（显式覆盖组 ID）；
2. 环境变量 `ZHUYE_MODEL=mock` 或 `mock/...`（离线测试 Mock 特判）；
3. `config.toml` 的 `[active].group`；
4. `ZHUYE_MODEL` 自带的已知组前缀；
5. 第一个配置了有效凭据的模型组。

---

## 7.2 在设置中管理供应商与模型能力（`模型设置`）

打开 **「设置（`Cmd/Ctrl+,`）→ 模型设置」**（或从 `/model` 页右上角点击进入）：

### 1. 添加供应商与 35 个内置预设

点击左栏底部 **「+ 添加供应商」** 进入分两栏卡片展示的预设选择界面：
- **智谱专区（4 项）**：智谱 Coding Plan（国内 / 国际 z.ai）、智谱通用 API（国内 / 国际）；
- **其他厂商与自定义（31 项）**：包含「**+ 创建自定义供应商**」，以及 Kimi / Kimi Code、MiniMax、DeepSeek、阿里云百炼 / DashScope（国内 / 国际 / Coding / Token）、小米 MiMo、腾讯云 TokenHub（广州/新加坡）、火山方舟（通用 / Coding / Agent）、阶跃星辰 StepFun、OpenAI、Anthropic、xAI、硅基流动 SiliconFlow、OpenRouter、OpenCode Go / Zen（Responses / Anthropic / Chat）等开箱预设。
- 点选任意预设会自动回填推荐 `Base URL` 与默认 `API 格式`，填入 `API Key` 保存即刻生效并热重载；对于无需密钥的本地网关（如 Ollama / vLLM / LM Studio），Key 留空即可。

### 2. 供应商详情页操作与单模型弹窗

选中左侧列表中的任意供应商组，右侧可进行全面管理：
- **基础表单**：调整显示名称（`label`）、API 格式、`Base URL`、`API Key`（掩码显示）、默认模型与自动压缩阈值比例；
- **菜单操作**：设为默认供应商、从端点自动拉取可用模型列表（`GET /v1/models`）、重命名与高级配置、删除供应商；
- **单模型测试（Test Connection）**：模型列表每条右侧提供连通性测试图标，点击立即发起轻量测试请求并回显耗时与回复状态；
- **「+ 添加模型 / 编辑模型」原生弹窗**：
  - 若在「添加模型」时已填妥有效端点，`ModelDialogState` 会自动拉取远端可选模型供筛选回填；
  - **智能配置（Smart Config）开关**：开启后输入模型 ID 时自动匹配本地知识库 / `models.dev` 元数据，自动填充推荐的上下文窗口、最大输出 Token、视觉多模态开关与推理等级；
  - **完整高级能力字段**：
    - `上下文窗口`（Context Window，覆盖写入 `[context_windows]`）；
    - `最大输出 Token`（Max Output Tokens）；
    - `输入类型` 多模态标记（文本 / 图片 / PDF / 视频）；
    - `推理等级列表` 与 `推理参数映射`（按档位覆盖 JSON 参数，如 `{ "high": { "reasoning_effort": "high" } }`）。

---

## 7.3 多凭据池轮转、免费模型与套餐额度监控

### 1. 多凭据池与健康诊断

单个模型组可配置多把 `[[model_group.credentials]]` API Key：
- 当某把 Key 遭遇 `429` 限流或额度耗尽，引擎会自动记录**冷却期（Cooldown）**并无缝切换到同组下一把健康凭据；
- 供应商列表与「设置 → 高级 → 凭据池健康诊断」实时展示各组健康数量（如 `2/3 健康`）及是否存在冷却凭据；
- **`anthropic` / `openai` / `ollama` / `google` 四个同名组**保留环境变量兜底：`ANTHROPIC_API_KEY`、`OPENAI_API_KEY`、`OLLAMA_HOST`/`OLLAMA_API_KEY`、`GEMINI_API_KEY`/`GOOGLE_API_KEY`；自定义 ID 组不读取系统环境变量，避免串 Key。

### 2. 免费模型自动发现（`model = "free"`）

将模型组的 `model` 设为 **`"free"`** 后（配合内置 `[model_discovery]` 规则）：
- 运行时会自动从网关清单筛选零付费/免费额度模型并选择最合适条目执行，免去手工追随免费模型 ID 变更的麻烦。

### 3. `smart-switch` 后台额度轮询与跨组故障切换

- **主动轮询（`smart-switch` 内置默认开启插件）**：若模型组凭据声明了 `check_via` 余额/套餐查询配置，后台驱动每 **300 秒**（5 分钟）主动轮询最新余额/Coding Plan 剩余比例；即将耗尽时提前主动标记冷却，充值恢复后自动解除冷却；
- **跨模型组 Failover（`auto_failover`）**：当当前模型组所有凭据全部耗尽/冷却时，发出 `group_drained` 信号并根据路由策略平滑切换至备用组，不让长任务中途失败。

---

## 7.4 智能路由与思考深度控制

在 **「设置 → 模型设置 → 智能路由」** 顶部入口进入路由控制面板（对应 `[plugins.config.model-routing]` 与 `[routing.main]`）：

### 1. TierRouter 三级自动分级（`model-routing` 插件）

- **自动分级开关（`auto_tier`）**：根据当前用户消息复杂度启发式评估，自动在三档模型之间分配算力与成本：
  - **Cheap 轻量档**（例如 `openai/gpt-4o-mini`）：适合简单解释、轻量翻译、小改单；
  - **Standard 标准档**（例如 `openai/gpt-5`）：适合日常编码与问答；
  - **Flagship 旗舰档**（例如 `anthropic/claude-opus-4`）：适合复杂架构设计、长链排障；
- **防抖动迟滞（`hysteresis`，范围 `1–20`，默认 `2`）**：要求连续若干轮判断稳定后才降档，防止单个会话中模型频繁横跳导致 Prompt Cache 失效。

### 2. 复杂度路由与跨模型降级（`[routing.main]`）

- **6 档 Effort → 模型映射**：可为 `low`、`medium`、`high`、`xhigh`、`max`、`ultra` 分别指定独立模型 `provider/model`；
- **最大调用尝试次数（`max_attempts`，默认 `10`）**：包含初始请求 + 瞬时网络/SSE 中断/5xx/429 的引擎内自动重试次数上限；
- **跨模型降级列表（`fallbacks`）**：以逗号分隔的备选模型序列（如 `openai/gpt-4o-mini, anthropic/claude-haiku-4-5`），当主模型故障或配额烧穿时按序无缝兜底；
- **目录刷新（`models_dev_refresh`）与配额记账（`quota_tracking`）**：可在同一页面一键开关并点击「保存路由策略」（立即热重载生效）。

### 3. 思考深度（Reasoning Effort）与按模型族钳制

- **6 档强度**：`low` → `medium` → `high` → `xhigh` → `max` → `ultra`；
- **修改方式**：Composer 栏选择器、斜杠命令 `/effort <level>` 或全局快捷键 `Cmd/Ctrl+Shift+R` 循环切换；
- **自动钳制保护**：发送请求前引擎会按目标模型族真实能力上限自动钳制，例如部分 `qwen` 系最高 `high`、`deepseek` 到 `max`、支持最高档推理的系列可至 `ultra`，避免因传入过高档位导致接口报错。

---

## 7.5 上下文窗口与压缩机制

- **上下文上限来源**：优先读取 `[context_windows]` 按模型自定义映射表（或模型编辑弹窗设置的上下文窗口），否则读取 `[model].context_window` 或内置模型目录回退表；
- **自动压缩（Auto Compact）**：当对话上下文占用达到阈值（默认 `85%`，即 `0.85`）且未在 30 秒防抖窗口内刚压缩过时，自动摘要早期轮次以腾出空间（可通过检查器中的硅晶沙盘与压缩明细查看每次节省 Token 数）；
- **手动压缩**：随时使用 `/compact`（可带重点，如 `/compact 保留 API 协议约束与报错堆栈`）或命令面板「压缩上下文」。

---

## 7.6 提示词库与生效系统提示词预览（`/prompt`）

输入斜杠命令 **`/prompt`** 打开全屏「提示词库」视图，或在对话输入框底部直接使用 **Prompts 两级选择弹出层**：

- **内置系统预设模板**：可直接点击「预览」展开全文，或点击「发送」直接作为本轮请求发起；
- **用户/项目自定义模板**：自动扫描加载 **`~/.zhuye/prompts/*.md`**（全局用户级）与 **`<workspace>/.zhuye/prompts/*.md`**（项目级），在输入栏两级选择器中按来源分组展示；
- **查看「当前生效提示词」**：Prompts 顶部支持展开当前活跃模型组、系统提示词切分片段（Sections Count）与每段实际内容预览（每段截取前 400 字符供核对），也可在「设置 → 高级」查看当前生效系统提示词层。
