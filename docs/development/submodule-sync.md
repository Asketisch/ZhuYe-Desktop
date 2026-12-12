# 核心子模块（`zhuye-agent`）升级手册

<p align="center">
  <b>中文</b> · <a href="submodule-sync.en.md">English</a>
</p>

> 本手册记录在纯 Rust 工作区中升级 `zhuye-agent/` git submodule 到上游 [ZhuYe](https://github.com/Asketisch/ZhuYe) 新版本的标准流程、适配检查与回滚步骤。
> 核心原理与数据目录红线见根 [SUBMODULE.md](../../SUBMODULE.md)。

---

## 1. 何时升级

- 上游 `ZhuYe` 发布新版本（`v*`）或合入影响桌面端行为的关键修复。
- `zhuye-protocol` 新增 `Op` / `EventMsg` / `RolloutRecord` 变体或字段。
- `zhuye-session`、`zhuye-config`、`zhuye-plugin` 或 `zhuye-llm` 新增桌面宿主需对齐的装配项或配置段。

---

## 2. 升级前基线检查

1. 确认 `zhuye-agent` 工作树干净（无未提交本地修改），默认跟踪 `.gitmodules` 指定的 `main` 分支：

   ```bash
   git submodule status zhuye-agent
   git -C zhuye-agent status --short
   ```

2. 记录升级前工作区基线：

   ```bash
   cargo check --workspace --all-targets
   bash tests/run_all.sh static
   ```

---

## 3. 标准升级流程

```bash
# 1. 拉取上游最新指针
git submodule update --remote zhuye-agent

# 2. 审查上游改动（重点看 Cargo.toml、protocol 与 zhuye-session）
git diff --submodule zhuye-agent
git -C zhuye-agent diff --stat HEAD@{1}..HEAD -- Cargo.toml crates/protocol/ crates/runtime/session/ plugins/catalog.toml

# 3. 校验跨 workspace 依赖与继承键奇偶
node tests/static/manifest-parity.mjs zhuye-agent/Cargo.toml Cargo.toml

# 4. 全工作区编译与 Clippy 检查
cargo check --workspace --all-targets
cargo clippy -p desktop-host -p gpui --all-targets

# 5. 运行静/前/后端门禁
bash tests/run_all.sh static frontend backend
```

---

## 4. 逐项适配核对清单

核心升级后按以下顺序完成桌面端适配（对应细节见 [SUBMODULE.md](../../SUBMODULE.md)「升级核心后的适配检查」）：

1. **依赖清单与 Lint 镜像（根 `Cargo.toml`）**：
   - 上游新增/删除 crate 或修改外部依赖版本时，同步更新根 `Cargo.toml` 的 `[workspace.dependencies]`（包含 `zhuye-*` 别名与裸包名双键映射），确保 `manifest-parity.mjs` 通过。
   - 若上游调整了 `[workspace.lints.clippy]` 宽松清单，同步镜像至根 `Cargo.toml`。
2. **协议契约与 GPUI 归约器（`Op` / `EventMsg`）**：
   - `EventMsg` 新增变体：`crates/gpui/src/stores/reducer.rs`（穷尽匹配无 `_ =>`）+ `crates/gpui/src/stores/contract_tests.rs` + `tests/contracts/events.json`。
   - `Op` 新增或调整变体：`crates/desktop-host/src/services/` 封装 + `crates/desktop-host/examples/desktop_ipc_bridge/` + `tests/contracts/ops.json`。
   - 运行 `node tests/static/event-parity.mjs` 与 `node tests/static/op-parity.mjs` 确认三方奇偶全绿。
3. **会话装配与配置热重载（最易静默漂移）**：
   - 对照 `zhuye_session::{bootstrap_m4, apply_zhuye_config, apply_coordinator_from_config, default_runtime_plugins}` 与 `crates/desktop-host/src/state/{session_deps,thread_factory,exec_tools,plugins/}.rs`。
   - 上游新增 `ConfigSection` 或线程构造期读取的新配置段时，同步登记进 `crates/desktop-host/src/state/reload.rs` 的 `thread_snapshot_changed` 或热重载分派。
4. **插件目录与资源**：
   - 上游修改 `plugins/catalog.toml` 或 `res/{logo,clear-logo}.png` 时，运行 `bash scripts/gen-icons.sh --check` 检查图标新鲜度（必要时重跑 `bash scripts/gen-icons.sh`），并复核 `services::plugins::upstream_catalog`。
5. **文档与审计锚更新**：
   - 同步更新 [../architecture/capabilities.md](../architecture/capabilities.md) 顶部的 `> 最近审计：submodule \`<sha>\`` 锚行（及英文版 [../architecture/capabilities.en.md](../architecture/capabilities.en.md)）；
   - 如有协议或服务接口变化，同步更新 [../architecture/protocol-bridge.md](../architecture/protocol-bridge.md)（及 `.en.md`）、[../architecture/codebase-map.md](../architecture/codebase-map.md)（及 `.en.md`）与 [changelog.md](changelog.md)「未发布」段；
   - 确认根 [AGENTS.md](../../AGENTS.md)「上游 submodule 体系索引」各链接依然有效。

---

## 5. 常见问题排查

| 症状 | 原因 | 修复 |
|---|---|---|
| `cargo metadata` 或 `manifest-parity.mjs` 报错 | 上游新增依赖或 crate 未在根 `Cargo.toml` 镜像 | 参照 `zhuye-agent/Cargo.toml` 补全根 `[workspace.dependencies]` |
| `reducer.rs` 编译报 `non-exhaustive patterns` | `zhuye-protocol` 新增了 `EventMsg` 变体 | 在 `crates/gpui/src/stores/reducer.rs` 补全分支，并同步 `events.json` |
| L1 静态门禁报「能力矩阵与 submodule 版本一致」失败 | `capabilities.md` 首部审计 sha 未更新 | 完成能力核对后更新 `> 最近审计：submodule \`<7位sha>\`` |
| L1 门禁报「submodule 指针已提交」失败 | `zhuye-agent/` 内存在未提交或未前移指针的改动 | 核心改动应提交至上游；临时桌面补丁见 `SUBMODULE.md`「本地直接改 submodule」 |

---

## 6. 回滚

```bash
git submodule update --checkout zhuye-agent
# 若已提交指针升级：
git revert <bump-commit-sha>
git submodule update --init --recursive
cargo check --workspace --all-targets
```
