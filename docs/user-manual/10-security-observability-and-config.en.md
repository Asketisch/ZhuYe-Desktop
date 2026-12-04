# 10 · Security Sandbox, Observability, Configuration Reference & Troubleshooting

<p align="center"><a href="10-security-observability-and-config.md">中文</a> · <b>English</b></p>

This chapter systematically covers ZhuYe's four-layer security protection system (approval policy, persisted rules, the OS-level sandbox, and guards/redaction), the 15 Hooks lifecycle events, the Usage and Traces full-chain observability center, the Remote remote-access state description, a complete `config.toml` section reference together with the environment variable table, and a common troubleshooting checklist.

---

## 10.1 Permission Approval Policy and Work Mode

To balance development efficiency against the risk of accidental deletion, ZhuYe distinguishes between the **session-level approval policy (`ApprovalPolicy`)** and the **work mode (Working Mode)**:

### 1. Three Approval Policy Levels (Written to `gpui-prefs.json`, Remembered per Session)

Switchable in the Composer permission selector:
- **`Ask` (ask every time)**: All write operations, shell commands, and external extension calls trigger an approval dialog (suited for highly sensitive production repositories);
- **`Auto` (smart default)**: Common read-only and safe ordinary development flows pass automatically; dangerous shell commands, out-of-bounds writes, and high-risk or external tools trigger approval;
- **`FullAccess` (full access / no confirmation)**: Allows the vast majority of routine execution actions. When switching to `FullAccess`, the desktop app force-pops a **secondary security confirmation modal (`FullAccessDialog`)** to prevent accidental activation.

> 💡 **Mandatory security floor for external tools**: For any tool coming from an MCP server, external plugin, or runtime, the engine kernel always force-applies the minimum gate `Prompt`; tool declarations are not allowed to lower the host program's minimum approval floor to `Auto` on their own.

### 2. Three Work Modes (`/mode <auto|prompt|plan>`)

- **`auto`**: The normal interactive execution mode; routine security permissions are decided automatically according to policy;
- **`prompt`**: A strict manual-confirmation leaning; more sensitive execution actions pause for a prompt before running;
- **`plan`**: The **read-only planning mode** (all tools that modify files, write to disk, or execute side-effect commands are forbidden; only source-code search and `PlanWrite` for drafting plans are allowed).

---

## 10.2 Persisted Permission Rules, Injection Guard, Output Redaction, and Security Audit

Open **`Cmd/Ctrl+K` → Permissions** (or under Settings → Behavior & Tools):

### 1. Adding, Removing, and Viewing Permission Rules (`permissions.toml`)

- Rules are merged and displayed across three source scopes: **`config` (from `config.toml` `[[permissions.rule]]`, highest priority)**, **`project` (`<workspace>/.zhuye/permissions.toml`)**, and **`user` (`~/.zhuye/permissions.toml`, the default write target of the desktop GUI)**;
- Fill in the form at the top:
  - **Action**: `allow` / `ask` / `deny`;
  - **Tool name**: e.g. `Bash`, `read`, `edit`, `mcp__...`;
  - **Match pattern**: For Bash, enter command wildcards such as `git *` or `cargo test *`; for other tools, enter a glob for the tool's arguments. Clicking add persists it to disk and takes effect immediately.

### 2. Prompt Guard (Injection Protection) and Output Redaction (Sanitize)

Both can be toggled in Settings → Behavior & Tools, with interception counters viewable in the permissions view:
- **Prompt Guard (enabled by default)**: Detects in real time malicious prompt-injection fragments in tool return text and externally fetched web pages, and shows statistics for **blocked tool definitions** and **blocked outputs**; works with `[provenance].mode` (`observe` / `enforce` / `off`) to trace contaminated external sources;
- **Output redaction (Output Sanitize)**: When enabled, potentially sensitive secret/token strings in conversations and logs are automatically masked for protection.

### 3. Dependency Security Scan (Security Audit)

The audit card at the bottom of the permissions view supports one-click dependency security scans (e.g. vulnerability scans based on the project manifest or `cargo audit`); when finished, a summary report is echoed below.

---

## 10.3 OS-Level Sandbox (macOS Seatbelt / Linux Landlock)

In **`NavRoute::Sandbox`** (and via the quick toggle at the top of Settings → Behavior & Tools):

- **Kernel-level file isolation**: All `bash` tool commands run inside the system-level sandbox by default (macOS uses the **Seatbelt** sandbox profile, Linux uses the **Landlock** kernel security module); all file-path tool arguments go through `resolve_sandbox_dir` validation, and escaping the workspace is strictly forbidden (raising `PathEscape`);
- **Visual status diagnostics**:
  - Shows the currently detected sandbox backend name, execution status (**Enforced** vs **Passthrough**), outbound network status (**network allowed** vs **Local Only**), and the list of protected paths;
  - If an environment variable override flag is detected (e.g. `ZHUYE_SANDBOX`), it is clearly marked with a yellow warning badge;
- **Two live toggle buttons**:
  - **Enable / disable the system sandbox (`os_level`)**: Writes `[sandbox].os_level` in `config.toml`;
  - **Allow / restrict sandbox network access (`allow_network`)**: Controls whether code tests or scripts running inside the sandbox can reach the external network; writes `[sandbox].allow_network`.

---

## 10.4 Hooks Lifecycle Events and Management (`Settings → Hooks`)

Open **Settings → Hooks (`NavRoute::Hooks`)** to enable or disable each Hook registered in the configuration and plugins, and to expand the built-in **reference table of the 15 kernel Hook events** (for troubleshooting or writing `hooks.json`):

| Event | Trigger Timing | Allowed Decision Actions |
|---|---|---|
| `pre_tool_use` | Intercepts before a tool executes; can allow, block, or rewrite arguments | `allow` / `block` / `inject_message` |
| `post_tool_use` | Notifies or injects supplementary context after a tool executes successfully | `allow` / `block` / `inject_message` |
| `post_tool_use_failure` | Audit notification after a tool execution fails | `allow` |
| `stop` | Validation before the turn is about to shut down and end (e.g. if automated tests fail, it can be sent back with a request to continue) | `allow` / `block` / `inject_message` |
| `session_start` | Fires after a session starts or is rebuilt | `allow` |
| `user_prompt_submit` | Intercepts user-submitted input before it enters the execution queue | `allow` / `block` / `inject_message` |
| `pre_compact` | Before context compaction is triggered | `allow` / `block` / `inject_message` |
| `post_compact` | After context compaction completes (informational notification) | `allow` |
| `session_end` | Notification when a session ends and closes | `allow` |
| `task_created` | Notification after an orchestration task is created | `allow` |
| `task_completed` | Fires after an orchestration task is marked complete | `allow` |
| `task_updated` | Fires after other fields of an orchestration task change | `allow` |
| `before_model_call` | Fires before a model call is initiated; supports routing to switch model / change `effort`, or rejection | `allow` / `block` / `inject_message` / `switch_model` |
| `on_model_pool_exhausted` | Fires when the model credential pool is fully exhausted / cooling down, triggering a cross-group fallback switch | `allow` / `switch_model` |
| `after_model_call` | Fires after a single model streaming request succeeds, for quota accounting or proactive cooldown | `allow` / `cooldown_credential` |

---

## 10.5 Usage Statistics and the Traces Observability Center

### 1. Usage and Cost Analysis (`⌘K` → Usage / Settings → Usage Statistics)

- **Summary metric cards**: Input tokens, output tokens, cache hit rate, tokens saved in total by compaction, memory reads/writes (Reads / Writes), and estimated cost (USD);
- **91-day activity heatmap**: A per-day activity intensity matrix similar to code hosting platforms;
- **Per-model usage breakdown**: Lists the top-ranked models by call count, cumulative tokens, and cost-share progress bars;
- **Current live session & pricing reference table**: The same page provides instant statistics for the current session and a pricing conversion reference for mainstream models.

### 2. Traces Full-Chain Observability Center (`NavRoute::Trace`)

Contains 4 professional observability tabs:
1. **Calls (LLM request details)**: Lists the last 30 sessions; select any session to view its full LLM call timeline, durations, models used, token details, and stop reasons;
2. **Spans (span timing tree)**: Reads the last 7 days of logs and reconstructs, day by day, a structured timing tree for each tool execution, model streaming output, and Hook;
3. **Activity (real-time activity stream)**: View the host's internal high-frequency behaviors and telemetry activity event streams;
4. **Media (media workbench)**: Automatically scans and previews the image media assets associated with the project / data directories.

---

## 10.6 Remote Access Panel

The desktop app keeps the **`NavRoute::Remote`** view for compatibility with mobile and remote development (containing 4 management cards):
1. **iOS devices / remote Daemon**: Configure the shared endpoint host, port (default `4732`), and shared authentication token;
2. **Tailscale network and status server**: Probes the local machine's Tailscale online status and IPv4/DNS, and generates command hints for exposing the desktop Daemon's JSON-RPC;
3. **SSH remote hosts and remote sessions**: Register frequently used SSH servers (alias, IP, default port `22`, username, remote working directory) and bind/unbind remote sessions;
4. **Read-only HTTP `/status` server**: View the port listening status and probe it.

> Note: The Remote view is currently kept as a low-level compatibility entry point of the desktop app; some features and automation entry points are still evolving with upstream planning (see `docs/plans/ssh-remote.md` in the repository), and it is not included in the default sidebar entries for ordinary users.

---

## 10.7 `config.toml` Section Reference and Environment Variables

Changes to `~/.zhuye/config.toml` support hot reload (Settings → Advanced includes a built-in raw TOML editor with syntax highlighting; on submission, `ZhuyeConfig::load_from_str` performs strict validation server-side, so an erroneous config cannot be written). Legacy v1 config files are automatically and idempotently migrated to `config_version = 2` (`[[model_group]]` and `[subagent_models]`) at load time.

### `config.toml` Core Sections Overview

| Section | Description |
|---|---|
| `[active]` | `group` (active model group ID), `persona` (whether to inject personalization, on by default), `bundled_skills` (switch for the 15 built-in skills, off by default), `tools` / `disallowed_tools` (global tool allow/block lists) |
| `[[model_group]]` | Model connection array (`id` / `label` / `endpoint` / `base_url` / `api_key` / `model` / `temperature` / `max_tokens` / `timeout_secs` / `[[model_group.credentials]]` multiple credentials and quotas) |
| `[model]` & `[context_windows]` | Default `context_window` and `reasoning_effort` (`low`..`ultra`); `[context_windows]` overrides the context length per model name |
| `[model_discovery]` | Discovery rule configuration for the free model list via `model = "free"` |
| `[routing]` & `[routing.main]` | `max_attempts` (default `10`), the `fallbacks` cross-group downgrade list, and target models for the 6 complexity tiers |
| `[plugins]` & `[plugins.config.<name>]` | The authoritative `enabled_plugins` / `disabled_plugins` lists and each plugin's `user_config` parameters |
| `[sandbox]` | `os_level` (Seatbelt/Landlock switch, enabled by default), `allow_network` (whether network access is allowed) |
| `[[permissions.rule]]` | Tool permission allow/block/ask rules shipped with the main config (`tool` / `action` / `shell_pattern`) |
| `[prompt_guard]` / `[sanitize]` / `[provenance]` | Prompt injection protection, output redaction, and source-contamination tracing policies (`observe` / `enforce` / `off`) |
| `[compact]` / `[dynamic_context]` / `[cache_warming]` | Auto-compaction parameters, the dynamic tail status toggle (off by default), and proactive Prompt Cache TTL warming (off by default; since it incurs cost on its own, it must be enabled explicitly) |
| `[tool_results]` / `[tool_journal]` / `[turn_scheduling]` | Tool output inline limit (spills to disk with a read path by default), strict tool journal (`strict = true`), and serial turn scheduling (`serial = true`) |
| `[token_budget]` / `[task_budget]` | Token usage reminder budgets; `total_tokens` / `deadline_seconds` / `subagent_dispatches` / `final_answer_tokens` limits shared across each task tree and its subagents |
| `[mcp_servers]` / `[lsp_servers]` | MCP server definitions (stdio/http/OAuth) and LSP language server commands |
| `[hooks]` / `[goal]` / `[web_search]` | Hook enable/disable, Goal default parameters, the Brave Search API key, etc. |

### Common Environment Variables Overview

| Environment Variable | Purpose |
|---|---|
| `ZHUYE_HOME` | Overrides the default data directory `~/.zhuye/`, relocating configs, sessions, memory, plugins, and more as a whole to the specified location |
| `ZHUYE_MODEL` | Force-overrides the model spec before running; set to `mock` or `mock/...` for offline, zero-network debugging |
| `ZHUYE_PROVIDER` | Force-overrides the active model group ID before running |
| `OPENAI_API_KEY` / `ANTHROPIC_API_KEY` | Credential fallback only for groups with the ID `openai` / `anthropic` (other custom groups do not read env) |
| `OLLAMA_HOST` / `OLLAMA_API_KEY` | Service address and key fallback only for groups with the ID `ollama` |
| `GEMINI_API_KEY` / `GOOGLE_API_KEY` | Key fallback only for groups with the ID `google` (the former takes precedence) |
| `ZHUYE_MEMORY_BACKEND` | Memory storage backend: `markdown` by default; set to `sqlite` to enable `memory.db` (FTS5 Chinese full-text search) |
| `ZHUYE_MODELS_DEV_REFRESH` | Switch for the 24-hour background refresh of the `models.dev` community catalog; set to `0` to fully disable network refresh |
| `ZHUYE_UPDATE_URL` | The target Release JSON API address requested by the custom update checker |
| `ZHUYE_SANDBOX` | Sandbox override flag (used by internal/test sandbox scheduling; the GUI sandbox page shows a hint badge when it is detected) |
| `RUST_LOG` | Diagnostic log filter level (e.g. `warn,zhuye=info` or `debug`) |

---

## 10.8 Frequently Asked Questions (FAQ)

1. **macOS reports "damaged" or "developer cannot be verified" when double-clicking the `.app`**
   - Cause: The un-notarized ad-hoc signature is quarantined by macOS Gatekeeper.
   - Fix: Run `xattr -cr ~/Applications/ZhuYe.app` in a terminal and then open it (see [Chapter 01](01-install-and-launch.en.md)).

2. **Sending the first message reports that no model is configured or authentication failed**
   - Confirm that a valid model group has been selected/configured in Settings → Model Settings, that the API format is correct (e.g. OpenAI Chat / Anthropic / Google / Ollama) along with a valid `API Key`, and use the test icon on the right of the list to verify connectivity; without a key, you can configure a free gateway group and set `model = "free"`.

3. **A third-party plugin is installed, but its commands/tools cannot be found in the conversation?**
   - Check three things: 1) "Installed" does not mean "enabled" — confirm that `[plugins].enabled_plugins` in `~/.zhuye/config.toml` contains the exact `<manifest.name>@inline` (note: use the `name` from the manifest, not the folder name); 2) If the plugin contains native components (e.g. `browser` / `computer-use` / `shell` / `git-tools`), check whether the Cargo binaries have already been built in the corresponding directories; 3) For purely tool-gating plugins, toggling the switch requires creating a new session or restarting the session to take effect.

4. **The right-side browser panel can display web pages, but when asking the agent to click pages automatically it says there are no browser tools?**
   - The desktop's controlled browser display (`browser_backend`) works out of the box, but exposing the control tools to the agent requires enabling the `browser@inline` plugin: first run `bash zhuye-agent/scripts/build_browser_plugin.sh` to build the binaries, then mount and enable `zhuye-agent/plugins/browser` via Plugins → Install Local Plugin.

5. **Why are requests to modify files inside Side-Channel tasks rejected?**
   - By design, side channels do not write to the rollout session log; when `[tool_journal].strict = true` is enabled in the config, the kernel requires non-read-only tools to persist their audit log successfully first, so write operations inside a side channel are rejected. Use read-only analysis tasks in side channels, or turn off the `strict` tool journal requirement.

6. **The window disappears after pressing `Cmd+W` — how do I get back to the running session?**
   - On macOS, `Cmd+W` by default hides the app to the tray and keeps background tasks alive. Press the global hotkey **`Cmd+Shift+Space`** or click the macOS top system tray icon to bring it back within a second; all conversations and background processes remain intact.

7. **After manually editing `config.toml`, which changes take effect immediately and which require reopening the session?**
   - Model groups, smart routing `model-routing`, `background-watch`, externally mounted plugins, `[cache_warming]`, and persisted permission rules support **hot reload**; purely tool-gating switches (e.g. `web-search` / `notebook` / `tool-defer` / `lsp` / `verify-hooks`) and some settings that are only read when a session is created (e.g. `[turn_scheduling]`) require opening a new session or restarting the app after changes.
