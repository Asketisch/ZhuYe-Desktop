# Core Submodule (`zhuye-agent`) Upgrade Runbook

<p align="center">
  <a href="submodule-sync.md">中文</a> · <b>English</b>
</p>

> Standard procedure, compatibility checklist, and rollback steps for bumping the `zhuye-agent/` git submodule to a newer upstream [ZhuYe](https://github.com/Asketisch/ZhuYe) revision inside the pure-Rust workspace.
> Core submodule principles and data-directory invariants live in [SUBMODULE.md](../../SUBMODULE.md).

---

## 1. When to Upgrade

- Upstream `ZhuYe` cuts a new release (`v*`) or merges fixes affecting desktop behavior.
- `zhuye-protocol` adds `Op` / `EventMsg` / `RolloutRecord` variants or fields.
- `zhuye-session`, `zhuye-config`, `zhuye-plugin`, or `zhuye-llm` introduces new assembly hooks or config sections.

---

## 2. Pre-flight Checks

1. Verify `zhuye-agent` has a clean working tree and tracks the branch configured in `.gitmodules` (default `main`):

   ```bash
   git submodule status zhuye-agent
   git -C zhuye-agent status --short
   ```

2. Capture a clean local baseline:

   ```bash
   cargo check --workspace --all-targets
   bash tests/run_all.sh static
   ```

---

## 3. Standard Upgrade Flow

```bash
# 1. Pull latest upstream pointer
git submodule update --remote zhuye-agent

# 2. Review upstream diffs (focus on Cargo.toml, protocol, session, catalog.toml)
git diff --submodule zhuye-agent
git -C zhuye-agent diff --stat HEAD@{1}..HEAD -- Cargo.toml crates/protocol/ crates/runtime/session/ plugins/catalog.toml

# 3. Verify workspace dependency key parity
node tests/static/manifest-parity.mjs zhuye-agent/Cargo.toml Cargo.toml

# 4. Workspace build & Clippy checks
cargo check --workspace --all-targets
cargo clippy -p desktop-host -p gpui --all-targets

# 5. Run L1–L3 release gates
bash tests/run_all.sh static frontend backend
```

---

## 4. Compatibility Checklist

1. **Manifest & lint mirror (root `Cargo.toml`)**:
   - Mirror any added/updated upstream crates and external dependencies in root `[workspace.dependencies]` (including both `zhuye-*` aliases and un-prefixed crate keys) so `manifest-parity.mjs` stays green.
   - Mirror any changes to upstream `[workspace.lints.clippy]`.
2. **Protocol & GPUI reducer parity (`Op` / `EventMsg`)**:
   - New `EventMsg` variants: update `crates/gpui/src/stores/reducer.rs` (exhaustive match, no `_ =>`), `crates/gpui/src/stores/contract_tests.rs`, and `tests/contracts/events.json`.
   - New/changed `Op` variants: update `crates/desktop-host/src/services/`, `crates/desktop-host/examples/desktop_ipc_bridge/`, and `tests/contracts/ops.json`.
   - Verify with `node tests/static/event-parity.mjs` and `node tests/static/op-parity.mjs`.
3. **Session assembly & hot-reload diff**:
   - Compare `zhuye_session::{bootstrap_m4, apply_zhuye_config, apply_coordinator_from_config, default_runtime_plugins}` against `crates/desktop-host/src/state/{session_deps,thread_factory,exec_tools,plugins/}.rs`.
   - Register any newly read thread-startup config sections in `crates/desktop-host/src/state/reload.rs` (`thread_snapshot_changed`).
4. **Plugin catalog & brand assets**:
   - When `plugins/catalog.toml` or `res/{logo,clear-logo}.png` changes, run `bash scripts/gen-icons.sh --check` (regenerate with `bash scripts/gen-icons.sh` if stale) and check `services::plugins::upstream_catalog`.
5. **Docs & audit anchor**:
   - Update the `> 最近审计：submodule \`<sha>\`` anchor in `docs/architecture/capabilities.md` (checked by `tests/static/run.sh`) and keep [../architecture/capabilities.en.md](../architecture/capabilities.en.md) in sync.
   - Update [../architecture/protocol-bridge.en.md](../architecture/protocol-bridge.en.md), [../architecture/codebase-map.en.md](../architecture/codebase-map.en.md), and [changelog.md](changelog.md) (`## 未发布`) when contracts or capabilities change.
   - Confirm all submodule links in root [AGENTS.md](../../AGENTS.md) remain valid.

---

## 5. Common Failure Modes

| Symptom | Cause | Fix |
|---|---|---|
| `cargo metadata` or `manifest-parity.mjs` fails | Missing upstream dependency or crate key in root `Cargo.toml` | Mirror keys from `zhuye-agent/Cargo.toml` into root `[workspace.dependencies]` |
| `reducer.rs` fails to compile (`non-exhaustive patterns`) | New `EventMsg` variant added upstream | Add exhaustive arm in `crates/gpui/src/stores/reducer.rs` and update `events.json` |
| L1 static check fails on capabilities audit SHA | `capabilities.md` header anchor not updated | Audit changes and update `> 最近审计：submodule \`<7-char-sha>\`` |
| L1 check fails on uncommitted submodule state | Dirty `zhuye-agent/` tree or unpushed local patch | Upstream patches belong in `ZhuYe`; see `SUBMODULE.md` for temporary patch discipline |

---

## 6. Rollback

```bash
git submodule update --checkout zhuye-agent
# Or if the bump commit was already recorded:
git revert <bump-commit-sha>
git submodule update --init --recursive
cargo check --workspace --all-targets
```
