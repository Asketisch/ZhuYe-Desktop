# 08 · Plugins (Plugin v2), Skills, MCP, LSP, and Knowledge & Memory

<p align="center"><a href="08-extensions-and-knowledge.md">中文</a> · <b>English</b></p>

This chapter provides a detailed guide to ZhuYe's extensible ecosystem and knowledge enhancement system, covering the **Plugin v2 plugin system**, **Skills and `skills.sh`**, **user-defined commands**, **MCP servers**, **LSP diagnostics**, **persistent Memory and session notes**, **KMS local Wiki and `/dream`**, and **personalization (`AGENTS.md` / `persona.toml`)**.

---

## 8.1 Complete Guide to the Plugin System (Plugin v2)

ZhuYe natively integrates the upstream `zhuye-plugin` (Plugin v2) architecture, while the pure-Rust desktop host provides a **built-in gating & runtime plugin panel**, **external directory / WASM plugin mounting**, and **hot reload**.

### 1. Six Plugin Capability Slots

A standard plugin is a directory containing a `plugin.toml` manifest (also compatible with `.claude-plugin/plugin.json`) that can declare and mount any combination of the following 6 capability slots (if any single slot fails, it logs a warning and is skipped without blocking the other slots):

| Capability Slot | Manifest Field | Format & Purpose |
|---|---|---|
| **Slash Commands** | `commands` | `commands/*.md` prompt templates, automatically mounted as `/<plugin>:<cmd>` commands |
| **Sub-Agents** | `agents` | `agents/*.md` role definitions, automatically registering `call_<role>` dispatch tools |
| **Skills** | `skills` | `skills/<name>/SKILL.md`, loaded into context on demand via `load_skill` |
| **Hooks** | `hooks` | Event-driven `hooks.json` (invokes shell subprocesses or WASM components to intercept/inject behavior) |
| **MCP Servers** | `mcp_servers` | `.mcp.json`, automatically launches stdio / streamable-http tool servers (tagged as `plugin:*`) |
| **WASM Tools** | `wasm_tools` | `.wasm` binary tools implementing the `zhuye:plugin` WIT interface (supports `@0.1.0` and `@0.2.0` with user config support) |

### 2. Core Principle: Separation of "Install" and "Enable"

- **Install**: Copies the plugin into `~/.zhuye/plugins/cache/<marketplace>/<plugin>/<version>/` and registers the installation record in `~/.zhuye/plugins/installed_plugins.json` (supports scopes `local > project > user > managed`, where higher-priority scopes win when the same ID exists in multiple scopes; `project` semantics are not yet finalized in v0 so `user` is used by default; `managed` is locked by enterprise policy and cannot be uninstalled or disabled).
- **Enable**: The sole authoritative configuration controlling whether a plugin is mounted into the engine is **`[plugins].enabled_plugins`** (allowlist) and **`[plugins].disabled_plugins`** (denylist) in `~/.zhuye/config.toml`, using full IDs in the format `<manifest.name>@<marketplace>`.
- ⚠️ **Directory Name ≠ Plugin ID**: For local installations, the marketplace is fixed to `inline`, while the prefix comes from the **`name`** field inside `plugin.toml` rather than the folder name. For example, the directory `plugins/plugin-demo/` declares `name = "demo"` in its manifest, so its enable ID is **`demo@inline`**.

### 3. 9 Built-in Gating and In-Process Runtime Plugins

Open **Plugins** in the left sidebar (or **Settings → Plugins**). The top section, **Built-in Gating & Runtime Plugins**, lists all 9 built-in plugins deeply integrated with the desktop engine (supporting one-click toggles, status badges, and inline parameter configuration):

| Plugin Name | Default State | Type | Core Capabilities & Notes |
|---|---|---|---|
| `web-search` | **Enabled by default** | Tool gating | Mounts the `web_search` web search tool (requires `[web_search]` Brave API Key); disabling removes it completely from the registry rather than merely hiding it |
| `notebook` | **Enabled by default** | Tool gating | Mounts the `.ipynb` cell editing tool `notebook_edit`, paired with `read_before_edit` protection |
| `smart-switch` | **Enabled by default** | Gating background | Polls coding plan/balance APIs that declare `check_via` every **300 seconds**, proactively cools down credentials before exhaustion, auto-recovers after replenishment, and broadcasts group-drained signals |
| `model-routing` | **Enabled by default** | **In-process RuntimePlugin (hot reload)** | Enables `TierRouter` tiered routing, complexity `effort` mapping, `fallbacks` degradation, quota cooldown hooks, and 24-hour `models.dev` catalog refresh |
| `background-watch` | **Enabled by default** | **In-process RuntimePlugin (hot reload)** | Mounts zero-polling `background_wait` and termination `background_kill` tools, and automatically wakes the model to report when background tasks finish during idle turns (expand the config panel to set `auto_wake_on_finish`, `include_failed`, `default_wait_timeout_ms`, and `kill_tool_enabled`) |
| `tool-defer` | Disabled by default | Tool gating | Mounts `deferred_call` to announce large sets of MCP tools on demand and load full schemas right before execution (can also be toggled directly in **Settings → Behavior & Tools**) |
| `verify-hooks` | Disabled by default | Gating hook | Quickly enables the `verification` and `test_runner` verification hook pair via plugin gating |
| `lsp` | Disabled by default | Coarse-grained gating | Master switch for LSP language server integration (still requires `[lsp_servers]` rules in `config.toml` to launch servers) |
| `goal-queue` | Disabled by default | Gating (desktop note) | The desktop client already includes the native `Goals` view, `/goal`, and Composer `Queue/Steer` queuing; `MinimalAgent` does not currently register standalone `goal`/`queue` tools, so using `/goal` and `NavRoute::Goals` directly is recommended |

- **Expandable Parameter Configuration & Hot Reload**: For plugins that declare a `[user_config]` schema (such as `model-routing`, `background-watch`, and external/WASM `@0.2.0` plugins with `user_config`), click **Configure Parameters** on the right side of the card to edit settings in a visual form, then click **Save Config** to validate and write to `[plugins.config.<name>]`. In-process `RuntimePlugin` instances and disk-declared plugins **hot reload immediately**; toggling pure tool-gating plugins requires restarting the session to take effect.

### 4. 14 Official Upstream Repository Extension Plugins

The `zhuye-agent/plugins/` directory ships 14 ready-to-use repository extension plugins (including 5 manifest-only / built-in-aligned plugins and several feature plugins whose binaries must be compiled first):
- **`plugin-demo/`** (ID: `demo@inline`): Full-featured demo plugin showcasing all 6 capability slots at once;
- **`browser/`** (`browser@inline`): Agent browser automation MCP bridge (provides `navigate`, `snapshot`, `click`, `fill`, `screenshot`, `tabs`, etc.). Before use, run `bash zhuye-agent/scripts/build_browser_plugin.sh` in the repository to compile and mount the binary;
- **`computer-use/`** (`computer-use@inline`): Desktop screenshot capture and mouse/keyboard control (powered by `xcap` + `enigo`; requires building the binary with Cargo first; on macOS, grant Screen Recording and Accessibility permissions to the terminal/app in System Settings);
- **`git-tools/`** (`git-tools@inline`): Git workflow tools and automatic Stop checkpoint snapshots (requires compilation first);
- **`shell/`** (`shell@inline`): Persistent background shell session pool suited for long-lived REPLs or Dev Servers with incremental stdin/stdout reading (requires compilation first);
- **`kms/`** (`kms@inline`): Standalone plugin edition of the KMS CLI capability core (requires compilation first; the desktop app already integrates the equivalent panel under **Settings → Knowledge Base**);
- The remaining directories—`background-watch/`, `goal-queue/`, `lsp/`, `model-routing/`, `notebook/`, `smart-switch/`, `verify-hooks/`, and `web-search/`—correspond one-to-one with the built-in desktop gating plugins.

### 5. Installing Local and Marketplace Plugins in the Extensions Center

In **Plugins (`NavRoute::Marketplace`) → Plugins Tab**:
- **Install Local Plugin**: Click **Install Local Plugin…** in the top-right corner and select a directory containing `plugin.toml` (for example, a built `zhuye-agent/plugins/browser`). The client installs it as `<name>@inline` and displays it under **Installed Plugins** below; flip the enable toggle on the right to activate it (ensure `plugin.toml` inside the directory is valid; click **Rescan** if it does not appear immediately).
- **Install from Repository**: Enter `owner/repo` or a full GitHub repository URL in the input box and click **Install from Repository** to automatically fetch and install it;
- **Browse the Marketplaces Tab**: View available plugins from marketplaces registered in `~/.zhuye/plugins/marketplaces.json` and install them with one click.

> ⚠️ **Two Important Usage Notes**:
> 1. The desktop GUI **Marketplaces** tab currently only displays and installs from already registered marketplaces and does not yet include a graphical "Add Marketplace Source" form. To register a third-party GitHub or local directory marketplace, run `zhuye plugin marketplace add <name> --from github --repo owner/repo` from the CLI first (then click **Rescan** in the GUI to refresh the list).
> 2. **Be extremely cautious when using `directory`-type marketplaces on important source folders and removing them**: `zhuye plugin marketplace add --from directory` registers the source directory directly as `install_location`, and subsequently running `zhuye plugin marketplace remove` recursively deletes files at that path (`remove_dir_all`). Always verify `install_location` with `zhuye plugin marketplace ls` first.

### 6. CLI `zhuye plugin` / `marketplace` Quick Reference

For batch scripted operations or offline packaging, the upstream `zhuye` CLI shares the exact same `~/.zhuye/plugins/` state:

```bash
zhuye plugin install zhuye-agent/plugins/plugin-demo   # Install local plugin; ID is demo@inline
zhuye plugin enable demo@inline                        # Write to [plugins].enabled_plugins
zhuye plugin list                                      # List installed plugins and enabled status
zhuye plugin info demo@inline                          # Inspect scope and install path
zhuye plugin show demo@inline                          # Print raw plugin.toml
zhuye plugin disable demo@inline                       # Disable only (writes to disabled_plugins)
zhuye plugin uninstall demo@inline --yes               # Completely uninstall from cache and registry
zhuye plugin marketplace add my-mkt --from github --repo me/zhuye-plugins
zhuye plugin marketplace ls
zhuye plugin marketplace refresh
```

---

## 8.2 Skills System and `skills.sh` Marketplace

Manage and install Skills in **Plugins → Skills** or **Settings → Skills**:

### Skill Discovery Locations and How It Works

- Scanned directories: **`~/.zhuye/skills/<name>/SKILL.md`**, workspace **`<workspace>/.agents/skills/<name>/SKILL.md`** (universal directory), as well as built-in and plugin-mounted Skills;
- **Built-in Skills Pack Toggle**: Enable `[active].bundled_skills` with one click in **Settings → Behavior & Tools** (disabled by default; when enabled, injects 15 built-in coding-oriented Skills);
- **Lightweight Metadata + On-Demand Loading**: Only the name and short description are shown to the model on each turn, with support for **trigger keywords** and **path-based auto-activation (`when_paths`)**. When needed, the model reads the full guide on demand via `load_skill` (you can also click **Load / Unload** manually in the UI for debugging).

### Installing from the `skills.sh` Marketplace and GitHub

- **Keyword Search on `skills.sh`**: Type a keyword (such as `react`, `pdf`, `find-skills`, or `tauri`) into the top search bar and press Enter to search 2,000+ community Skills and install them into `~/.zhuye/skills/` with one click (copies the full directory including scripts and reference materials, taking effect immediately without restart);
- **Direct Installation from a GitHub Repository**: If a repository root contains `SKILL.md`, enter `owner/repo` to install directly.

---

## 8.3 User-Defined Commands (Slash Commands)

Place any `.md` prompt file (e.g., `review.md`) in **`~/.zhuye/commands/*.md`** (global) or **`<workspace>/.zhuye/commands/*.md`** (project-level):
- Typing **`/`** in the Composer automatically displays them at the end of the completion list (under the **User Commands** category);
- Selecting and sending one dispatches the template body directly as the current turn's command to the Agent (supports unified search alongside built-in and plugin commands).

---

## 8.4 MCP (Model Context Protocol) Server Management

Open via **`Cmd/Ctrl+K` → MCP** or **Settings → MCP Servers**, which contains three sub-tabs:

1. **Configured Servers**:
   - View all MCP instances configured under `[mcp_servers]` in `config.toml` as well as those auto-mounted by plugins (prefixed with `plugin:`);
   - Displays transport protocol (`stdio` or `http`), command line / URL details, and runtime status (`running` / `stopped`);
   - Click **+ Add** to choose `stdio` (command + arguments) or `http` (URL) to quickly append and save a server; non-plugin servers can be deleted directly.
2. **Offline Curated Catalog**:
   - Built-in directory of popular MCP servers with setup notes and an **Install** button to write the configuration in one click.
3. **Resources & Prompts**:
   - Live enumeration of available Resources (including URIs) and Prompts primitives exposed by currently active MCP servers.

> 💡 **MCP Tool Lean Optimization**: If you connect many MCP servers simultaneously (dozens of tools causing bloated first-turn prompts), enable **`tool-defer` (on-demand lazy loading of MCP tool schemas)** in **Settings → Behavior & Tools** to reduce routine context overhead.

---

## 8.5 LSP Language Server Diagnostics Integration

ZhuYe supports plugging your project's existing LSP language servers (such as `rust-analyzer` or `typescript-language-server`) directly into code review and the file editor:
1. Configure `[lsp_servers]` in `~/.zhuye/config.toml` (specifying language/extensions and launch command);
2. Ensure the built-in **`lsp`** plugin is enabled (disabled by default);
3. When opening the **full-screen Files workbench (`⌘K` → Files)**, the top bar and right diagnostics pane automatically show a per-extension LSP diagnostics toggle (persisted as `lsp_enabled` in `gpui-prefs.json`). Once enabled, line-level errors and warnings appear in real time at the bottom of the file view.

---

## 8.6 Persistent Memory and Read-Only Session Notes

Open via **`Cmd/Ctrl+K` → Open Memory** or **Settings → Memory**:

- **Dual-Scope Memory Editor**: View and edit both **project-level memory (`<workspace>/.zhuye/MEMORY.md`)** and **user-level memory (`~/.zhuye/MEMORY.md`)** directly (the model also reads and writes `## <key>` entries automatically via the built-in `memory` tool);
- **Storage Backend**: Uses Markdown + BM25 section retrieval by default. If the environment variable **`ZHUYE_MEMORY_BACKEND=sqlite`** is set before launch, the engine automatically enables `memory.db` (SQLite + FTS5 full-text search with Chinese tokenization, plus automatic migration of existing Markdown);
- **Read-Only Session Notes**: Structured session-linked session notes stored under `~/.zhuye/notes/` can be browsed in the same interface.

---

## 8.7 KMS Local Multi-Wiki Knowledge Base and `/dream` Insight Synthesis

In **Settings → Knowledge Base (KMS)**, you can build an offline Markdown local Wiki for personal or team knowledge:

1. **Multi-Wiki Isolation**: Enter a new Wiki name and click create (unneeded Wikis can be deleted anytime); switch between Wikis using the top tab bar (displays page counts);
2. **Full-Text Search**: The top search box performs instant search across all Wiki page bodies, displaying matching `wiki/page` badges and first-line context snippets;
3. **Page Management (Create / Edit / Delete)**: After selecting a Wiki, click an existing page to load its body, or enter a new page name and Markdown body at the bottom and click **Save**;
4. **`/dream` Insight Synthesis**: Enter multiple scattered notes or session insights separated by semicolons `;` in the bottom input box and run **`/dream`**. The engine synthesizes them into a structured knowledge page, saves it to the selected Wiki, and shows a confirmation toast.

---

## 8.8 Personalization (`AGENTS.md` / Persona / Preference Learning)

Open **Settings → Personalization**:
- **Persona / Preference Injection Master Toggle**: Controls whether personalization settings are injected when starting a conversation (corresponds to `[active].persona` in `config.toml`, enabled by default);
- **Global User Custom Instructions (`~/.zhuye/AGENTS.md`)**: Edit in the multi-line text box and click Save (displays live byte count). This file is merged with each project root's `AGENTS.md` and injected into the model context;
  - If a project's `AGENTS.md` is very large, you can optionally set `"agents_md_max_bytes"` in `~/.zhuye/desktop.json` to cap truncation size (untruncated and injected in full by default);
- **Persona Profile `persona.toml`**: Define `name`, `voice`, `principles`, and `soul` fields in `~/.zhuye/persona.toml` or `<workspace>/.zhuye/persona.toml` to generate a `## Persona` section in the system prompt (workspace overrides global);
- **Automatic Preference Learning**: Habits learned by the model via the built-in `preference` tool are initially saved in `pending` status inside `~/.zhuye/preferences.json`, and are only injected into the system prompt after you confirm them via CLI with `zhuye preference accept <key>`.
