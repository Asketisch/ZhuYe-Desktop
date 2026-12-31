# Core Capabilities → Desktop Coverage Matrix

<p align="center">
  <a href="capabilities.md">中文</a> · <b>English</b>
</p>

> This document is the **capability parity matrix** between ZhuYe Desktop and the ZhuYe agent engine (`zhuye-agent/` submodule). It answers two questions:
> 1. Which engine capabilities are wired into the desktop host and exposed in the native GPUI interface?
> 2. Which capabilities are partial, unwired, or intentionally excluded — and why?
>
> Audit scope: `zhuye-agent/crates/**` (42 read-only upstream crates; standalone plugins moved to `Asketisch/ZhuYe-Plugins`) mapped against `crates/desktop-host/src/**` (pure-Rust host layer), `crates/gpui/src/**` (pure-Rust GPUI native frontend), and `crates/browser-{ipc,host}/` (browser IPC & CEF OSR Sidecar).

> Latest audit: submodule `da6ffc4` (pointer `da6ffc4e`, branch `main`, released as `v0.1.37`: version bumped 0.1.36 → 0.1.37 across the four manifest anchors with `Cargo.lock` refreshed; code content is the CI-gate fix set from `d9ccb34` — added `strip_sse_bom` in the llm provider to strip the leading UTF-8 BOM before bytes reach `EventStream` (cross-chunk safe), avoiding the eventsource-stream 0.2.3 first-chunk BOM slicing panic (RUSTSEC-2026-0733, no upstream fix yet); switched telemetry shard sorting to `sort_by_key(Reverse)` to clear the clippy warning; updated functional cases to follow the session-scoped plan directory `.zhuye/plan/sessions/<session_id>/` and fixed the goal-continuation race assertion; the rest is `cargo fmt` reflow). Previous audit `00b2fa3`. **Protocol surface remains `Op` 46 / `EventMsg` 76 (in 3-way parity with the exhaustive `crates/gpui/src/stores/reducer.rs` matching and `tests/contracts/` samples), upstream crate inventory remains 42 crates, and `[workspace.dependencies]` stays at 89 keys with `manifest-parity` green**.

## Legend

| Symbol | Meaning |
|---|---|
| ✅ | Wired: host service / engine assembly exists and GPUI provides a full UI consumer |
| 🟡 | Partial: wired in host or auto-active in engine, missing a dedicated config UI or pending on-device verification |
| ❌ | Unwired: engine provides the capability, desktop has not wired it yet |
| ⛔ | Intentionally unwired: CLI / SDK / server-only by nature |

---

## 1. Capability Overview (All 42 Upstream Crates)

| Capability family | Core crate | Key APIs / mechanisms | Desktop status |
|---|---|---|---|
| Protocol `Op` / `EventMsg` | `protocol` (`zhuye-protocol`) | `Op` (46 variants incl. `QueryPlugins` and 7 plugin control-plane ops) / `EventMsg` (76 variants incl. `PluginsConfigured`, `PluginState`, `WorkspaceChanges`) / `PluginUiSlot` (8 slots) / `ReviewDecision::ApproveEdited` | 🟡 `Op` surface wired into host & UI via `crates/desktop-host/src/services/` (incl. `services::plugins::control_plane`) in 3-way parity (46 = Rust `Op` = `ops.json`); all 76 `EventMsg` variants exhaustively matched in `crates/gpui/src/stores/reducer.rs` (no `_ =>`) in 3-way parity with `tests/contracts/events.json`; all 8 `PluginUiSlot` slots and `[plugins.wasm]` policy UI are wired in GPUI; inline JSON edit supported via `TakeoversView` |
| Thread runtime | `core` (`zhuye-core`) | `AgentThread` / `AgentConfig` / `StateGraph` / `SessionLedger` / `PromptPrefixCache` | ✅ Two-stage `MinimalAgent` + `HostRuntime` 120 Hz batching & 0 ms control passthrough; background keep-alive in `BackgroundSessions` + `promote` or `SessionLedger` hydration on switch; per-session pinned `ApprovalPolicy` inherited across `/goal` and background auto-wake |
| Session assembly | `session` (`zhuye-session`) | `bootstrap_m4` / `apply_zhuye_config` / `default_runtime_plugins` / `start_queue_driver` | ✅ `state/{session_deps,thread_factory,exec_tools}.rs` delegate directly to the upstream SSOT (`memory`/`preference`/`cron`/`queue` tools and `GoalModePlugin`/`PlanModePlugin`/`SmartPromptPlugin`) |
| LLM / Providers | `llm` (`zhuye-llm`) | `ModelRegistry` / `CredentialAuthResolver` / `ProviderCircuitRegistry` / `models_dev` / `pricing_table` / `CursorClient` | ✅ `[[model_group]]` with 18 brand families and browser OAuth/PKCE/Device Flow; 4-axis capability enrichment and pre-send vision guard; `RateCard` reads public pricing table; circuit-breaker inspection & reset; `quota-state.json` persistence across restarts |
| Pricing & rate cards | `llm::providers` | `pricing_table` / `rate_cards` | ✅ `services::telemetry::model_rate_cards` reads the engine's public rate table directly |
| Reliability & governance (v1.x) | `core` / `llm` / `tools` | Stream anchor recovery / `InputDisposition` / `cache_warming` / `ResultBudget` (`emit_locator`) / `LoopGuard` / rapid-refill breaker / `TaskBudget` | 🟡 Engine mechanisms active; `stream_recovery_started` raises a toast and `spill-locator` (`list_session_spills`) renders in Inspector; `cache_warming` and diagnostic recovery events are matched exhaustively without dedicated settings toggles |
| Autopilot / Cron | `stream` (`zhuye-stream`) | `CronScheduler` / `Autopilot` / `QueueScheduler` | ✅ Agent-scoped singleton scheduler (survives session rebinds) + background driver; `AutomationPageView` manages Tasks/Teams, Squad, Schedule, Autopilot, Discussion, and Pipeline |
| Side-channel (`/btw` / aside) | `core::side_channel` | `SideChannelDriver` / `SideChannelRegistry` / `Op::{Start,Cancel,Query}SideChannels` | ✅ Native execution (`state/construct/session_deps.rs::build_side_channel_driver` inheriting approvals/sanitizer/telemetry) + `state/orchestration/side_channel_forwarder.rs` terminal emission + 3-tab `SideChannelPanelView` (Side-channel / `/btw` / `Arena`) |
| Media / Computer Use | Desktop native (`xcap` / `enigo`) | `domain::media` / `media_backend` / `services::telemetry` | ✅ Screen capture, image processing, and input actions exposed in `Telemetry` → `MediaTab` (upstream `computer-use` is packaged separately as a prebuilt plugin) |
| Permissions | `permissions` (`zhuye-permissions`) | 3-layer store (`config > project > user`) / `HeuristicYoloClassifier` / `resource_glob` | ✅ Mounted identically to CLI (`state/governance/permissions.rs`, fail-closed on malformed stores); `PermissionsPageView` manages `tool_glob` + `resource_glob` rules and "Always allow" writes to `permissions.toml` |
| Configuration & hot reload | `config` (`zhuye-config`) | `ZhuyeConfig` / `ConfigWatcher` / `ConfigDiff` / `paths` / `[context_windows]` / `[sanitize]` | 🟡 Structured forms + raw TOML editor, `ConfigInfo` health diagnostics, and `zhuye_config::paths` SSOT; hot-reload diff delegates to `ZhuyeConfig::diff` (rebinds on thread-snapshot changes and prunes idle warm background threads; `[goal].max_turns` reattaches in place; `[token_budget]`/`[cache_warming]` sync foreground & background threads; MCP/LSP support incremental reload); niche/reserved sections remain editable in raw TOML |
| Reasoning effort | `llm::reasoning_effort` | `low \| medium \| high \| xhigh \| max \| ultra` clamping + `models.dev` voting | ✅ Composer inline picker and `ModelsPageView` share `services::effort::effort_capability` |
| Model catalog discovery | `config::model_discovery` / `llm::model_catalog` | `model = "free"` / `FreeModelRules` / `[model_discovery].tos_avoid` | ✅ Resolves live model IDs, tags `free` and `tos_sensitive` compliance markers, exposes `tos_avoid` toggle; `endpoint = "openai"` allows keyless discovery |
| MCP & PKCE OAuth | `mcp` (`zhuye-mcp`) | `McpConnectionManager` / `McpRegistry` / `ToolSource::Mcp` / RFC 9728 & 8414 PKCE S256 | ✅ `McpPageView` covers server CRUD, curated catalog, resources/prompts, plugin-bundled MCP sync (`new_plugin_mcp_manager`), OAuth 2.1 + PKCE (`services::mcp_oauth`), and schema-driven `ui/conversation/takeover/takeover_elicitation.rs` form/URL UI (300 s TTL fallback) |
| LSP | `lsp` (`zhuye-lsp`) | `LspConnectionManager` / `DiagnosticRegistry` | ✅ `FilesPageView` provides enable/disable (respecting `PluginProfile::Pure`), warmup, and Problems diagnostics; `lsp` tool registered with runtime permission floor |
| Tool registry & builtins | `tools` (`zhuye-tools`) | 25 core tools (22 unconditional + 3 gated) / `FloorEnforcingTool` / `WorktreeCoordinator` / `checkpoint` | ✅ Shared core registry; external tools enforced via permission floor & guard scans; `RiskLevel::High` requires approval; `PlanModePlugin` controls `EnterPlanMode`/`ExitPlanMode`/`PlanWrite` |
| Prompt guard & sanitization | `sanitize` (`zhuye-sanitize`) + `secrets` (`zhuye-secrets`) | `PromptGuard` / `GuardStats` / `Sanitizer` / `privacy-masking` / `secret://<key>` URI | ✅ `PromptGuard` enabled by default with 🛡 review badges; `Sanitizer` and `privacy-masking` obey `[sanitize]` / `[plugins.config.privacy-masking]`; AES-256-GCM secret store backs OAuth tokens and `secret://` refs |
| Audit log | `audit` (`zhuye-audit`) | `open_session_audit_log` for permission/approval/sandbox trails | ✅ Wired via `zhuye_session` alongside `zhuye_telemetry::activity` |
| Hooks | `hooks` (`zhuye-hooks`) | `HookEngine` (16 events / 13 decision variants incl. `TurnSettled`) | ✅ `HooksPageView` lists hooks, toggles state, and displays event decisions; `PluginHookForwarder` bridges model lifecycle & `TurnSettled` |
| Skills & marketplace | `skills` (`zhuye-skills`) + `skill-curator` | `default_skill_dirs` / `skills.sh` sitemap search / GitHub tarball install / candidate staging | ✅ `MarketplacePageView` Skills tab & `.zhuye/skills-candidates/` approval queue, mirror-accelerated installs + supply-chain scan, and `Op::RescanExtensions` |
| Memory & preferences | `memory` (`zhuye-memory`) + `notes` (`zhuye-notes`) | `MemoryStore` / `Consolidator` / `memory` & `preference` tools / `FileBackedNoteStore` | ✅ `MemoryPageView` handles memory CRUD, section budgets, provenance (`source_session`/`read_count`), session notes, and preference approval (accept / reject / forget sharing `preferences.json`); background 300 s consolidation |
| Recovery | `recovery` (`zhuye-recovery`) | `SubagentRegistry` / `ActiveFileRecovery` | ✅ `services::runtime_status::recovery_state` surfaces completed subagent calls; active files re-read after compaction automatically |
| Prompt library | `prompt` (`zhuye-prompt`) + `smart-prompt` | 11 vendor layers + two-level tool×model catalog (36 variants) / `PromptSelection` / `SmartPromptOpHandler` | ✅ Cascading 2-pane `PromptPicker` in Composer, full-height Settings prompt preview (with `tool.*` toggle), per-session rollout restoration & auto re-match on model switches |
| Compaction | `compact` (`zhuye-compact`) | Escalation pipeline / `compact_main_prefix_slot` | ✅ Inspector context window analyzer (3D Silicon Die + 400-cell waffle matrix + per-compaction records); summary calls reuse main prefix cache |
| Rollout & sessions | `rollout` (`zhuye-rollout`) | JSONL persistence / `replay` / `fork_with_history` / `session_stats` / `to_markdown` | ✅ Chronological replay, O(1) title scan, cross-slice rewind reconciliation, AI title generation, archiving, Markdown/JSONL export, cross-session search, and external import (`domain::session_import`) |
| Telemetry | `telemetry` (`zhuye-telemetry`) | `model-io` / `span` logs / `activity` / `PluginUiHints` | ✅ `TracePageView` (linked from Settings → Behavior & Command Palette) (`model-io`, Span tree, `Plugins` hints), `UsagePageView` (KPIs, trend charts, breakdown donut, heatmap, rate cards), and `ActivityTab` |
| Subagents & orchestration | `subagent` / `agent-def` / `task` / `discussion` / `pipeline` / `goal` | Async dispatch / follow-up / shared `ApprovalContext` / `GoalModePlugin` / DAG / discussion | ✅ All five primitives wired: capsule & bottom-bar subagent counters, shared parent/child approvals with source badges, 900 s sync & async suspend/resume, `ActiveAgent` switch, `TodoWrite`, `AutomationPageView`, and `GoalsPageView` |
| Plugin ecosystem & WASM | `plugin` / `wasm` / `ZhuYe-Plugins` | 24 bundled gated plugins (incl. `notes-recall`) / `PluginProfile::{Standard, Pure}` / dynamic `plugins-index.json` catalog / build-time `builtin-plugins.toml` / plugin-gated UI / WASM | ✅ `Standard`/`Pure` preset switcher + live capability summary, dynamic `Asketisch/ZhuYe-Plugins` `catalog` discovery with verified multi-target downloads (including `code-search` configured via generic `[user_config]` forms) & `LFM2.5-350M-GGUF` model setup, build-time bundling (`plugins/builtin-plugins.toml` + `scripts/fetch-builtin-plugins.sh`) with idempotent first-launch seeding, dynamic plugin visibility gating in Settings & Command Palette via `is_plugin_active`, local archive/dir import, GitHub topic discovery, and `[plugins.config]` dynamic forms |
| Sandbox | `sandbox` (`zhuye-sandbox`) | Seatbelt / Landlock + seccomp / `network_allowlist` / `strict_network` / `protect_git` | ✅ Controlled in `SandboxPageView` (linked from Settings → Behavior & Command Palette) and Settings: per-turn `os_level` stamping, outbound domain allowlist & strict mode, 3-state `.git` protection, honest `UntrustedGate` status badge, and actionable toast hints |
| BM25 | `bm25` (`zhuye-bm25`) | `rank_lines` / `tokenize` | ✅ `services::search` (`rank=bm25`) matches engine `grep` ranking verbatim |
| AST | `ast` (`zhuye-ast`, `lang-all`) | Tree-sitter 24-language grid | ✅ `lang-all` enabled; exposed via `services::runtime_status::list_ast_languages` and displayed in Settings → Agent Behavior |
| Controlled browser (F39) | `desktop-host::browser_backend` (with inlined `chrome`) + `browser-{ipc,host}` | `BrowserActuator` / `CefSidecarEngine` + `ExternalCdpEngine` / 13 native `browser_*` tools + `browser_playwright` | ✅ Bottom-dock multi-tab browser panel & Chat/Agents live preview sharing one instance: built-in CEF OSR Sidecar out of the box in desktop installers, macOS `'420f'` `IOSurface` Metal zero-copy + 120Hz event-driven pump, cross-platform SHM triple-buffer / `DynamicTexture` fallback (dynamic `.g{N}.shm` growth above 4K, internal CDP ID filtering, `ImeBoundsChanged` caret sync), `USER_TAKEOVER`/`USER_STOP`, `Parked` keep-alive, read-only built-in status card in Extension Center, and `@playwright/cli` integration |
| KMS | `desktop-host::domain::kms` | Multi-wiki / page CRUD / grep search / `dream` insights | ✅ `KmsPanelView` is dynamically shown in Settings only when the `kms` plugin is installed and enabled, providing wiki/page CRUD, search, and Dream insight generation (standalone `kms` plugin releases continue from `ZhuYe-Plugins`) |
| File & git primitives | `fs` / `git` (`zhuye-fs` / `zhuye-git`) | Atomic writes / worktree / checkpoint | ✅ Engine primitives active internally; desktop files use `persistence.rs` `SymlinkPolicy` atomic writes, while `GitPageView` covers staging, commits, branches, PRs, and worktrees |
| SSH & Tailscale remote | `remote-connect` (`remote-ipc` + `remote-host` / `zhuye-remote-host` Sidecar) | Zero listening ports and zero boot probes on clean install; installed/enabled on demand via `gh-proxy.com` release archive (+ `SHA256SUMS.txt`) or local build, providing `gh-proxy` local/remote submodule-pinned CLI provisioning, `ZHUYE_ASKPASS_SELF` / `known_hosts` / `[[model_group]]` sync / `--resume`, Tailscale CLI+WHOIS verification, manual IP probing (multi-candidate), and P2P shared workspaces | ✅ Implemented as an optional downloadable Sidecar extension (see [../plans/ssh-remote.en.md](../plans/ssh-remote.en.md) and [../plans/remote-daemon.en.md](../plans/remote-daemon.en.md)): one-click install/enable/uninstall, `gh-proxy`-accelerated local `$ZHUYE_HOME/bin/zhuye` & SSH version-mismatch auto-upgrade (`DesktopRelayFirst`), plus Tailscale account discovery/manual IP peer linking for Files/Search/Git/PTY & isolated hosted sessions; physical dual-machine `Windows -> Linux` hardware pass remains pending |

---

## 2. Intentionally Unwired (⛔)

| Capability | Reason |
|---|---|
| `exec::serve` stdin JSONL loop | Server mode; desktop acts as the host runtime rather than a stdio client |
| `Op::RegisterTools` / `Op::ToolExecutionResponse` / `EventMsg::ToolExecutionRequest` | Remote-tool reverse bridge reserved for Python/TS SDK and `zhuye serve` clients |
| `cli` / `py` (PyO3 bindings) | CLI router and Python native module; no desktop GUI analogue |
| `stream::{postgres_session, sse_redis}` | Multi-tenant server session stores |
| `eval` (`zhuye-eval`) / `core::eval` | Offline evaluation suite and scoring harness |
| `integration::WebhookNotifier` | Upstream stub without desktop UI settings |
| Dedicated `services::shell::list_shell_sessions` UI | Terminal tabs track active PTY sessions directly in UI state |

---

## 3. Major Architecture Closure Ledger

Detailed per-commit history lives in [../development/changelog.md](../development/changelog.md). The table below summarizes the key milestones shaping the desktop architecture:

| Milestone / Submodule range | Key closures | Primary locations |
|---|---|---|
| **Pure-Rust GPUI rewrite & crate un-prefixing** (`fa0b26c1`) | Replaced the legacy Tauri + React stack with native `gpui-kit` (`gpui-fast`) UI and un-prefixed `crates/{desktop-host,gpui,browser-ipc,browser-host}` | `crates/{desktop-host,gpui,browser-ipc,browser-host}/` |
| **Browser co-control v2 & built-in CEF OSR bundling** (`e10ad34`) | `BrowserActuator` + `CefSidecarEngine` (macOS `'420f'` `IOSurface` zero-copy + 120Hz pump + SHM/`DynamicTexture`) + 13 native `browser_*` tools + `@playwright/cli`; all 5 desktop installers bundle `--features cef-osr` and CEF 158 runtime out of the box | `crates/desktop-host/src/browser_backend/`, `crates/browser-{ipc,host}/`, `scripts/stage-cef-bundle.sh`, `.github/workflows/release.yml` |
| **Native Windows ARM64 & independent plugin repo** (`14b77ac`..`2531a2b`) | Integrated `ZhuYe-Plugins` dynamic catalog & per-plugin releases, `bin/<triple>/` probing, native `windows-11-arm` CI/releases, build-time built-in plugin pipeline, and `docs-gate.yml` | `services/plugins/upstream_catalog.rs`, `scripts/fetch-builtin-plugins.sh`, `.github/workflows/docs-gate.yml` |
| **`v0.1.24` pluginization & `PluginProfile`** (`2b723bc`) | Wired `Op::QueryPlugins` (30), `EventMsg::{PluginsConfigured, PluginState}` (66), 24 bundled items, `Standard`/`Pure` presets, and scoped reload | `stores/reducer.rs`, `services/plugins/bundled*.rs`, `ui/knowledge/extensions/plugin_profile_card.rs` |
| **Plugin-gated UI visibility & `code-search` unbundling** (decoupling) | Removed desktop-specific `code_search*` modules & bespoke `CodeSearchCard` in favor of generic Marketplace installs + `[user_config]` forms; added `services::plugins::visibility` + `ShellUiStore.active_plugins` synchronization to dynamically show/hide Settings (`kms`, `remote`) and Command Palette (`nav.remote`) entries | `services/plugins/visibility.rs`, `stores/shell_ui.rs`, `ui/settings/{nav_sidebar,view}.rs`, `ui/harness/{palette,palette_catalog}.rs` |
| **Security guards, PKCE OAuth & 20+ plugins** (`ef1cf7e`) | Wired `ApproveEdited`, `[sandbox].network_allowlist`/`strict_network`, 3-state `protect_git`, HTTP MCP OAuth PKCE, `zhuye-audit`, `Arena` + `/btw`, and skill candidate queue | `services/{mcp_oauth,connect/sandbox}.rs`, `ui/connect/{arena_panel,sandbox_page}.rs` |
| **Browser OAuth, secret refs & brand families** (`f2ef87b`) | 18 brand preset families, `secret://<key>` AES-256-GCM resolution, `CredentialAuthResolver`, and 13 quota/wallet providers | `services/auth/`, `services/models/`, `ui/settings/groups_*.rs` |
| **`zhuye-session` SSOT & session reliability** (`611b20c`..`2ab9ff2`) | Single-source `SessionLedger` hydration & `zhuye_session` assembly, `BackgroundSessions` keep-alive, pinned `ApprovalPolicy`, effective Goal billing & no-progress breaker | `state/{session_deps,thread_factory,exec_tools,session_coordinator}.rs` |

---

## 4. Maintenance Rules

1. After bumping `zhuye-agent`, follow [../development/submodule-sync.en.md](../development/submodule-sync.en.md) and [../../SUBMODULE.md](../../SUBMODULE.md) to verify new `Op` / `EventMsg` variants, crate keys, `zhuye-session` assembly items, and hot-reload sections, then update both [capabilities.en.md](capabilities.en.md) and the `> 最近审计：submodule \`<sha>\`` anchor in `docs/architecture/capabilities.md` (checked by [../../tests/static/run.sh](../../tests/static/run.sh)).
2. Mark an entry ✅ only when both host implementation and GPUI UI surface are wired; mark engine-only or partially surfaced capabilities 🟡 honestly.
3. Keep [protocol-bridge.en.md](protocol-bridge.en.md), `tests/contracts/{events,ops}.json`, and `crates/gpui/src/stores/reducer.rs` in lockstep on any protocol change.
