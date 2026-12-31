# Protocol Bridge (Host ↔ ZhuYe Core Protocol)

<p align="center">
  <a href="protocol-bridge.md">中文</a> · <b>English</b>
</p>

> **Core wire format = `zhuye_protocol::Event` / `Submission` (shared with the CLI and headless `desktop_ipc_bridge`).**
> The pure-Rust GPUI native frontend (`crates/gpui`) passes strongly-typed `Op` / `Event` values and invokes `zhuye_desktop_host::services::*` directly in-process via `HostRuntime` (zero JSON-IPC serialization overhead). The test-only headless bridge `crates/desktop-host/examples/desktop_ipc_bridge/` exposes the same service surface over JSONL envelopes for `tests/e2e_gateway/` and `tests/live/`.
>
> Reading order: §1 Envelope & channels → §2 Submissions & `Op` (46 variants) → §3 Events & `EventMsg` (76 variants) → §4 ID pairing → §5 Compatibility → §6 Host call surface & reducer pattern → §7 Troubleshooting.

---

## 1. Envelope & Channels

```rust
// zhuye-agent/crates/protocol/protocol/src/event.rs
pub struct Event {
    pub id: String,     // matches Submission.id; EVENT_ID_NONE = "" for lifecycle events
    pub msg: EventMsg,  // serde internally tagged enum (tag = "type", snake_case)
    pub seq: u64,       // monotonic per-session fan-out ordinal (from 1; 0 = per-turn stream, skipped by gap check)
}
```

### Gap detection & delivery channels

- **Sequence gap detection**: `crates/gpui/src/stores/event_gap.rs::SessionSeqTracker` checks whether `seq > 0 && seq > last + 1` to detect dropped broadcast events on slow subscribers and triggers an incremental `replay_session` convergence (under `#[serde(default)]`, legacy payloads without `seq` parse as `0` and never trigger false gaps).
- **Dual channel paths**:
  - **Production path (in-process GPUI)**:
    - **UI → host**: `crates/gpui` invokes `zhuye_desktop_host::services::*` directly via `HostRuntime` on a dedicated multi-threaded Tokio runtime, or submits `Submission { id, op }` through `services::agent`.
    - **Host → UI (foreground)**: `MinimalAgent` broadcasts `Event` to `HostPlatformSink` (`GpuiPlatformSink`); `HostRuntime` batches high-frequency text/thinking deltas on an 8 ms (120 Hz) window for `AgentStore::ingest_foreground_batch`, while control-flow events and interaction gates (approval / question / plan) pass through with 0 ms delay.
    - **Host → UI (background sessions)**: events from non-foreground threads carry `session_id` into `BackgroundSignal::Event` → `AgentStore::ingest_background_event` → `BackgroundSessions` (updating sidebar activity indicators and pending-gate projections without hitting the main reducer). Switching back (`bind` → `promote`) returns that thread to the foreground stream.
    - **Host → UI (broadcast lag signal)**: `RecvError::Lagged(n)` emits `ForegroundSignal::LagGap(n)` / `BackgroundSignal::LagGap(n)` (application-level signal, not an `EventMsg` variant) to trigger replay convergence.
    - **Host → UI (zero-Base64 browser frames)**: `GpuiPlatformSink::prefers_binary_browser_frames() == true`, delivering `BrowserSignal::{Frame, State}` with `BrowserFramePayload` (macOS `IOSurface` / SHM `RawBgra` / binary JPEG) and `BrowserWorkbenchSnapshot` straight to `BrowserStoreHandle`.
  - **Test path (headless `examples/desktop_ipc_bridge/`)**:
    - **stdin requests**: `{"id": "...", "cmd": "zhuye_*", "args": {...}}`.
    - **stdout messages**: `BridgeMessage::Ready` / `Response` / `Event { channel, payload }`, with channels `zhuye_event` (foreground `Event`), `zhuye_session_event` (`{ session_id, event }`), `zhuye_event_gap` (`{ dropped, scope }`), and `zhuye_browser_frame` (`{ data }`). This bridge is a test-only example and is never compiled into the production `zhuye-desktop` binary.

---

## 2. Submissions & `Op` (UI → Host)

All **46** `Op` variants live in `zhuye-agent/crates/protocol/protocol/src/op.rs` and are locked by `tests/contracts/ops.json` (enforced by `op-parity.mjs`). Except for `UserInput`, which `services::agent::submit` / `submit_json` (bridge command `zhuye_submit`) takes as a complete `Submission`, every other `Op` is constructed inside its host service and delivered via `MinimalAgent::submit_op`, returning `submission.id`.

### 2.1 Protocol `Op` matrix (46 variants)

| `Op` variant (`snake_case`) | Host service entry | Headless bridge command (test-only) | Purpose |
|---|---|---|---|
| `user_input` | `services::agent::{submit, submit_json, prepare_and_submit_turn}` | `zhuye_submit` | Submit user text/image/file/skill/answer items and turn overrides |
| `interrupt` | `services::agent::interrupt` | `zhuye_interrupt` | Cancel the active turn or a specific subagent (`child_id`) |
| `compact` | `services::agent::compact` | `zhuye_compact` | Manually trigger context compaction (optional `instructions`) |
| `rewind` | `services::agent::rewind` | `zhuye_rewind` | Rewind session & checkpoint state to `to_turn_id` |
| `shutdown` | `services::agent::shutdown` | `zhuye_shutdown` | Shut down the active `AgentThread` |
| `tool_approval` | `services::agent::tool_approval` | `zhuye_tool_approval` | Tool approval decision (including `ApproveEdited` JSON edits) |
| `hook_approval` | `services::agent::hook_approval` | `zhuye_hook_approval` | Hook approval decision |
| `enter_plan_mode` | `services::agent::enter_plan_mode` | `zhuye_enter_plan_mode` | Enter read-only Plan mode |
| `exit_plan_mode` | `services::agent::exit_plan_mode` | `zhuye_exit_plan_mode` | Request exit from Plan mode for plan review |
| `plan_approval` | `services::agent::plan_approval` | `zhuye_plan_approval` | Plan entry/execution decision (`PlanApprovalChoice`) |
| `set_effort` | `services::effort::set_effort` | `zhuye_set_effort` | Switch session reasoning effort (`low`/`medium`/`high`/`xhigh`/`max`/`ultra`) |
| `ask_user_question_response` | `services::agent::ask_user_question_response` | `zhuye_ask_user_question_response` | Structured multi-question user response |
| `ask_user_input_response` | `services::agent::ask_user_input_response` | `zhuye_ask_user_input_response` | Free-text / secret masked input response |
| `mcp_elicitation_response` | `services::agent::mcp_elicitation_response` | `zhuye_mcp_elicitation_response` | MCP server elicitation response (`accept`/`decline`/`cancel`) |
| `set_permission_mode` | `services::agent::set_permission_mode` | `zhuye_set_permission_mode` | Set session permission mode |
| `cycle_permission_mode` | `services::agent::cycle_permission_mode` | `zhuye_cycle_permission_mode` | Cycle session permission mode |
| `enter_goal_mode` | `services::agent::enter_goal_mode` | `zhuye_enter_goal_mode` | Enter self-verifying Goal mode (`goal` / `verify_command` / `token_budget`) |
| `exit_goal_mode` | `services::agent::exit_goal_mode` | `zhuye_exit_goal_mode` | Exit Goal mode |
| `prompt_command` | `services::prompts::prompt_command` | `zhuye_prompt_command` | Query, rescan, select prompt profile, or save shared default |
| `rescan_extensions` | `services::skills::rescan_extensions` | `zhuye_rescan_extensions` | Rescan skills/commands directories at runtime |
| `query_guard_stats` | `services::skills::query_guard_stats` | `zhuye_query_guard_stats` | Query prompt-injection guard adjudication counters |
| `steer` | `services::agent::steer` | `zhuye_steer` | Mid-turn steering interjection (harvested at `pre_loop`; no protocol event emitted) |
| `query_subagents` | `services::agent::query_subagents` | `zhuye_query_subagents` | Query current subagent status snapshot |
| `start_side_channel` | `services::connect::misc::start_side_channel` | `zhuye_start_side_channel` | Start an isolated side-channel run (does not write main history) |
| `cancel_side_channel` | `services::connect::misc::cancel_side_channel` | `zhuye_cancel_side_channel` | Cancel a running side-channel |
| `query_side_channels` | `services::connect::misc::list_side_channels` | `zhuye_list_side_channels` | Query process-level side-channel snapshot |
| `kill_background_task` | `services::agent::kill_background_task` | `zhuye_kill_background_task` | Terminate a running background command task |
| `query_plugins` | `services::plugins::query_plugins` | — (via `plugin_capabilities_snapshot`) | Query active runtime plugins & `PluginProfile` snapshot |
| `register_tools` | ⛔ **Intentionally unwired** | — | Reserved for SDK / `zhuye serve` remote tool bridges |
| `tool_execution_response` | ⛔ **Intentionally unwired** | — | Reserved for SDK / `zhuye serve` remote tool execution responses |
| `rename_session` / `query_pending_interactions` / `fork_at_turn` / `unregister_tools` / `tool_execution_output_delta` / `register_hooks` / `unregister_hooks` / `hook_invocation_response` / `custom` | 🟡 Upstream extension control plane (`RenameSession` / `ForkAtTurn` / remote hooks & custom surface) | — | Covered by `tests/contracts/ops.json` |

| `set_plugin_enabled` / `update_plugin_config` / `reload_plugins` / `register_prompt_section` / `unregister_prompt_section` / `register_commands` / `unregister_commands` | `services::plugins::control_plane::*` | — (direct `PluginRuntime` & per-instance `inline_commands`) | `v0.1.29` serve-local control plane: ignored by core `submission_loop`; desktop operates directly on `PluginRuntime` and broadcasts `EventMsg::PluginState`; covered in `tests/contracts/ops.json` |

> Total: 28 desktop-wired + 2 remote-tool-only + 9 extension ops + 7 plugin control-plane ops = all 46 `Op` variants.

### 2.2 `Submission` & `UserInputItem`

```rust
// zhuye-agent/crates/protocol/protocol/src/submission.rs
pub struct Submission {
    pub id: String,
    pub op: Op,
    pub client_user_message_id: Option<String>,
    pub trace: Option<TraceContext>,
    pub workspace: Option<String>,      // Session ownership; first UserInput writes SessionMeta.workspace (Some("") when unassigned)
    pub source_command: Option<String>, // Plugin slash-command provenance tagged by host submit boundary
}
```

`UserInputItem` (`zhuye-agent/crates/protocol/protocol/src/item.rs`) has 6 variants: `Text`, `Image { data: Vec<u8>, mime_type }`, `LocalImage { path }`, `Skill { name, args }`, `QuestionAnswer { request_id, answers }`, and `File { path, range }` (`@` file mentions). GPUI constructs strongly-typed `UserInputItem` entries directly from pasted/dropped images (auto-transcoding TIFF/BMP/ICO/PNM/SVG to PNG) or uploaded/picked files; the headless bridge `zhuye_submit` also accepts base64/data-URL strings for `type: "image"` items and decodes them into bytes before serde deserialization.

### 2.3 Host-enforced `ThreadSettingsOverrides`

Two security-critical policy layers in `Op::UserInput.thread_settings` are enforced by `crates/desktop-host/src/state/submit.rs` and engine `turn_runner.rs`:

- `sandbox_policy`: unconditionally stamped from host config (`[sandbox].os_level` + env overrides) so clients cannot bypass the sandbox baseline.
- `approval_policy` & `[sandbox].protect_git`: the host pins per-session `ApprovalPolicy` (`Prompt` / `AutoApprove` / `FullAccess`); `.git` writes are unlocked only when `protect_git = false` or (`protect_git = None` and `FullAccess`), while system directories, `.agents`/`.aws`/`.zhuye` protections, `UntrustedGate`, and `PlanModePlugin` allowlists remain active.

---

## 3. Events & `EventMsg` (Host → UI)

All **76** `EventMsg` variants live in `zhuye-agent/crates/protocol/protocol/src/event_msg/mod.rs` and stay in three-way parity with `tests/contracts/events.json` and `crates/gpui/src/stores/reducer.rs`.

### 3.1 Lifecycle (7)

| Variant | Trigger | GPUI reducer effect |
|---|---|---|
| `session_configured` | First turn of a thread | Initializes session ID and config mirror |
| `turn_started` | `Op::UserInput` accepted | Marks running state, creates turn item |
| `turn_complete` | Turn settled naturally | Settles run state, drains queue, syncs `goal_snapshot` |
| `turn_aborted` | `Op::Interrupt` / fatal error | Marks `TurnRunStatus::Aborted` and clears pending gates |
| `turn_rewound` | `Op::Rewind` succeeded | Truncates turns at target turn ID and redraws |
| `submission_closed` | SDK / serve submission drained | Records `submission_closed` signal (no-op in-process; keeps exhaustive match) |
| `shutdown_complete` | `Op::Shutdown` or background eviction | Clears running indicators and marks thread shut down |

### 3.2 LLM output (6)

| Variant | Key fields | GPUI consumption |
|---|---|---|
| `agent_message` | `text` | Final assistant message bubble |
| `agent_message_delta` | `delta` | 120 Hz coalesced streaming Markdown chunk |
| `agent_message_reset` | `reason?` | Clears partial streaming assistant item on stream recovery/retry |
| `thinking_delta` | `delta`, `kind?: "raw" \| "summary"` | Collapsible reasoning block with summary vs raw badge |
| `token_count` | `input_tokens`, `output_tokens`, `cached_tokens`, `cache_write_tokens`, `total_tokens`, `cost_usd?`, `provider?`, `credential_label?`, `model?`, `turn_total?` | Accumulates only per-call snapshots (`turn_total == false`) into per-model & session totals to avoid double counting |
| `context_composition` | `categories: [{ id, tokens }]` | Six-category breakdown (`system_prompt`, `memory`, `skills`, `tool_schemas`, `mcp_tools`, `messages`) for the Inspector 3D Silicon Die & 400-cell waffle matrix |

### 3.3 Tools (5)

| Variant | Fields | GPUI consumption |
|---|---|---|
| `tool_call_begin` | `ToolCallBeginEvent` | Inserts running tool row into grouped activity steps |
| `tool_call_args_delta` | `ToolCallArgsDeltaEvent` | Accumulates streaming argument preview per `call_id` |
| `tool_call_end` | `ToolCallEndEvent` | Updates status, optional `tool_name`, structured `error.type`, recorded diffs; `TodoWrite` syncs `metadata.todos` |
| `tool_call_output_delta` | `ToolCallOutputDeltaEvent` | Streaming stdout/stderr delta accumulation (final content comes from `tool_call_end`) |
| `tool_execution_request` | `ToolExecutionRequestEvent` | Serve remote-tool callback; desktop registers no remote tools (explicit no-op) |

### 3.4 Approvals / AskUser (5)

| Variant | GPUI surface | Paired `Op` |
|---|---|---|
| `approval_request` | `TakeoversView` approval card (shows subagent source badge & inline JSON `ApproveEdited` editor) | `tool_approval` / `hook_approval` / `plan_approval` |
| `ask_user_question` | `takeover/takeover_question.rs` multi-question tabs; persisted into stream as `QuestionCard` | `ask_user_question_response` |
| `ask_user_input` | Free-text input card (masked when `secret = true`) | `ask_user_input_response` |
| `permission_bubble` | Non-blocking toast notification | — |
| `interaction_resolved` | Unconditionally clears local pending approval/question/plan state by `request_id` (prevents stale dialogs on TTL expiry or cancellation) | — |

### 3.5 Compaction / Errors (3)

| Variant | GPUI consumption |
|---|---|
| `context_compacted` | Records compaction count, before/after tokens, and savings in Inspector |
| `error` | Renders error row (triggers quota-exhaustion failover fallback check when applicable) |
| `stream_error` | Renders transient retry notice |

### 3.6 Config / Routing / Collab (5)

| Variant | GPUI consumption |
|---|---|
| `config_reloaded` | Shows config-reloaded toast and refreshes settings/model state |
| `routing` | Handles `switched`, `failed_over`, `cooldown_started`, `cooldown_cleared`, `spec_fallback`, `group_drained` (persisting `[active].group` migration when triggered) |
| `collab_started` | Records collaboration run start |
| `collab_message` | Appends live collaboration turn messages |
| `collab_finished` | Records collaboration outcome (including `failed` / `cancelled`) |

### 3.7 MCP (4)

| Variant | GPUI consumption |
|---|---|
| `mcp_server_started` | Updates runtime MCP server list |
| `mcp_server_failed` | Records failure diagnostic and raises error toast |
| `mcp_tool_invoked` | Records `mcp:<server>` tool provenance |
| `mcp_elicitation` | Rendered by `ui/conversation/takeover/takeover_elicitation.rs` per server schema (text, masked secret, number, boolean, single/multi enum) or URL prompt, submitting `{field: value}` with a 300 s host TTL fallback (`cancel`) |

### 3.8 LSP (2)

| Variant | GPUI consumption |
|---|---|
| `lsp_server_started` | Updates runtime LSP server status |
| `lsp_server_failed` | Records LSP error status |

### 3.9 Plan / Permissions (7)

| Variant | GPUI consumption |
|---|---|
| `plan_request` | `ComposerView` plan approval bar (enter / defer); suppressed if already in Plan mode |
| `plan_ready` | Plan execution bar (auto / manual approve / view plan) + opens `PlanDockView` Markdown review |
| `plan_approved` | Updates Plan status badge and clears pending plan |
| `plan_rejected` | Exits or shows revision prompt |
| `plan_draft_updated` | Updates live plan draft preview |
| `plan_step` | Updates/appends execution step progress by `index` (cleared on new `plan_ready`) |
| `permission_mode_changed` | Syncs foreground session permission-mode badge |

### 3.10 Subagents / Execution / Budget (4)

| Variant | GPUI consumption |
|---|---|
| `subagent_progress` | Groups into parent activity steps and feeds workspace capsule subagent log |
| `subagent_status` | Updates workspace capsule & status-bar subagent counts |
| `tool_execution_uncertain` | Surfaces post-recovery warning for unclosed tool calls |
| `task_budget_snapshot` | Records task-tree budget snapshot (excluded from turn/session token totals) |

### 3.11 Prompts / Extensions / Guard (4)

| Variant | GPUI consumption |
|---|---|
| `prompt_list` | Populates `PromptPicker` two-level menu (tool → model variant) and Settings prompt preview |
| `prompt_switched` | Updates active prompt layers and emits toast |
| `extensions_rescanned` | Shows refreshed skill count toast |
| `guard_stats` | Updates process-level prompt-guard counters in Permissions / security audit UI |

### 3.12 Plugins / Quota / Deliverables (5)

| Variant | GPUI consumption |
|---|---|
| `plugin_loaded` | Records loaded plugin runtime metadata |
| `plugins_configured` | Session-handshake broadcast of `PluginProfile` (`standard`/`pure`) and enabled/disabled capabilities into `AgentState::plugin_capabilities` |
| `plugin_state` | Response to `Op::QueryPlugins`; updates `AgentState::plugin_capabilities` identically |
| `quota_exhausted` | Surfaces quota-exhausted toast and invokes cross-group failover policy |
| `workspace_changes` | Rendered by `TurnChangesCard` with workspace diff summary and `presented` badges |

### 3.13 Side-channel (3)

| Variant | GPUI consumption |
|---|---|
| `side_channel_started` | Signals `SideChannelPanelView` refresh |
| `side_channel_finished` | Emitted via `state/orchestration/side_channel_forwarder.rs` on terminal completion to refresh panel |
| `side_channel_status` | Stores latest side-channel snapshot |

### 3.14 Cache warming / Stream recovery (5)

| Variant | GPUI consumption |
|---|---|
| `cache_warming` | Records prompt-cache warming events (`scheduled` / `executed` / `skipped` / `cancelled`) |
| `stream_recovery_started` | Shows toast indicating automatic stream recovery from safe anchor |
| `stream_recovery_anchor_selected` | Diagnostic audit event (exhaustive match) |
| `stream_recovery_tail_discarded` | Diagnostic audit event (discarded tail logged in rollout `StreamRecoveryDiscarded`) |
| `stream_recovery_retry_started` | Diagnostic audit event (marks subsequent deltas as belonging to the retry turn) |

### 3.15 Background task watch (1)

| Variant | GPUI consumption |
|---|---|
| `background_task_updated` | `reducer/background.rs` updates `AgentState::background_tasks`; feeds bottom `BackgroundStrip`, sidebar breathing indicators, and idle `bg-wake-*` auto-wake turns |

### 3.16 Hooks / Steer / Fork & Custom extensions (10)

| Variant | GPUI consumption |
|---|---|
| `hook_started` / `hook_finished` / `hook_invocation_request` | Hook lifecycle & remote invocation notifications (explicitly matched) |
| `steer_queued` / `steer_drained` | Steering queue / drain notifications (explicitly matched) |
| `session_title_updated` / `pending_interactions` / `session_forked` | Session title, pending interactions snapshot, and fork confirmation (explicitly matched) |
| `tool_execution_cancel` | Resolves matching running `ToolCall` by `call_id` to `Error` |
| `custom` | Open extension custom event (explicitly matched) |

> Variant sum: `7 + 6 + 5 + 5 + 3 + 5 + 4 + 2 + 7 + 4 + 4 + 5 + 3 + 5 + 1 + 10 = 76`.

---

## 4. ID Pairing Rules

| Event | Response `Op` | ID mapping | Notes |
|---|---|---|---|
| `approval_request` (tool/hook/plan) | `tool_approval` / `hook_approval` / `plan_approval` | `id = request_id` | Routed through shared parent/child `ApprovalContext` |
| `ask_user_question` | `ask_user_question_response` | `id = request_id` | Answers encoded per question as `{ selected, custom? }` |
| `ask_user_input` | `ask_user_input_response` | `id = request_id` | Free-text or masked secret input |
| `mcp_elicitation` | `mcp_elicitation_response` | `id = request_id` | `action` is `accept` / `decline` / `cancel`; form payload `{field: value}`; 300 s TTL fallback |
| `plan_request` / `plan_ready` | `plan_approval` | `id = plan_id` | Accepted decisions record `resolved_plan_gates` so `bind` never revives answered prompts |
| `plugin_state` | `query_plugins` | `id = submission.id` | Refreshes active `PluginProfile` capability snapshot |
| `*_delta` / `turn_complete` | `user_input`, etc. | `id = submission.id` | Correlates streaming output to originating turn; `EVENT_ID_NONE` marks lifecycle events |

---

## 5. Version Compatibility

- **Additive evolution (Protocol v0)**: new `Op` / `EventMsg` variants are non-breaking; existing variants are never renamed or stripped.
- **Serialization discipline**: `snake_case` tags and `#[serde(default)]` on optional fields preserve compatibility with historical rollout JSONL and remote `zhuye serve`.
- **Compiler-enforced parity**: `crates/gpui/src/stores/reducer.rs` imports `zhuye_protocol::EventMsg` directly with no `_ =>` wildcard, so `cargo check` and `tests/static/{event,op}-parity.mjs` catch protocol drift immediately.

---

## 6. Host Call Surface & Reducer Pattern

### 6.1 Host services (36 modules, GPUI production call surface)

All UI-agnostic desktop logic lives in `crates/desktop-host/src/services/` (36 public modules). GPUI views and controllers invoke strongly-typed async Rust functions directly via `HostRuntime` with zero JSON-IPC bridge:

- **Agent & sessions**: `agent` (`turn_prep`, `kill_background_task`, `set_approval_policy`), `sessions` (indexing, O(1) title scan, fork, archive, export, external session import, `bind_session_with_records`), `workspaces`, `export`, `preference`, `memory`, `notes`;
- **Models, config & auth**: `config`, `models` (18 brand families, OAuth/provider probes, routing/circuit-breaker management, models.dev capability table), `auth` (browser PKCE / Device Flow), `effort`, `prompts`, `permissions`, `runtime_status`;
- **Plugins & extensions**: `plugins` (24 bundled entries, SSOT release downloads, `LFM2.5-350M-GGUF` local model, plugin visibility detection, `/btw` & `Arena`, `spill-locator`), `desktop_plugins`, `skills`, `skills_accel`, `mcp`, `mcp_oauth`, `lsp`, `download`;
- **Workspace, connectivity & telemetry**: `files`, `search` (BM25), `git`, `shell`, `pty`, `browser`, `preview`, `orchestration`, `connect` (`remote` / `sandbox` / `misc`), `telemetry`, `leaderboards`, `maintenance`, `health`.

### 6.2 Headless bridge (`crates/desktop-host/examples/desktop_ipc_bridge/`, test-only)

To test the full `services` + `AgentThread` + HTTP/SSE pipeline without spawning a GUI window, `desktop_ipc_bridge` exposes host services over stdio JSONL (`core.rs` / `work.rs` / `ops.rs` / `ops_remote.rs` / `ops_workflows.rs` / `ext.rs`) for `tests/e2e_gateway/` and `tests/live/`.

### 6.3 GPUI reducer pattern

1. `crates/gpui/src/stores/reducer.rs::reduce_event` exhaustively matches all 76 `EventMsg` variants, producing pure state updates and `ReduceEffects`.
2. `AgentStore::ingest_foreground_batch` drains batches and executes side effects (queue draining, auto-compact checks, cross-group failover, or replay convergence); `AgentStore::ingest_background_event` maintains background-session projections.
3. Adding a new event requires updating three places in lockstep: `crates/gpui/src/stores/reducer.rs`, `crates/gpui/src/stores/contract_tests.rs`, and `tests/contracts/events.json`.

---

## 7. Troubleshooting

| Symptom | Cause | Fix |
|---|---|---|
| Build fails after submodule bump | New `EventMsg` variant missing match arm | Add branch in `crates/gpui/src/stores/reducer.rs` and update `tests/contracts/events.json` |
| Static parity fails in `tests/static/run.sh` | `ops.json` / `events.json` out of sync with `zhuye-protocol` | Compare `zhuye-agent/crates/protocol/protocol/src/{op.rs,event_msg/mod.rs}` and sync JSON fixtures |
| Missing stream text or dialogs after session switch | Background channel missed or `bind` omitted `pending_gates` | Inspect `stores/session/background_sessions.rs` and `services/sessions/bind.rs` |
| Dropped deltas under slow subscriber | Broadcast hit `RecvError::Lagged(n)` | Check `HostRuntime` `LagGap` handling and `SessionSeqTracker::observe` replay trigger |
| Submissions fail silently | Config parse failure or host degradation | Check `MinimalAgent::degraded_reason()` and `tracing` logs in `crates/desktop-host/src/state/` |

---

## 8. References

- Upstream protocol SSOT: `zhuye-agent/crates/protocol/protocol/src/{event.rs,event_msg/mod.rs,op.rs,item.rs,submission.rs}`
- Host service & domain layers: `crates/desktop-host/src/services/` (36 modules) and `crates/desktop-host/src/domain/`
- Embedded browser & remote extension IPC and Sidecars: `crates/browser-ipc/`, `crates/browser-host/`, `crates/remote-ipc/`, `crates/remote-host/`, `crates/desktop-host/src/remote_ext/`
- Headless bridge (test-only): `crates/desktop-host/examples/desktop_ipc_bridge/`
- GPUI reducer & runtime: `crates/gpui/src/stores/reducer.rs`, `crates/gpui/src/app/runtime.rs`
- Contract fixtures & parity checks: `tests/contracts/{events,ops,payloads,roundtrips}.json`, `tests/static/{event,op}-parity.mjs`
