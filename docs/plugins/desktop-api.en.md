# ZhuYe Desktop WASM Plugin API Guide (`zhuye:desktop@0.1.0`)

<p align="center">
  <a href="desktop-api.md">中文</a> · <b>English</b>
</p>

## Overview

Alongside the agent-level plugin system (`plugin.toml`), ZhuYe Desktop provides a **WebAssembly Component Model (WASI 0.2)** plugin API (`crates/plugin-api` + `crates/desktop-host/src/desktop_plugins/`):

- **Write in any language, ship one `.wasm` for all 5 platforms**: Rust, TypeScript (`componentize-js`), Python (`componentize-py`), Go (`tinygo`), C/C++, Zig, and MoonBit.
- **Two community tiers**:
  - **Tier 0 (Declarative Packs)**: `desktop.toml` + `themes/*.toml` / `locales/*.json` / static contributions — zero code execution, instant hot reload.
  - **Tier 1 (Sandboxed WASM Components)**: Implements `zhuye:desktop@0.1.0` with an empty `WasiCtx`, linear memory caps (32 MiB default, 128 MiB hard cap), tiered epoch timeouts (<= 100ms render/mention hot path, 2s view, 15s command), and a 3-strike circuit breaker.
- **First-party privilege boundary**: `remote-connect` and `browser-host` remain first-party privileged extensions for raw sockets/SSH and GPU rendering; arbitrary native binaries are not exposed to community packages.

## Layout

```text
my-plugin/
├── plugin.toml          # Existing agent manifest (skills / commands / hooks / wasm_tools)
├── desktop.toml         # Optional desktop manifest (api_version = 1, deny_unknown_fields)
├── plugin.wasm          # Single cross-platform WASM component (optional plugin.wasm.sig.json)
├── themes/*.toml        # Optional semantic color overrides
└── locales/*.json       # Optional community locale packs or overlays
```

## Contribution Points (`[contributes]`)

- `themes`: TOML semantic palette overrides (`#RGB`, `#RRGGBB`, `#RRGGBBAA`), falling back cleanly to Warm Graphite when removed.
- `locales`: Runtime BCP-47 locale packs and `ext:<plugin_id>:*` overlays.
- `views`: `sidebar`, `dock`, `inspector`, `settings`, `full_page`, `status_bar_left`, `status_bar_right`, `title_bar`.
- `commands`: Automatically surfaced in the `⌘K` Command Palette, status bar chips, keybindings, and deep links.
- `mentions`: Composer `@prefix` providers.
- `renderers`: `fence:<lang>` Markdown blocks, `tool_card`, `custom_card`, and `artifact`.
- `menus`, `keybindings` (`$ZHUYE_HOME/keymaps.json` overrides), `hotkeys`, and `uri_handlers` (`zhuye://ext/<plugin-id>/<path>`).

## Schema-Driven Native UI (`UiNode`)

Plugins return JSON matching `zhuye_plugin_api::UiNode` rendered natively by GPUI with `ZhuyeTheme` (budgeted at <= 2,000 nodes, depth <= 16, string <= 256 KiB, payload <= 1 MiB).

## Permissions & Trust

- **Low**: `ui_contribute`, `theme_apply`, `locale_overlay`, `storage_kv`, `notifications`, `events_read`
- **Medium**: `clipboard_read`, `clipboard_write`, `workspace_read`, `agent_read_state`, `deep_link_handle`, `global_hotkey`, `open_external_url`, `http_egress` (exact or subdomain allowlist; bare `*` forbidden)
- **High**: `workspace_write`, `agent_submit`, `secrets_vault`, `plugin_rpc`

Medium/high permissions and unsigned community `.wasm` components require explicit approval via the consent dialog. `secret_config_fields` are routed to `zhuye-secrets`.

## Starter Examples

See `examples/plugins/`:
- `theme-nord-demo/` (Tier 0 theme + Japanese locale pack)
- `quick-notes-rust/` (Rust WASM dock notes + status bar + KV)
- `csv-chart-ts/` (TypeScript `componentize-js` Markdown fence chart)
- `project-links-py/` (Python `componentize-py` `@links` mention provider)

## WIT Contract

- [desktop.wit](../../crates/desktop-host/src/desktop_plugins/wit/desktop.wit)
