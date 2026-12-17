# Codebase Map (Task-Oriented)

<p align="center">
  <a href="codebase-map.md">中文</a> · <b>English</b>
</p>

The task-oriented navigation map for ZhuYe Desktop. Usage: **"To change X, edit Y."**

Related documents:

- Setup / build / release: [`README.en.md`](../../README.en.md)
- System architecture: [`architecture.en.md`](architecture.en.md)
- Protocol envelope & headless bridge: [`protocol-bridge.en.md`](protocol-bridge.en.md)
- Capability coverage matrix: [`capabilities.en.md`](capabilities.en.md)
- Changelog: [`../development/changelog.md`](../development/changelog.md)
- Repo agent contracts: [`AGENTS.md`](../../AGENTS.md)

---

## Change Flow

For end-to-end desktop feature work, follow the dependency flow top-to-bottom:

1. Upstream engine / protocol types: `zhuye-agent/crates/protocol/protocol/src/{event.rs,event_msg/mod.rs,op.rs,item.rs,submission.rs}` or `zhuye-*` core crates (commit in upstream ZhuYe repo, then bump submodule per [../development/submodule-sync.en.md](../development/submodule-sync.en.md))
2. UI-agnostic domain logic & host services: `crates/desktop-host/src/domain/<domain>.rs` → `crates/desktop-host/src/services/<domain>` (+ `crates/desktop-host/src/state/`)
3. Headless bridge test surface (when exposed to CLI/gateway E2E): `crates/desktop-host/examples/desktop_ipc_bridge/`
4. Embedded browser & remote extension protocols and Sidecars: `crates/browser-ipc/`, `crates/browser-host/`, `crates/remote-ipc/`, `crates/remote-host/`, and `crates/desktop-host/assets/plugins/remote-connect/` (standalone packages distributed via `Asketisch/ZhuYe-Plugins`)
5. Pure-Rust GPUI stores & event reducer: `crates/gpui/src/stores/{agent_store,agent_effects,reducer,background_sessions}.rs` + `crates/gpui/src/app/runtime.rs`
6. Pure-Rust GPUI native views & widgets: `crates/gpui/src/ui/<domain>/` & `crates/gpui/src/widgets/`

---

## To Change X, Edit Y

| Need | Primary files |
|---|---|
| Add a main navigation route / view page | `crates/gpui/src/ui/nav.rs`, `crates/gpui/src/ui/mod.rs` (`HarnessAppShell`), `crates/gpui/src/ui/<domain>/` |
| Add or modify a host service interface (35 modules) | `crates/desktop-host/src/services/mod.rs`, `crates/desktop-host/src/services/<domain>.rs` (or its submodule folder) |
| Add/modify `EventMsg` handling in UI (76 variants) | `crates/gpui/src/stores/reducer.rs`, `crates/gpui/src/stores/contract_tests.rs`, `tests/contracts/events.json` |
| Modify Composer input & `/`/`@`/`!` popovers | `crates/gpui/src/ui/input/` (`composer.rs`, `submit/slash_popup.rs`, `pickers/picker_popups.rs`, `pickers/prompt_picker_popup.rs`, etc.) |
| Modify chat rendering / thinking / tool groups / diff / turn deliverables | `crates/gpui/src/ui/conversation/` (`activity/mod.rs`, `messages/turn_changes.rs`), `crates/gpui/src/widgets/markdown/` |
| Change workbench shell (titlebar / sidebar / BottomDock / Inspector / 3D Silicon Die context map) | `crates/gpui/src/ui/mod.rs`, `crates/gpui/src/ui/harness/` (`inspector.rs`, `inspector_ctx*.rs`, `leaderboards*.rs`, `todo_capsule*.rs`) |
| Change approval / question / MCP elicitation / inline JSON edit / plan bar | `crates/gpui/src/ui/input/popovers.rs`, `crates/gpui/src/ui/conversation/{takeovers,takeover_question,takeover_elicitation}.rs` |
| Change session sidebar (pin / workspace folding / external import dialog) | `crates/gpui/src/ui/harness/{sidebar*,import_dialog*}.rs`, `crates/desktop-host/src/services/sessions/` |
| Change per-instance workspace & desktop preference state | `crates/desktop-host/src/workspace/` (`mod.rs`, `history.rs`, `desktop_prefs.rs`), `crates/desktop-host/src/services/workspaces/` |
| Change settings persistence, model groups, routing strategy & circuit breakers | `crates/gpui/src/ui/settings/` (`groups/`, `routing/`, `prompts_preview/`, `model_dialog/`, `sections/`), `crates/gpui/src/stores/preferences.rs`, `crates/desktop-host/src/services/{config,models,auth}/` |
| Change coding plan / quota failover & `smart-switch` | `crates/desktop-host/src/state/quota/`, `crates/desktop-host/src/state/reload.rs`, `crates/gpui/src/ui/knowledge/models_prompts/models_page.rs` |
| Change session assembly (M4 / sanitizer / coordinator) or hot-reload diff | `crates/desktop-host/src/state/{session_deps,thread_factory,reload}.rs` (assembly SSOT lives in `zhuye-agent/crates/runtime/session/`) |
| Change 23 bundled plugins, `PluginProfile`, `PluginUiHints` & candidate skill review | `crates/desktop-host/src/services/plugins/{bundled,bundled_catalog,ui_hints}.rs`, `crates/gpui/src/ui/knowledge/{plugin_profile_card,marketplace_candidates,marketplace_ops}.rs`, `crates/gpui/src/ui/telemetry/trace_page.rs` |
| Official Release binary plugins, local GGUF model, `code-search` & mirror acceleration | `crates/desktop-host/src/domain/download_mirrors.rs`, `crates/desktop-host/src/services/{download,skills_accel}.rs`, `crates/desktop-host/src/services/plugins/{upstream_catalog,release_catalog,release_installer,model_downloader,code_search,marketplace_ops}.rs`, `crates/gpui/src/ui/knowledge/{release_plugins_card,distill_model_box,code_search_card,marketplace_tab,marketplace_release_ops,plugin_config_form}.rs` |
| Change controlled browser, CEF OSR Sidecar & Playwright CLI integration | `crates/browser-ipc/`, `crates/browser-host/`, `crates/desktop-host/src/domain/browser/`, `crates/desktop-host/src/browser_backend/`, `crates/desktop-host/src/services/browser.rs`, `crates/gpui/src/stores/browser_store.rs`, `crates/gpui/src/widgets/browser/`, `crates/gpui/src/ui/workbench/browser_panel*.rs`, `crates/gpui/src/ui/knowledge/{browser_runtime_card,playwright_cli_card}.rs` |
| Change MCP / LSP lifecycle, plugin MCP runtime, PKCE OAuth or external tool registration | `crates/desktop-host/src/{mcp,mcp_tools,lsp_runtime}.rs`, `crates/desktop-host/src/state/plugins/mount.rs`, `crates/desktop-host/src/services/{mcp,mcp_oauth}.rs`, `crates/gpui/src/ui/knowledge/{mcp_page,mcp_oauth_ui}.rs` |
| Change `/btw` side-channel aside Q&A & `Arena` blind comparison | `crates/gpui/src/ui/connect/{side_channel_panel,arena_panel}.rs`, `crates/desktop-host/src/services/plugins/ui_hints.rs` |
| Change background memory consolidation | `crates/desktop-host/src/state/construct/memory_consolidation.rs` |
| Change runtime extension tools (`memory` / `preference` / `cron` / `queue`) | `crates/desktop-host/src/state/construct/exec_tools.rs` (logic SSOT in `zhuye-agent/crates/runtime/session/`), `crates/gpui/src/ui/knowledge/memory/memory_preferences.rs` |
| Change preference approval gate (accept / reject / forget) | `crates/desktop-host/src/services/preference.rs`, `crates/gpui/src/ui/knowledge/memory/{memory_preferences,memory_page}.rs` |
| Change OS sandbox, outbound domain allowlist & `.git` write protection | `crates/desktop-host/src/domain/sandbox.rs`, `crates/desktop-host/src/state/governance/{sandbox,sandbox_writable}.rs`、`crates/desktop-host/src/state/submit.rs`, `crates/desktop-host/src/services/connect/sandbox.rs`, `crates/gpui/src/ui/connect/sandbox_page.rs` |
| Change SSH remote sessions, Tailscale peer sharing, & `remote-connect` extension | `crates/remote-ipc/`, `crates/remote-host/`, `crates/desktop-host/assets/plugins/remote-connect/`, `crates/desktop-host/src/remote_ext/`, `crates/desktop-host/src/services/{plugins/remote_connect,connect/remote,connect/tailscale_mesh}.rs`, `crates/gpui/src/ui/knowledge/extensions/remote_connect_card.rs`, `crates/gpui/src/ui/connect/{remote_page,remote_ssh,remote_daemon,remote_tailscale_mesh,remote_tailscale_peer}.rs`, `crates/gpui/src/ui/harness/dialogs/{ssh_workspace*,tailscale_workspace*}.rs` |
| Add/remove command palette entries | `crates/gpui/src/ui/harness/{palette,palette_catalog}.rs` |
| Change Tasks / Subagents / Automation / Pipeline / Goals | `crates/gpui/src/ui/orchestration/`, `crates/desktop-host/src/services/orchestration/` |
| Change themes / design tokens | `crates/gpui/src/theme/{mod,tokens,ctx_palette}.rs`, `crates/gpui/src/ui/primitives.rs` |
| Add tray / menus / hotkeys / Dock badge / update check | `crates/gpui/src/os/`, `assets/`, `crates/desktop-host/src/services/maintenance.rs` |
| Change native widgets (Terminal / Browser / CodeDiff / Emblem) | `crates/gpui/src/widgets/{terminal,browser,code_diff,emblem,markdown}/` |
| Update bilingual copy (90 namespaces, 3,254 strings) | `crates/gpui/locales/strings.json`, `crates/gpui/src/i18n/` |
| Add a core crate dependency | Root `Cargo.toml` `[workspace.dependencies]` (mirror keys from `zhuye-agent/Cargo.toml`) |
| **Add pure-Rust GPUI headless UI & perf tests** | `crates/gpui/src/ui/tests.rs`, local `*_tests.rs` files, `crates/gpui/src/stores/contract_tests.rs`, `crates/gpui/src/perf_tests.rs` |
| **Add host or headless full-link integration tests** | `crates/desktop-host/tests/perf_budgets.rs`, `crates/desktop-host/examples/desktop_ipc_bridge/`, `tests/live/desktop_e2e_scenarios/` |
| **Modify release gates** | `tests/run_all.sh` + `tests/lib.sh` + `tests/{static,frontend,backend,artifact,e2e,live,e2e_gateway}/run.sh` + `tests/static/{analyze.mjs,doc-hygiene.mjs,baseline.json}` |
| **Modify coverage claims** | `tests/COVERAGE.md`, `tests/RUNTIME_COVERAGE.md` |

---

## Quick Runbook

```bash
cargo run -p gpui --bin zhuye-desktop            # Launch the pure-Rust GPUI desktop app
cargo check --workspace --all-targets            # Whole-workspace type and borrow checks
cargo test -p desktop-host                       # Domain layer + host tests
cargo test -p gpui --features test-support       # Headless GPUI frontend + frame-budget tests
bash scripts/build.sh                            # Native bundle (.app/.dmg / .deb / -setup.exe)
bash tests/run_all.sh static frontend backend    # Release gates (L1–L3)
bash tests/e2e_gateway/run.sh                    # Headless 36-scenario offline gateway gate
```
