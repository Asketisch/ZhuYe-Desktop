# ZhuYe Desktop — Complete User Manual

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

> Applies to the **ZhuYe pure Rust native desktop client** (current version `0.0.8`), built on `zhuye-gpui` (`gpui-kit` / `gpui-fast` native Metal / Vulkan / DX12 GPU rendering), the `zhuye-desktop-host` pure Rust host runtime, and the `zhuye-agent` core engine.
>
> **Architecture note**: the legacy documents at the repository root — [docs/user-guide.md](../user-guide.md) and [docs/gui/USER_GUIDE.md](../gui/USER_GUIDE.md) — correspond to the archived previous-generation WebView snapshot (now preserved under `archive/tauri/`). **This directory, `docs/user-manual/`, strictly targets the current pure Rust GPUI native application; every UI label, shortcut, route entry, configuration key, and capability boundary documented here has been verified against the source code.**

---

## Document Navigation Map

| Chapter | Topic | Core Content |
|---|---|---|
| [01 · Installation, Build & Directory Structure](01-install-and-launch.en.md) | Getting started | System requirements, source packaging & installation via `scripts/build.sh` / `install.sh`, macOS Gatekeeper handling, launch arguments, a full breakdown of the `$ZHUYE_HOME` / `~/.zhuye` and project-level `.zhuye/` directories, update checks and cleanup |
| [02 · Interface Layout, Shortcuts & Navigation System](02-interface-and-navigation.en.md) | Workbench overview | The four-zone main interface shell (title bar / left sidebar / main area / right Dock / bottom terminal / status bar), the global inbox, theme appearance (dark/light, monochrome vs. semantic, density, split Diff), Chinese-English bilingual UI with menu sync, the macOS tray and `Cmd+Shift+Space` hotkey, the 25-item `Cmd/Ctrl+K` command palette, and a complete index of 18 view routes and 15 settings sections |
| [03 · Workspaces, Git Worktree & Session Management](03-workspaces-and-sessions.en.md) | Projects & context | Adding/removing/aliasing and pinning workspaces, unassigned mode, the `$HOME` root-directory hint, additional directories, Git Worktree isolated-branch conversations and merging, sidebar time buckets and search, pin/Fork/export as Markdown/delete, read-only subagent viewing, the external session import wizard, and background multi-session keep-alive switching |
| [04 · Chat Interaction, Markdown Rendering & Composer Input Area](04-chat-and-composer.en.md) | Everyday high-frequency use | The Hero home page and starter cards, Chat / Trajectory dual views, streaming Markdown + Tree-sitter code copy + Mermaid diagrams + LaTeX + Lightbox, Thinking and tool grouping, per-turn change cards (TurnChanges), Turn rewind/regenerate/Fork, the input lock and Queue/Steer queues, the `+` menu, `@` file and Git references, `!` inline Shell, all `/` slash commands, image/file paste and drag-and-drop |
| [05 · Approvals, Questions, Plan Mode & Floating Capsules](05-approvals-plans-and-questions.en.md) | Human-agent collaboration | Permission approval banners and cards, MCP Elicitation dynamic confirmation, `ask_user` / `ask_user_question` multi-question interaction and secret masking, the full Plan read-only planning flow (`EnterPlanMode` → draft sync → `ExitPlanMode` execution / per-item confirmation / revision requests), and the top-right Todo / Goal / Plan floating capsules |
| [06 · Right Dock Workbench, Native Terminal, Browser & Model Leaderboards](06-right-dock-and-workbench.en.md) | Efficient side-by-side work | Dock multi-tabs (Inspector / Changes / Files / Browser / Agents / Usage / Plan / Leaderboards), the 3D silicon-core context sandbox map with compaction details, the bottom multi-tab native PTY terminal, the full-screen Files editor (BM25 search / LSP diagnostics / Hunk adjudication), the full-screen Git workflow and PR list, the CDP-controlled browser with device emulation and port scanning, and the Pareto model leaderboard |
| [07 · Model Access, Smart Routing, Quota & Prompts](07-models-routing-and-prompts.en.md) | Models & scheduling | The `[[model_group]]` architecture, common recommended presets and 4 Wire API formats (OpenAI / Responses / Anthropic / Google AI / Ollama), fetching from endpoints and the model capability dialog (smart configuration / multimodal / Effort mapping), multi-credential pool health diagnostics, `model = "free"` free-model discovery, Smart-Switch quota polling and automatic group switching, `model-routing` TierRouter smart tiering, 6 reasoning depth levels, and the Prompts library |
| [08 · Plugins, Skills, MCP, LSP & Knowledge Memory](08-extensions-and-knowledge.en.md) | Extensions & augmentation | **The complete Plugin v2 guide** (six capability slots, 9 built-in gated/runtime plugins + `user_config` hot reload, building & installing the 14 repo extension plugins, the Marketplace), Skills (`skills.sh` / `~/.zhuye/skills/` / `.agents/skills/`), user-defined commands, MCP servers and lazy loading, the LSP diagnostics toggle, Memory (Markdown / SQLite FTS5) and session notes, the KMS local Wiki and `/dream`, and global & project-level `AGENTS.md` / `persona.toml` / preference learning |
| [09 · Multi-Agent Orchestration, Automated Tasks & Goal Mode](09-orchestration-and-automation.en.md) | Teams & automation | Agent definitions and active switching, Subagent Specs and async swimlanes, the Tasks list / 3-column Kanban and Teams, Squads with one-click Leader delegation, Cron scheduling and Autopilot cruising, Discussion multi-party deliberation and DAG Pipelines, Side-Channel out-of-band concurrent queries, and the Goals self-verifying goal loop mode |
| [10 · Security Sandbox, Observability, Config Reference & Troubleshooting](10-security-observability-and-config.en.md) | Security & troubleshooting | Three approval policy tiers and three work modes, persisted permission rules in `permissions.toml`, the OS sandbox (Seatbelt / Landlock) and network access control, Prompt Guard injection defense and output sanitization, 15 Hooks lifecycle events, Usage statistics and the 91-day heatmap, Traces (Calls / Spans / Activity / Media), status notes for Remote access, the full `config.toml` section reference and environment variable table, and common troubleshooting |

---

## Quick Reads by Use Case

- **Just installed the app and want to get your first conversation running**
  1. Read [01 · Installation, Build & Directory Structure](01-install-and-launch.en.md) to finish installation and clear macOS Gatekeeper;
  2. Read [07 · Model Access, Smart Routing, Quota & Prompts](07-models-routing-and-prompts.en.md) to fill in your provider and API Key under "Settings → Model Settings" (or configure the free model `model = "free"`);
  3. Read [03 · Workspaces, Git Worktree & Session Management](03-workspaces-and-sessions.en.md) to open a project folder, then read [04 · Chat Interaction, Markdown Rendering & Composer Input Area](04-chat-and-composer.en.md) to start chatting.

- **Daily heavy-duty coding, reviewing Git changes, and running terminals**
  - Focus on [04 · Chat Interaction](04-chat-and-composer.en.md) (`@` file references, `!` inline commands, TurnChanges Diff rollback), [05 · Approvals & Plan Mode](05-approvals-plans-and-questions.en.md) (`/plan` and work mode switching), and [06 · Right Dock Workbench](06-right-dock-and-workbench.en.md) (the Files editor, the Git workflow, the native PTY terminal, the controlled browser).

- **Tailoring extension capabilities for a team or yourself (plugins / Skills / MCP / knowledge base)**
  - Focus on [08 · Plugins, Skills, MCP, LSP & Knowledge Memory](08-extensions-and-knowledge.en.md), which fully covers plugin install/enable/gating, one-click MCP onboarding, LSP diagnostics, `MEMORY.md`, and the KMS Wiki.

- **Building multi-agent pipelines, scheduled tasks, or automated goal loops**
  - Focus on [09 · Multi-Agent Orchestration, Automated Tasks & Goal Mode](09-orchestration-and-automation.en.md) (Subagents, the Kanban task board, Squads, Cron/Autopilot, Discussion/Pipeline, Goals).

- **Configuring security policies and sandbox boundaries, or troubleshooting cost/model-call anomalies**
  - Focus on [10 · Security Sandbox, Observability, Config Reference & Troubleshooting](10-security-observability-and-config.en.md).

---

## Core Feature Panorama Matrix

| Capability Domain | Built-in Core Capabilities | Entry Point |
|---|---|---|
| **Native rendering engine** | Pure Rust GPUI Metal/Vulkan/DX12 rendering; 120Hz batched frame pump; zero WebView / zero JSON IPC | Available on launch |
| **Multi-session & workspaces** | Multi-project switching, aliases/pinning, unassigned conversations, additional directories, Git Worktree isolated branches, background threads that keep running, Markdown export, external session import | Left sidebar, `Cmd/Ctrl+N`, `⌘K` |
| **Rich-media conversation & input** | Streaming Markdown, Tree-sitter highlighted copy, Mermaid flowcharts/sequence diagrams/pie charts, LaTeX formulas, the image Lightbox, the Enter lock against accidental sends, Queue/Steer, `/` commands and the `!` Shell, clipboard screenshot to PNG | Main chat area, Composer |
| **Human interaction & planning** | Tool/Hook permission approvals, MCP Elicitation, `ask_user` / `ask_user_question`, Plan read-only drafting and revision requests, top-right capsules, the global inbox | Top inbox, chat area, right Dock "Plan" |
| **All-in-one engineering workbench** | The 3D silicon-core context sandbox map, Split/Unified Diff review with Hunk rollback, the Files editor (BM25 + LSP), Git staging/commits and the PR list, the CDP-controlled browser, the native multi-tab PTY terminal, the Pareto model leaderboard | Right Dock, bottom terminal `Cmd/Ctrl+``, `⌘K` |
| **Multi-model & smart routing** | `[[model_group]]` multi-group and multi-credential pools, OpenAI/Responses/Anthropic/Google/Ollama formats, automatic free-model discovery, `smart-switch` proactive quota polling and failover, `model-routing` smart tiering | Settings → Model Settings / Smart Routing, `/model` |
| **Plugins & ecosystem extensions** | Plugin v2 (6 capability slots + WASM/local plugins), 9 built-in gated and runtime plugins, 14 plugins shipped in source, Skills (including `skills.sh`), MCP servers and catalogs, LSP, Memory, the KMS Wiki, personalized `AGENTS.md` | Left sidebar "Plugins", Settings → extensions & capabilities sections |
| **Orchestration & automation** | Agents & Subagents (including async swimlanes), the Tasks Kanban and Teams, Squad delegation, Cron scheduling and Autopilot, Discussion and DAG Pipelines, Side-Channel out-of-band concurrency, the Goals self-verifying loop | Left sidebar "Automation", `/goal`, Settings → Subagents/Automation |
| **Security & observability** | Ask/Auto/FullAccess policies, `permissions.toml`, the Seatbelt/Landlock system sandbox with network isolation, Prompt Guard, Output Sanitize, 15 Hook types, the Usage heatmap, full-chain Traces with Media | Permissions/Sandbox/Hooks views, Usage, Traces |
