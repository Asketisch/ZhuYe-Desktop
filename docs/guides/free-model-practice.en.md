# Free & Local Model Practice Guide (Desktop)

<p align="center">
  <a href="free-model-practice.md">中文</a> · <b>English</b>
</p>

Run the full ZhuYe Desktop agent pipeline using **free model pools** or a **local Ollama instance** — no paid API key required.

> For upstream CLI live testing notes, see [`zhuye-agent/tests/live/README.md`](../../zhuye-agent/tests/live/README.md). This guide covers desktop test layers, `[[model_group]]` configuration templates, and the headless bridge runner.

---

## 1. Why Live / Gateway Testing Exists

Each desktop test layer (see [tests/AGENTS.md](../../tests/AGENTS.md)) covers a distinct boundary:

| Layer / Suite | Host / UI | Model backend | Purpose |
|---|---|---|---|
| **L2** (`tests/frontend/`) | Headless GPUI (`HostRuntime::boot_for_test`) | None (no network) | Verifies GPUI UI interactions, 76-variant reducer parity, routes, and frame budgets |
| **L3** (`tests/backend/`) | Real `desktop-host` + `gpui` | Local mock / `wiremock` | Verifies host services, concurrency, persistence, and capability coverage |
| **`e2e-gateway`** (`tests/e2e_gateway/`) | Headless `desktop_ipc_bridge` (real host + `AgentThread`) | Upstream `ScriptedGateway` (offline deterministic HTTP/SSE) | Runs all 12 groups / 36 E2E scenarios in CI with zero tokens |
| **L6** (`tests/live/`) | Headless `desktop_ipc_bridge` / native window | **Real free pool or local model** | Verifies real SSE chunks, reasoning fields, 429 handling, and real tool calling |

Fake gateways cannot catch real provider SSE quirks, rate-limit behavior, or tool-calling reliability. L6 stays skipped by default (`ZHUYE_LIVE=1` required) so shared free-tier quotas never destabilize CI.

---

## 2. Three Practical Lanes

| Lane | Endpoint / Access | Credentials | Prerequisites |
|---|---|---|---|
| **Kilo Free Pool** (keyless) | `https://api.kilo.ai/api/gateway` | Keyless (empty string) | Internet access |
| **Local compatible gateway** | `http://127.0.0.1:18900` | Per gateway settings | Local gateway running |
| **Local Ollama** (unlimited, offline) | `http://127.0.0.1:11434` | None | Ollama installed with a tool-capable model (e.g. `qwen2.5:7b`) |

> ⚠️ Anonymous free pools enforce global quotas (`429 PROMOTION_MODEL_LIMIT_REACHED`) and regional restrictions (`403`); L6 marks those environmental errors as `SKIP` rather than `FAIL`. Use local Ollama when you want unlimited, repeatable full-matrix runs.

---

## 3. Configuration Templates (`[[model_group]]`)

ZhuYe Desktop uses `[[model_group]]` as the unified model access layer. Always configure `[active].group` and `[[model_group]]` (legacy `[active].provider` and top-level `[openai]` sections auto-migrate on read and should not be used in new configs).

### 3.1 Keyless Free Pool (Kilo)

> **Important**: for keyless pools, declare a `[[model_group.credentials]]` entry with `api_key = ""` (`OpenAIClient` omits the `Authorization` header when the key is empty).

```toml
# ~/.zhuye/config.toml (or $ZHUYE_HOME/config.toml)
[hooks]
enabled = []

[active]
group = "kilo-free"

[[model_group]]
id = "kilo-free"
label = "Kilo Free"
endpoint = "openai"
base_url = "https://api.kilo.ai/api/gateway"
model = "free"                       # Picks a free model from the catalog at runtime
timeout_secs = 300                   # Connect + read-idle dual timeout

[[model_group.credentials]]
label = "kilo-anon"
api_key = ""
base_url = "https://api.kilo.ai/api/gateway"

[model_discovery]
enabled = true                       # Setting false causes model = "free" to fail fast
timeout_secs = 30
```

### 3.2 Local Ollama (Offline, Unlimited)

Ollama uses the native `/api/chat` wire format (`endpoint = "ollama"`) and requires an explicit model ID rather than `"free"`:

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

### 3.3 Dynamic Free-Model Resolution

When `model = "free"`, `zhuye_llm::FreeModelRules` picks a real model ID from the endpoint catalog using provider `isFree` flags, `[model_discovery].always_free`, and `free_id_patterns`, optionally excluding terms-sensitive entries when `[model_discovery].tos_avoid = true`.

---

## 4. Running the Suites

### 4.1 Offline Deterministic Gateway (Zero Tokens, CI Gate)

Drives the real `desktop-host` services and `AgentThread` via `crates/desktop-host/examples/desktop_ipc_bridge/` against `ScriptedGateway` across all 12 groups / 36 scenarios:

```bash
bash tests/run_all.sh e2e-gateway
# Equivalent:
bash tests/e2e_gateway/run.sh

# Filter specific scenarios:
ZHUYE_E2E_GATEWAY=1 ZHUYE_E2E_SCENARIOS="plan_dev_commit background_session_switch" bash tests/live/desktop_e2e.sh
```

### 4.2 Headless Live Model Suite (L6)

```bash
# Uses tests/live/desktop_e2e.toml (copy from tests/live/desktop_e2e.example.toml)
ZHUYE_LIVE=1 bash tests/run_all.sh live

# Or run against local Ollama:
ollama pull qwen2.5:7b
ZHUYE_LIVE=1 \
ZHUYE_LIVE_PROVIDER=ollama \
ZHUYE_LIVE_BASE_URL=http://127.0.0.1:11434 \
ZHUYE_LIVE_MODELS=qwen2.5:7b \
bash tests/run_all.sh live
```

### 4.3 Live Window Smoke Run

```bash
ZHUYE_LIVE=1 bash tests/live/window_e2e.sh
```

### Common Environment Variables

| Variable | Default | Purpose |
|---|---|---|
| `ZHUYE_LIVE` | empty | Must be `1` for L6 to send real model requests |
| `ZHUYE_E2E_GATEWAY` | `0` | Set `1` to use the local deterministic `ScriptedGateway` |
| `ZHUYE_E2E_TOML` | auto-detected | Explicit path to scenario TOML config |
| `ZHUYE_E2E_SCENARIOS` | empty | Space/comma-separated scenario filter |
| `ZHUYE_LIVE_PROVIDER` / `BASE_URL` / `API_KEY` / `MODELS` | per config | Override endpoint, key, and model list |
| `ZHUYE_LIVE_RETRIES` / `ZHUYE_LIVE_RETRY_DELAY` | `0` / `65` | Retry count & delay on 429 (must exceed the 60 s credential cooldown) |

---

## 5. Configuring Free Pools in the GPUI App

Open **Settings → Model Groups** (or the **Models** view):

1. Create or edit an `endpoint = "openai"` model group (e.g., `kilo-free`), set `base_url` to `https://api.kilo.ai/api/gateway`, and add a credential entry with an empty `api_key`.
2. Set `model = "free"` (with `[model_discovery].enabled = true`), or fetch models from the endpoint — `services::models::list_provider_models` explicitly permits empty keys for `openai`-compatible endpoints and tags `free` and `tos_sensitive` models.
3. Optionally enable `[model_discovery].tos_avoid` in **Settings → Agent Behavior**.

---

## 6. Troubleshooting

| Symptom | Cause | Fix |
|---|---|---|
| No credentials registered for group | Top-level `api_key` empty with no `[[model_group.credentials]]` entry | Add a `[[model_group.credentials]]` entry with `api_key = ""` |
| `model = "free"` fails to resolve | Catalog unreachable, `enabled = false`, or filtered out by `tos_avoid` | Check status bar `degraded_reason`, `base_url`, and `[model_discovery]` |
| `RATE_LIMITED` / `ALL_CREDENTIALS_EXHAUSTED` | Free pool hit global rate limit and entered 60 s cooldown | Wait past cooldown, use an authenticated account, or switch to Ollama |
| `AUTH_FAILED` | Selected model is not actually free | Check `isFree` metadata on the fetched model list or supply a valid API key |
| Missing reasoning deltas | Provider uses a non-standard JSON field | Engine parses `reasoning_content` and `reasoning`; verify gateway payload |
