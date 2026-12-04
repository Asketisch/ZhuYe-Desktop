# 07 · Models, Smart Routing, Quotas & Prompts

<p align="center"><a href="07-models-routing-and-prompts.md">中文</a> · <b>English</b></p>

Since Config v2, the ZhuYe engine has completely unified its model access unit into **Model Groups (`[[model_group]]`)**. This chapter covers how to configure providers and custom endpoints, fetch model lists and configure multimodal/reasoning capabilities, manage multi-credential pools and health diagnostics, use free models, enable smart plan quota switching, configure smart routing and tiered routing strategies, and manage prompt templates.

---

## 7.1 Core Concepts: Model Groups (`[[model_group]]`) and `<group_id>/<model>`

In ZhuYe, all models are registered through **Model Groups**:
- **Group ID (`id`)**: Must be unique and contain no forward slashes `/` (the reserved word `mock` is forbidden). The group ID also serves as both the **credential pool name** and the model specification prefix.
- **Model specification syntax**: `<group_id>/<model_name>` (for example, `openai/gpt-5`, `bigmodel-coding/glm-4.7`, `ollama/qwen3:32b`).
- **4 compatible Wire API formats (`endpoint`)**:
  1. `openai` (supports standard OpenAI Chat Completions; when `responses_api = true` is enabled, uses the Responses API);
  2. `anthropic` (supports official endpoints as well as third-party keyless Anthropic-compatible gateways such as LM Studio);
  3. `google` (Google Gemini `streamGenerateContent`; official endpoints use `x-goog-api-key`, while a custom `base_url` uses Bearer auth);
  4. `ollama` (local Ollama; exclusively supports three local inference parameters: `keep_alive_secs`, `num_ctx`, and `num_gpu`).

### Active Model Resolution Priority (Highest to Lowest)

1. Environment variable `ZHUYE_PROVIDER` (explicitly overrides the group ID);
2. Environment variable `ZHUYE_MODEL=mock` or `mock/...` (special case for offline testing Mock);
3. `[active].group` in `config.toml`;
4. A known group prefix included in `ZHUYE_MODEL`;
5. The first model group configured with valid credentials.

---

## 7.2 Managing Providers and Model Capabilities in Settings (`Model Settings`)

Open **Settings (`Cmd/Ctrl+,`) → Model Settings** (or click through from the top-right corner of the `/model` page):

### 1. Adding Providers and 35 Built-in Presets

Click **+ Add Provider** at the bottom of the left sidebar to open the two-column card preset selector:
- **Zhipu Section (4 presets)**: Zhipu Coding Plan (China / International z.ai), Zhipu General API (China / International);
- **Other Providers & Custom (31 presets)**: Includes **+ Create Custom Provider**, plus out-of-the-box presets for Kimi / Kimi Code, MiniMax, DeepSeek, Alibaba Cloud Bailian / DashScope (China / International / Coding / Token), Xiaomi MiMo, Tencent Cloud TokenHub (Guangzhou / Singapore), Volcengine Ark (General / Coding / Agent), StepFun, OpenAI, Anthropic, xAI, SiliconFlow, OpenRouter, OpenCode Go / Zen (Responses / Anthropic / Chat), and more.
- Selecting any preset automatically fills in the recommended `Base URL` and default `API Format`. Enter your `API Key` and save for immediate effect with hot reload. For local gateways that require no key (such as Ollama / vLLM / LM Studio), leave the Key blank.

### 2. Provider Detail Actions and Single-Model Dialog

Select any provider group in the left list to manage it in full on the right:
- **Basic Form**: Adjust the display name (`label`), API format, `Base URL`, `API Key` (masked), default model, and auto-compaction threshold ratio;
- **Menu Actions**: Set as default provider, automatically fetch available models from the endpoint (`GET /v1/models`), rename and access advanced settings, or delete the provider;
- **Single-Model Test (Test Connection)**: Each row in the model list includes a connectivity test icon on the right; clicking it immediately sends a lightweight probe request and displays latency and response status;
- **+ Add Model / Edit Model Native Dialog**:
  - When adding a model with a valid endpoint already configured, `ModelDialogState` automatically fetches remote available models for filtering and auto-fill;
  - **Smart Config Toggle**: When enabled, typing a model ID automatically matches the local knowledge base / `models.dev` metadata to pre-fill the recommended context window, max output tokens, vision multimodal toggle, and reasoning effort levels;
  - **Full Advanced Capability Fields**:
    - `Context Window` (overrides `[context_windows]`);
    - `Max Output Tokens`;
    - `Input Types` multimodal flags (Text / Image / PDF / Video);
    - `Reasoning Effort Levels` and `Reasoning Parameter Mapping` (per-level JSON parameter overrides, e.g., `{ "high": { "reasoning_effort": "high" } }`).

---

## 7.3 Multi-Credential Pool Rotation, Free Models, and Plan Quota Monitoring

### 1. Multi-Credential Pool and Health Diagnostics

A single model group can hold multiple `[[model_group.credentials]]` API Keys:
- When a key hits a `429` rate limit or exhausts its quota, the engine automatically records a **Cooldown** period and seamlessly rotates to the next healthy credential in the same group;
- Both the provider list and **Settings → Advanced → Credential Pool Health Diagnostics** display live per-group health counts (e.g., `2/3 healthy`) and whether any credentials are in cooldown;
- **The four standard groups (`anthropic` / `openai` / `ollama` / `google`)** preserve environment variable fallbacks: `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `OLLAMA_HOST`/`OLLAMA_API_KEY`, and `GEMINI_API_KEY`/`GOOGLE_API_KEY`. Groups with custom IDs do not read system environment variables to prevent cross-key leakage.

### 2. Free Model Auto-Discovery (`model = "free"`)

When a model group's `model` is set to **`"free"`** (working alongside built-in `[model_discovery]` rules):
- At runtime, the engine automatically filters the gateway's catalog for zero-cost / free-quota models and picks the most suitable entry, saving you from manually tracking changing free model IDs.

### 3. `smart-switch` Background Quota Rotation and Automatic Group Switching

- **Active Polling (`smart-switch` built-in plugin, enabled by default)**: If a model group's credentials declare a `check_via` balance/plan query configuration, the background driver polls the latest balance or Coding Plan remaining quota every **300 seconds** (5 minutes). It proactively marks credentials for cooldown before exhaustion and automatically clears the cooldown once topped up or replenished;
- **Cross-Group Failover (`auto_failover`)**: When every credential in the current model group is exhausted or in cooldown, the engine emits a `group_drained` signal and performs automatic group switching to a backup group according to the routing policy, preventing long-running tasks from failing midway.

---

## 7.4 Smart Routing and Reasoning Effort Control

Access the routing control panel from the top bar in **Settings → Model Settings → Smart Routing** (corresponding to `[plugins.config.model-routing]` and `[routing.main]`):

### 1. TierRouter Three-Tier Automatic Routing (`model-routing` Plugin)

- **Tiered Routing Toggle (`auto_tier`)**: Heuristically evaluates the complexity of the current user message to automatically allocate compute and cost across three model tiers:
  - **Cheap Tier** (e.g., `openai/gpt-4o-mini`): Suitable for simple explanations, lightweight translation, and minor edits;
  - **Standard Tier** (e.g., `openai/gpt-5`): Suitable for everyday coding and Q&A;
  - **Flagship Tier** (e.g., `anthropic/claude-opus-4`): Suitable for complex architecture design and long-chain troubleshooting;
- **Anti-Flap Hysteresis (`hysteresis`, range `1–20`, default `2`)**: Requires several consecutive turns of stable classification before downgrading a tier, preventing frequent mid-session model hopping that would invalidate Prompt Cache.

### 2. Complexity Routing and Cross-Model Fallbacks (`[routing.main]`)

- **6-Level Effort → Model Mapping**: Assign an independent `provider/model` for each of `low`, `medium`, `high`, `xhigh`, `max`, and `ultra`;
- **Max Attempts (`max_attempts`, default `10`)**: Total in-engine attempt limit including the initial request plus automatic retries for transient network errors, SSE drops, 5xx responses, and 429s;
- **Cross-Model Fallback List (`fallbacks`)**: A comma-separated sequence of backup models (e.g., `openai/gpt-4o-mini, anthropic/claude-haiku-4-5`) used in order as a seamless fallback when the primary model fails or burns through its quota;
- **Catalog Refresh (`models_dev_refresh`) and Quota Tracking (`quota_tracking`)**: Toggle both directly on the same page and click **Save Routing Policy** (takes effect immediately via hot reload).

### 3. Reasoning Effort and Per-Model-Family Clamping

- **6 Effort Levels**: `low` → `medium` → `high` → `xhigh` → `max` → `ultra`;
- **How to Change**: Use the Composer bar selector, the slash command `/effort <level>`, or the global shortcut `Cmd/Ctrl+Shift+R` to cycle levels;
- **Automatic Clamping Protection**: Before sending a request, the engine automatically clamps the level to the actual upper bound of the target model family—for example, certain `qwen` models cap at `high`, `deepseek` caps at `max`, and families supporting top-tier reasoning can go up to `ultra`—preventing API errors caused by unsupported effort values.

---

## 7.5 Context Window and Compaction Mechanism

- **Context Limit Sources**: Reads the per-model custom mapping in `[context_windows]` (or the context window configured in the model edit dialog) first; otherwise falls back to `[model].context_window` or the built-in model catalog table;
- **Auto Compact**: When conversation context usage reaches the threshold (default `85%`, i.e., `0.85`) and has not already compacted within the 30-second debounce window, earlier turns are automatically summarized to free space (inspect saved token counts per compaction via the Silicon Sandbox and compaction details in the Inspector);
- **Manual Compaction**: Run `/compact` at any time (optionally with a focus instruction, such as `/compact keep API protocol constraints and error stack trace`) or trigger **Compact Context** from the Command Palette.

---

## 7.6 Prompt Library and Active System Prompt Preview (`/prompt`)

Enter the slash command **`/prompt`** to open the full-screen **Prompt Library** view, or use the **two-level Prompts popover** at the bottom of the chat input bar:

- **Built-in System Preset Templates**: Click **Preview** to expand the full text, or click **Send** to dispatch it immediately as the current turn's request;
- **User / Project Custom Templates**: Automatically scans and loads **`~/.zhuye/prompts/*.md`** (global user-level) and **`<workspace>/.zhuye/prompts/*.md`** (project-level), grouped by source in the Composer's two-level selector;
- **Inspect "Active System Prompt"**: The top of the Prompts view expands to show the active model group, system prompt segment count (Sections Count), and a preview of each segment's actual content (first 400 characters per segment for verification). You can also inspect the active system prompt layers in **Settings → Advanced**.
