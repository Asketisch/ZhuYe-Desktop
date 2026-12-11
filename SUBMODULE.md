# ZhuYe Agent Submodule 复用指南

本仓库(烛夜桌面端 ZhuYe)通过 **git submodule** 复用烛夜上游仓库（[ZhuYe](https://github.com/Asketisch/ZhuYe)）的核心 crate。本文件取代旧的 `vendor-sync.sh` 手动同步流程。

> 历史:本仓库之前用 `vendor/` 目录 + `scripts/vendor-sync.sh`(rsync 手动同步 21 个 crate)。该方式无版本指针、同步易漂移,已于本次重构迁移为 git submodule。

## 架构原理

```
ZhuYe Desktop (本仓库,workspace 消费端)
  ├─ crates/zhuye-desktop-host/ (纯 Rust 宿主与领域层,嵌入 zhuye_core::AgentThread)
  ├─ crates/zhuye-gpui/         (纯 Rust GPUI 原生前端)
  └─ zhuye-agent/               (submodule → ZhuYe 仓库)
       └─ crates/{protocol,abilities,resources,orchestration,integrations,runtime}/*
```

**关键约束**:Cargo 不支持嵌套 workspace。本仓库**不**把核心 crate 列入 `workspace.members`,而是用 `path` 依赖引用（`zhuye-core = { package = "core", path = "zhuye-agent/crates/runtime/core" }`，并镜像 `core = ...` 供内部 crate 继承）。

⚠️ 核心 crate 用 `workspace = true` 继承依赖,会解析到**本仓库**根 `workspace.dependencies`。因此 `[workspace.dependencies]` 必须完整声明核心 crate 引用的全部上游 crate 与外部依赖。

桌面端以 `zhuye_*` 直接导入上游 crate；**数据目录以 submodule 为准**：用户级 `$ZHUYE_HOME` > `$HOME/.zhuye`，工作区级 `<workspace>/.zhuye/`。没有兼容 feature，也不改环境变量。

`zhuye_config::paths`（submodule）是这条解析规则的唯一入口（`user_data_dir` / `user_data_path` / `project_data_dir`）。桌面自有状态文件必须经它取路径,不要再自拼目录名,否则 GUI 与 agent 会各自读写一套数据。

一处例外：会话 rollout 树走 `zhuye_rollout::path::default_base()`，它只认 `$HOME`（不读 `ZHUYE_HOME`）。因此**必须与 sessions 同树**的目录（归档 `sessions-archive`）从它的父目录派生，而不是走 `user_data_dir()`——设置了 `ZHUYE_HOME` 时两者不同根，归档会找不到会话。

## 日常操作

### 克隆(带 submodule)

```bash
git clone --recursive https://github.com/Asketisch/ZhuYe-Desktop.git
```

### 已克隆仓库初始化

```bash
git submodule update --init --recursive
```

### 升级核心到最新

```bash
git submodule update --remote zhuye-agent
git diff --submodule zhuye-agent
git add zhuye-agent
git commit -m "chore: bump zhuye-agent submodule"
```

### 本地联调核心改动

```bash
# 改核心 → push → 本仓库 pull
cd ../ZhuYe
# ... 改代码 ...
git push
cd ../ZhuYe-Desktop
git submodule update --remote zhuye-agent
```

### 升级核心后的适配检查

核心升级可能引入协议、公开 API 与装配面的变更。按以下顺序核对:

1. **清单奇偶**:`node tests/static/manifest-parity.mjs zhuye-agent/Cargo.toml Cargo.toml`
   —— 上游新增 crate 或外部依赖时,根 `[workspace.dependencies]` 必须同名同版本镜像
   (含 `zhuye-*` 的 path 项),否则 `cargo metadata` 对整个工作区报错。
2. **编译与测试**:`cargo check --workspace --all-targets` 之后再跑
   `cargo test -p zhuye-desktop-host` 与 `cargo test -p zhuye-gpui --features test-support`
   —— 协议变体的行为回归只在测试里暴露。
3. **协议面**:`EventMsg` 新增变体 → `crates/zhuye-gpui/src/stores/reducer.rs` 穷尽匹配补全,
   并同步 `tests/contracts/events.json`;`Op` 变体形态变更 → `tests/contracts/ops.json` 与
   `crates/zhuye-desktop-host/src/services/` 的提交封装。奇偶由
   `tests/static/{op,event}-parity.mjs` 校验。
4. **公开 API 删除**:`AgentDefinition` 字段变更 → `services/agents.rs`;
   `RolloutRecord` 新增变体 → `services/export.rs`。
5. **装配面(最易静默漂移)**:上游 headless 与库门面的会话装配以 `zhuye-session` 为单源。
   对照 `zhuye_session::{bootstrap_m4, apply_zhuye_config, apply_coordinator_from_config, build_sanitizer}`
   与桌面 `crates/zhuye-desktop-host/src/state/{session_deps,thread_factory}.rs`:上游新增装配项时
   桌面同步接入;线程构造期新读取的配置段登记进 `state/reload.rs` 的
   `thread_snapshot_changed`。宿主侧引导(MCP / LSP / 后台任务 / 外部工具注册)
   没有共享单源,以 exec `bootstrap.rs` / `headless.rs` 主流程为对照:逐项核对
   `crates/zhuye-desktop-host/src/{mcp,mcp_tools,lsp_runtime}.rs` 与
   `state/{install,subagents}.rs` 的注册入口(外部工具须走带权限 floor 的
   入口、MCP 工具来源为 `ToolSource::Mcp`)、兜底 TTL 与后台任务。对照结论记入
   `docs/capabilities.md`。
6. **能力矩阵锚行**:`docs/capabilities.md` 文首「最近审计」必须更新到新 sha
   (`tests/static/run.sh` 比对 submodule 指针),并复核根 `AGENTS.md`
   「上游 submodule 体系索引」各链接仍存在。

## 当前 submodule 指针

```bash
git submodule status zhuye-agent
```

submodule 当前跟踪 ZhuYe 的 **`main`** 分支(`.gitmodules` 的
`branch = main`;`git submodule update --remote` 拉取其最新提交)。
历史上桌面端曾跟随 develop(v1.x 可靠性批次先经 develop 合入),现
已切回 main 线提线。如需改跟 develop:

```bash
git config -f .gitmodules submodule.zhuye-agent.branch develop
git submodule update --remote zhuye-agent
```

### 本地直接改 submodule（临时通道）

默认约定是「上游仓库改 → push → 指针前移」；但体验修复偶尔需要**立即**
动引擎（桌面不想等上游发版）。此时可直接在 `zhuye-agent/` 内改代码并
在 submodule 内 commit，再回父仓 `git add zhuye-agent` 前移指针：

```bash
cd zhuye-agent
# ... 改 crates/** ...
git checkout -b desktop-patches   # 别直接压在 main 上
git add -A && git commit -m "feat(hooks): ..."
cd ..
git add zhuye-agent
git commit -m "chore(submodule): 指针前移 —— <摘要>"
```

⚠️ **风险与纪律**：

- 本地补丁**未经上游仓库评审**，`git submodule update --remote` 拉取
  上游新提交时若历史分叉会被拒绝（non-fast-forward），补丁不会静默
  丢失，但需要手工 rebase 回上游分支后再前移指针。
- 补丁必须同步回上游（PR 到 ZhuYe 仓库），否则桌面会长期背着分叉的
  引擎；`docs/plans/protocol-upstream.md` 是登记这些落差的账本。
- L1 静态门禁的「submodule 指针已提交」检查：submodule 工作树一旦有
  未提交改动即红 —— 发布前必须完成上面的 commit + 指针前移。

## 旧 vendor 模式迁移记录

本次迁移(vendor → submodule)顺带修复的版本漂移:
- 移除 `zhuye-async-graph` 死声明(该 crate 在 ZhuYe 已不存在)
- `Op::Interrupt` 升级为 struct variant `{ child_id }`
- `Op::PlanApproval` 字段 `decision` → `choice`(类型 `PlanApprovalChoice`)
- `EventMsg` 新增 `PlanStep` / `PluginLoaded` / `QuotaExhausted`
- `AgentDefinition` 移除 `max_result_chars` 字段
