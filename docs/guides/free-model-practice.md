# 免费与本地模型实践测试指南（桌面端）

<p align="center">
  <b>中文</b> · <a href="free-model-practice.en.md">English</a>
</p>

用**免费模型池**或**本地 Ollama 模型**跑通烛夜 ZhuYe 桌面端完整 agent 链路 —— 不需要付费 API Key，也不产生费用。

> 上游实模型测试文档见 [`zhuye-agent/tests/live/README.md`](../../zhuye-agent/tests/live/README.md)；本篇说明桌面端对应的测试层级、模型组配置与无头全链路驱动方式。

---

## 1. 为什么需要实模型演练

桌面端测试分层（详见 [tests/AGENTS.md](../../tests/AGENTS.md)）中各层的定位如下：

| 层 / 套件 | 宿主机 / UI | 模型后端 | 用途 |
|---|---|---|---|
| **L2**（`tests/frontend/`） | GPUI 无头测试（`HostRuntime::boot_for_test`） | 无网络 | 验证 GPUI 交互、66 变体归约、路由与帧预算 |
| **L3**（`tests/backend/`） | 真 `desktop-host` + `gpui` | 本地 mock / `wiremock` | 验证宿主机服务、并发、持久化与能力覆盖 |
| **`e2e-gateway`**（`tests/e2e_gateway/`） | 无头 `desktop_ipc_bridge`（真服务 + `AgentThread`） | 上游 `ScriptedGateway`（离线确定性 HTTP/SSE） | 零 token 跑完 12 组 36 个端到端场景（进 CI） |
| **L6**（`tests/live/`） | 无头 `desktop_ipc_bridge` / 真窗口 | **真实免费模型或本地模型** | 验证真实 SSE 分块、推理字段、429 限流与真实工具调用 |

L3 与 `e2e-gateway` 的假网关测试不到真实模型的不确定流式帧、真实 429 限流和真实工具调度质量；L6 默认跳过（不设 `ZHUYE_LIVE=1` 不发网络请求），避免全局免费池配额干扰 CI。

---

## 2. 三条常用车道

| 车道 | 端点 / 接入 | 凭据 | 前置条件 |
|---|---|---|---|
| **Kilo 免费池**（免 Key） | `https://api.kilo.ai/api/gateway` | 免 Key（空字符串） | 联网可达 |
| **本地兼容网关** | `http://127.0.0.1:18900` | 按网关要求配置 Key | 本地兼容网关已启动 |
| **本地 Ollama**（无限额度、离线） | `http://127.0.0.1:11434` | 无需凭据 | 已安装 Ollama 并拉取支持 tool calling 的模型（如 `qwen2.5:7b`） |

> ⚠️ 匿名免费池存在全局配额限制（连续跑若干轮后可能返回 `429 PROMOTION_MODEL_LIMIT_REACHED`）及地区策略门控（`403`）；L6 用例遇到上游配额或地区错误时按**跳过（SKIP）**而非失败处理。需要稳定、无配额限制地跑通全部 36 场景时，推荐使用本地 Ollama。

---

## 3. 配置模板（`[[model_group]]` 模型组架构）

桌面端已全面采用 `[[model_group]]` 作为唯一模型接入单元，请使用 `[active].group` 与 `[[model_group]]` 配置（旧版 `[active].provider` 与固定 `[openai]` 段已在读入时自动迁移，不应再作为新模板编写）。

### 3.1 免 Key 免费池（Kilo 车道）

> **关键规则**：免 Key 接入建议使用 `[[model_group.credentials]]` 数组形态并将 `api_key = ""` 显式写入条目（`OpenAIClient` 对空 key 不发送 `Authorization` 头）。

```toml
# ~/.zhuye/config.toml（或 $ZHUYE_HOME/config.toml）
[hooks]
enabled = []

[active]
group = "kilo-free"

[[model_group]]
id = "kilo-free"
label = "Kilo Free"
endpoint = "openai"
base_url = "https://api.kilo.ai/api/gateway"
model = "free"                       # 运行时从清单自动挑选免费模型
timeout_secs = 300                   # 建连 + 读空闲双层超时

[[model_group.credentials]]
label = "kilo-anon"
api_key = ""
base_url = "https://api.kilo.ai/api/gateway"

[model_discovery]
enabled = true                       # 关闭时 model = "free" 直接报错
timeout_secs = 30
```

### 3.2 本地 Ollama 车道（离线无限额度）

Ollama 走原生 `/api/chat`（`endpoint = "ollama"`），本地无免费清单概念，需直接写具体模型名：

```toml
[active]
group = "ollama"

[[model_group]]
id = "ollama"
label = "Local Ollama"
endpoint = "ollama"
base_url = "http://127.0.0.1:11434"
model = "qwen2.5:7b"
timeout_secs = 120
```

### 3.3 动态发现规则

配置 `model = "free"` 时，引擎通过 `zhuye_llm::FreeModelRules` 从端点模型列表动态选择真实模型 ID（依次结合供应商 `isFree` 标记、`[model_discovery].always_free` 白名单与 `free_id_patterns` 模式，并支持 `[model_discovery].tos_avoid = true` 过滤隐私条款敏感模型）。

---

## 4. 运行命令

### 4.1 离线网关全链路（零 Token、CI 同款）

经无头桥接器 `crates/desktop-host/examples/desktop_ipc_bridge/` 驱动真 `desktop-host` 与 `AgentThread`，配合本地 `ScriptedGateway` 跑完 12 组 36 场景：

```bash
bash tests/run_all.sh e2e-gateway
# 或直接执行：
bash tests/e2e_gateway/run.sh

# 定向运行单个或多个场景：
ZHUYE_E2E_GATEWAY=1 ZHUYE_E2E_SCENARIOS="plan_dev_commit background_session_switch" bash tests/live/desktop_e2e.sh
```

### 4.2 真模型无头演练（L6）

```bash
# 使用配置文件 tests/live/desktop_e2e.toml（参考 tests/live/desktop_e2e.example.toml 创建）
ZHUYE_LIVE=1 bash tests/run_all.sh live

# 或指向本地 Ollama 跑完整矩阵：
ollama pull qwen2.5:7b
ZHUYE_LIVE=1 \
ZHUYE_LIVE_PROVIDER=ollama \
ZHUYE_LIVE_BASE_URL=http://127.0.0.1:11434 \
ZHUYE_LIVE_MODELS=qwen2.5:7b \
bash tests/run_all.sh live
```

### 4.3 真机窗口实模型演练

```bash
ZHUYE_LIVE=1 bash tests/live/window_e2e.sh
```

### 常用环境变量

| 变量 | 默认值 | 说明 |
|---|---|---|
| `ZHUYE_LIVE` | 空 | 设 `1` 才允许 L6 发起真实模型网络请求 |
| `ZHUYE_E2E_GATEWAY` | `0` | 设 `1` 走本地确定性 `ScriptedGateway` 网关 |
| `ZHUYE_E2E_TOML` | 自动探测 | 显式指定演练配置 TOML 路径 |
| `ZHUYE_E2E_SCENARIOS` | 空 | 空格或逗号分隔的场景筛选列表 |
| `ZHUYE_LIVE_PROVIDER` / `BASE_URL` / `API_KEY` / `MODELS` | 视配置 | 覆盖运行期端点、密钥与模型列表 |
| `ZHUYE_LIVE_RETRIES` / `ZHUYE_LIVE_RETRY_DELAY` | `0` / `65` | 限流重试次数与间隔（须覆盖 60s 凭据冷却窗口） |

---

## 5. 在 GPUI 界面中配置免费池

打开 **设置 → 模型组**（或导航栏 **Models**）：

1. 新建或选择一个 `endpoint = "openai"` 的模型组（如 `kilo-free`），将 `base_url` 设为 `https://api.kilo.ai/api/gateway`，在凭据池中添加免 Key 凭据（`api_key` 留空）。
2. 将模型设为 `free`（确保 `[model_discovery].enabled = true`），或在模型弹窗中点击拉取模型列表 —— `services::models::list_provider_models` 对 `openai` 兼容端点已支持免 Key 拉取，并标注 `免费` 与 `tos_sensitive` 标识。
3. 如对条款敏感，可在 **设置 → 行为** 中开启 `[model_discovery].tos_avoid` 过滤。

---

## 6. 常见故障排查

| 现象 | 原因 | 解决方法 |
|---|---|---|
| `provider 未注册任何凭据` | 顶层单值 `api_key` 留空且未配置 `[[model_group.credentials]]` | 在该模型组下显式添加一条 `[[model_group.credentials]]`（`api_key = ""`） |
| `model = "free"` 解析失败或退回兜底 | 清单端点不可达、`[model_discovery].enabled = false` 或全被 `tos_avoid` 过滤 | 查看状态栏 `degraded_reason`，核对 `base_url` 与 `[model_discovery]` 设置 |
| `RATE_LIMITED` / `ALL_CREDENTIALS_EXHAUSTED` | 匿名免费池触及上游全局配额并进入 60s 冷却 | 等待冷却结束、更换账号或改用本地 Ollama |
| `AUTH_FAILED` | 所选模型不是真免费模型 | 核对端点模型列表中的 `isFree` 标记，或填写真实可用 API Key |
| 思考内容缺失 | 端点返回非标准思考增量字段 | 引擎默认支持 `reasoning_content` 与 `reasoning`，确认服务端输出格式 |
