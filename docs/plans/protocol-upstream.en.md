# Protocol Upstream Evolution & Roadmap

<p align="center">
  <a href="protocol-upstream.md">中文</a> · <b>English</b>
</p>

> **Scope**: This ledger tracks the reliability pillars, governance capabilities, smart-switch enhancements, and upcoming protocol roadmap pulled from the `zhuye-agent` submodule (`zhuye-protocol` / `zhuye-core` / `zhuye-tools` / `zhuye-llm`) into ZhuYe Desktop. Desktop follows a pure-Rust architecture ("type-safe host APIs + direct `EventMsg` stream + rollout replay + sequence-gap reconciliation") without introducing extra multi-layer projection RPC gateways.

## 1. Shipped (Batch 1: Reliability Three Pillars)

### Pillar 1: Engine-Owned Gate Truth

| Capability | Engine & Desktop Implementation |
|---|---|
| Authoritative pending state | `PendingRegistry` snapshot rows maintained alongside `ApprovalGate` waiters in `zhuye-tools` (shared across parent and child agents) |
| Host query | `AgentThread::pending_interactions()` delivered to GPUI via `BindOut.pending_gates` in `crates/desktop-host/src/services/sessions/bind.rs` |
| UI hydration & single reducer | `PendingInteraction.payload` mirrors corresponding `EventMsg` payloads; `crates/gpui/src/stores/pending_gates.rs` (`gates_to_synthetic_events`, `filter_stale_plan_request_gates`) and `AgentStore::apply_pending_gates` hydrate snapshots through the single `reduce_event` path (deduplicated by `request_id`) |
| Resolution broadcast | `EventMsg::InteractionResolved` broadcasts across answer, TTL expiration, cancellation, interrupt, or closed channel so the UI clears stale gates cleanly |
| Audit & TTL sweep | `RolloutRecord::{InteractionRequest, InteractionResolution}` persist for audit without ghost-replaying on resume; TTL sweeps remove entries first, deliver Deny, and broadcast `InteractionResolved(Expired)` |

### Pillar 2: Event Sequencing & Gap Detection

- **Sequence assignment**: `Event.seq` (`#[serde(default)]`) increments monotonically per session at the `submission_loop` fan-out boundary; per-turn exclusive streams bypass sequence-gap checks.
- **GPUI convergence**: `crates/gpui/src/stores/event_gap.rs` (`HostEventGap` control channel outside `EventMsg`) and `AgentStore` detect foreground gaps or broadcast `Lagged(n)`, triggering incremental/replay convergence for the foreground session or projection refresh for background sessions.

### Pillar 3: Context Composition Breakdown

- **Telemetry event**: `EventMsg::ContextComposition` emits estimated token buckets (`system_prompt / memory / skills / tool_schemas / mcp_tools / messages`) after `model_call` prompt assembly and suppresses redundant emits when the composition fingerprint is unchanged.
- **GPUI consumption**: `crates/gpui/src/ui/harness/inspector/inspector_ctx*.rs` (`render_inspector_context_card`, waffle composition chart, and interactive 3D `SiliconDieView`) visualize per-turn and session context composition.

## 2. Shipped (Batch 2: v1.x Reliability & Governance)

- **Stream anchor recovery events**: `stream_recovery_started / anchor_selected / tail_discarded / retry_started` resume streams from safe anchors while persisting `RolloutRecord::StreamRecoveryDiscarded`; GPUI surfaces explicit toasts on `stream_recovery_started` and handles the remaining variants explicitly in the exhaustive reducer.
- **Protocol bounds**: `MAX_STEER_INPUT_BYTES` caps `Op::Steer` payloads, rejecting oversized input with `steer_input_too_large`.
- **Governance & cache events**: `cache_warming`, `RolloutRecord::PromptSnapshot`, `InputDisposition` conservation ledger, `ResultBudget` (`emit_locator` spill files), `LoopGuard`, and `rapid-refill` circuit breaking are active across engine and host; see [../architecture/capabilities.en.md](../architecture/capabilities.en.md) and [../architecture/protocol-bridge.en.md](../architecture/protocol-bridge.en.md) §3.14.

## 3. Shipped (Batch 3: Smart Switch & Auth Hardening)

- **Billing/exhaustion classification**: `zhuye-llm` classifies provider billing/quota exhaustion errors into `RetryAction::QuotaExhausted` and the `quota_exhausted` outcome code.
- **Wallet & quota aggregation**: multi-provider wallet/plan quota polling aggregates via `QuotaSnapshot` in `services::quota` and renders balances and cooldown timers in Settings and Models views.
- **Smart-switch orchestrator**: the gated bundled plugin `smart-switch` is enabled by default alongside `[[model_group]]` failover and `RoutingEventKind::group_drained`.
- **Upstream sync & patch closure**: Engine upgrades track the submodule via [../development/submodule-sync.en.md](../development/submodule-sync.en.md) and [../../SUBMODULE.md](../../SUBMODULE.md); the reliability and UX fixes previously held on `desktop-patches` (`zhuye-rollout` lossless segment retention, `GoalController::from_state` / `GoalModePlugin::with_initial_state` state restoration, `FullAccess` git push credential env handling, and `AgentThread::has_active_turns`) have been audited, fixed, and merged into upstream `main` (`190fef4`), and the `desktop-patches` branch was retired; it is now recreated temporarily to hold the MCP tool-name normalization patch `aa4bbdc7` (pending upstream PR), so rebase before running `git submodule update --remote`.

## 4. Roadmap & Upstream Alignment

`zhuye-protocol` currently holds **`Op` (46 variants) / `EventMsg` (76 variants)** (upstream commit `507ee71b`).

Landed upstream and wired in Desktop:
- **Hook execution lifecycle events**: `hook_started / hook_finished` (consumed by GPUI `reducer.rs` with structured diagnostic logs).
- **Model-generated session titles & rename `Op`**: `Op::RenameSession` / `EventMsg::SessionTitleUpdated` (GPUI refreshes the sidebar; host-side rename will migrate to `Op::RenameSession`).
- **Steer queue visibility events**: `steer_queued / steer_drained` (consumed in GPUI).
- **Numeric `PROTOCOL_VERSION` constant**: `zhuye_protocol::PROTOCOL_VERSION = 1` (provided by `SessionConfigured.protocol_version`; pending explicit host/remote-bridge handshake validation).
- **Turn-boundary fork**: `Op::ForkAtTurn` / `EventMsg::SessionForked` (GPUI refreshes sessions and surfaces a toast).

Remaining items:
1. **Cross-process gate resumption**: restore live pending-interaction waiters after process restart rather than treating persisted `InteractionRequest` rows as audit-only.
2. **Forward-tolerant unknown `EventMsg` decoding in Rust**: add an untagged fallback or tolerant envelope decoder so older clients do not drop turns on newer event variants.
3. **Host `Op` convergence & handshake check**: switch active-session rename/fork to `Op::RenameSession` / `Op::ForkAtTurn` and validate `PROTOCOL_VERSION` during host and `remote-host` handshakes.
4. **Upstream the MCP tool-name normalization patch**: desktop `desktop-patches` `aa4bbdc7` (normalizes MCP tool full names to `^[A-Za-z0-9_-]{1,64}$`, fixing HTTP 400 rejection by strict Anthropic-compatible endpoints when plugin `plugin:<id>:<server>` tool names contain `:`/`@`) awaits a PR to upstream `ZhuYe` and local fork cleanup.

## 5. Explicitly Rejected Directions

- **Heavy server-side projection gateway**: Desktop retains direct in-process typed calls + `Event.seq` verification + rollout replay instead of maintaining a parallel snapshot/delta projection server.
- **Engine-coupled countdown auto-resolution UI**: fail-closed TTL expiration + `InteractionResolved` broadcasts prevent hung gates cleanly without embedding countdown UI state machines inside the engine.
