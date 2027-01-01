# crates/desktop-host/src/domain/ —— UI 无关领域服务子域

> **何时读我**：新增或修改 UI 无关领域服务（`media` / `pipeline` / `traces` / `stats` / `tailscale` / `discussion` / `sandbox` / `worktree` / `git_branch` / `prompt_env` / `recall_hook`）前读我；「重叠实现是否收敛上游」的判定流程只在本篇。

## 子区定位

本目录承载原独立 `app-core/`（`zhuye-app-core`）并入 `desktop-host` 后的 UI 无关领域逻辑：与桌面并发调度/宿主生命周期解耦，供同 crate 的 `state/`、`media_backend.rs`、`services/*` 调用。`mod.rs` 启用 `#![deny(missing_docs)]`。

## 子区速览

| 模块（`src/domain/`） | 一句话职责 | 备注 |
|---|---|---|
| `config_health.rs` | 配置健康问题代码与级别（模型组口径：没有活跃组 / 活跃组无凭据 → `no-provider`） | 供 `services::runtime_status` 返回 |
| `codec.rs` | Base64 纯 Rust 编解码原语 | 供 `session_import`、`services::agent` 复用 |
| `browser/` | 受控浏览器纯领域核心（`tab` 多标签与 Parked 生命周期 / `lease` 租约与 `USER_TAKEOVER`・`USER_STOP` / `policy` URL・下载・敏感目录上传拦截策略 / `snapshot` 可及性树与 `[ref=eN]` / `frame` 零 Base64 帧 / `runtime_manifest` 按「环境变量 → 应用内置目录（`ZhuyeBrowserHost.app/Contents/Frameworks` 与 `<exe_dir>/cef`）→ 开发构建 `target/*/build/cef-dll-sys[-*|<hash>]/out`」三级定位 CEF OSR Sidecar 与 `runtime-meta.json` 探测 `bundled`・`cef_osr_enabled` 状态 / `playwright_cli` `@playwright/cli` 运行时与内核探测及安全参数校验） | 再导出 `zhuye_browser_ipc`；供 `browser_backend` 与 `services::browser` 消费 |
| `download_mirrors.rs` | 多路镜像加速抽象核心（`MirrorMode::{AutoFailover, DirectFirst, CustomOnly}`、`DownloadAccelerationOptions`、`GITHUB_PROXY_ENV`、`resolve_github_api_candidates_with_mode` 对 REST API/Atom 自动跳过仅资产源并首选 `gh-proxy.com`、HuggingFace 镜像候选生成器与平台目标 triple 映射） | 供 `browser::runtime_manifest`、`browser_backend`、`services::download`、`services::maintenance`、`services::plugins` 与 `services::skills_accel` 复用 |
| `session_import/` | 外部 Agent 会话（`claude_code` / `"codex"` / 原生 JSONL）发现、解析（复用 `session_title::TitleScanState` 与 `collapse_and_truncate`，无用户文本时回退助手正文/思考/压缩摘要生成预览与标题）、IR 转换与脱敏原子落盘（`model` / `helpers` / `claude_code` / `codex` / `convert` / `writer` / `goal_recovery` / `mod`）；其中 `goal_recovery::extract_legacy_goal_from_records` 支持从早期 `[goal continuation]` `<objective>` 与 `/goal` 原文提取可恢复目标 | 由 `services::sessions::{import, goal_sidecar}` 暴露；桌面原生重建（上游已下线） |
| `session_import/session_title.rs`（+ `session_import/session_title_tests.rs`） | `RolloutRecord` 流式标题状态机 `TitleScanState`（支持首条有效 user 消息即提前终止扫描与唯一 turn 计数）、`<thinking>`/`<system-reminder>` 与历史 `/goal` 自动续跑文本剥离/`is_legacy_goal_continuation` 判定、及 `collapse_and_truncate` 文本折叠截断 | 统一 `services::sessions::titles`、`session_import::convert` 与前端 `replay` 过滤语义 |
| `media.rs`（+ `media_tests.rs`） | Media Studio / Computer Use 的 trait + enum 抽象层 | 真实实现落 `crate::media_backend` |
| `orchestration/pipeline.rs` | DAG 流水线（GUI 对应 CLI `zhuye pipeline`） | |
| `insights/`（`traces.rs` / `stats.rs` / `leaderboards.rs`） | LLM 调用记录、会话统计与模型榜单领域计算 | [insights/AGENTS.md](insights/AGENTS.md) |
| `kms/` | 本地知识库自宿主领域核心（`WikiInfo` / `Page` / `SearchResult` / `DreamResult` / `KmsError` / `KnowledgeManager`，Unix `rustix` openat 路径守卫与 Windows 重解析点守护） | — |
| `orchestration/discussion.rs`（+ `orchestration/discussion_events.rs`，`pub(crate)`） | 多 agent 讨论编排（GUI 对应 CLI `zhuye discussion`） | |
| `submodule_cli.rs` | 编译期嵌入 `zhuye-agent/Cargo.toml` 版本 SSOT（`upstream_submodule_version`）、6 大系统架构产物 triple 映射、`--version` 兼容性解析、`CliPinPolicy` 与 `BootstrapStrategy` | 供 `state::remote`、`services::connect::local_cli` 与 UI 消费 |
| `tailscale_tests.rs` | Tailscale 扩展契约与 IP/拓扑解析回归测试（运行期 Tailscale CLI / WHOIS / P2P 鉴权实现已迁出至独立扩展 `crates/remote-host/`） | 与 `remote_ext/` 契约对齐 |
| `submodule_cli_archive.rs` | 上游 CLI 压缩包解压与 SHA256 校验辅助 | 由 `submodule_cli.rs` 调用 |
| `sandbox.rs` | OS 沙箱桌面侧胶水（解析收编上游 `zhuye_sandbox`；`sandbox_policy_for_turn` 决定 `FullAccess` 且未锁 `protect_git` 时下发 `SandboxPolicy::FullAccess`） | |
| `prompt_env.rs` | 内置上下文注入 hooks：`AgentsMdHook` + `EnvContextHook`；`state::thread_factory` 注册 | AGENTS.md 上限由桌面偏好 `agents_md_max_bytes` 注入 |
| `recall_hook.rs` | `CrossSessionRecallHook`：每轮 `UserPromptSubmit` 按 BM25 召回其他会话笔记（sqlite 后端按工作区过滤） | 与 `zhuye-exec::builtin_hooks` 同源但剥离 CLI 依赖 |
| `worktree.rs` | git worktree 域服务：`worktree_list/add/remove/prune` + `WorktreeInfo`，判脏经带 `CREATE_NO_WINDOW` 的 `run_git(..., &["status", "--porcelain"])` | 由 `services::git` 调用 |
| `git_branch.rs` | git 本地分支域服务：`branch_list` + `branch_checkout` + `BranchInfo` | 由 `services::git` 调用 |
| `insights/leaderboards.rs`（+ `insights/leaderboards_tests.rs`） | LLM 模型榜单纯领域计算：Top 50 截断、加权成本、`log(1+cost)` 坐标边界、Pareto 最优前沿、`unified_models`/`manifest` 字节解析校验与快照组装 `build_snapshot` | 由 `services::leaderboards` 暴露；对齐 `ZhuYe-Pages` / `LLMLeaderboards` |
| `activity.rs` | activity 审计：实现已收编上游 `zhuye_telemetry`，本地仅留共享句柄与再导出 | |

## 层通用规则

1. **重叠收敛判定（本篇独有）**：动笔前先查上游是否已有同类能力——已收敛对应关系：`actor` / `squad` → `zhuye-task`、`autopilot` → `zhuye-stream`、`pricing` → `zhuye-llm`、`activity` 实体 → `zhuye-telemetry`、`side-channel` → `zhuye-core`、`paths` → `zhuye-config::paths`、`sandbox` 解析 → `zhuye-sandbox`、会话级装配（`M4Deps` / 脱敏器 / coordinator）→ `zhuye-session`、配额 tracker 构建与配置差异判定 → `zhuye-config`（`ZhuyeConfig::build_quota_tracker` / `ZhuyeConfig::diff`）。`kms` 已自宿主于 `domain/kms/`（仅保留 `desktop-host` 内核实现）。上游仍保留的，本目录只放桌面装配胶水。
2. **新增领域服务三段落点**：`crates/desktop-host/src/domain/<domain>.rs` → `crates/desktop-host/src/services/<domain>.rs`（公开托管函数） → `crates/gpui/src/ui/` 或 `stores/` 消费；完整同步链按根 [../../../../AGENTS.md](../../../../AGENTS.md)「开发流程检查表」执行。
3. 本目录不反向依赖 `crate::state`、`crate::services` 或任何 GUI 框架（`gpui` / `gpui-kit`）；公开项必须有 doc 注释（`deny(missing_docs)`）。
4. 上游能力缺口先补 ZhuYe 仓库再升 submodule，不在本目录造平行实现。
5. 数据目录路径只经 `zhuye_config::paths`（归档目录从 `zhuye_rollout::path::default_base()` 派生），不自拼目录名。

## 子目录路由

| 子目录 | 职责 | 读哪篇 |
|---|---|---|
| `insights/` | 只读查询与榜单领域计算 | [insights/AGENTS.md](insights/AGENTS.md) |
| `orchestration/` | 多 Agent 编排领域 | [orchestration/AGENTS.md](orchestration/AGENTS.md) |

## 深入阅读

- 可靠性选择器 `tests/verification/reliability.json` 的 `REL-DT-007` 覆盖本目录；改 `domain/**` 会追加宿主单测与网关全链路检查
- [../../AGENTS.md](../../AGENTS.md) — `desktop-host` 层契约
- [../../../../SUBMODULE.md](../../../../SUBMODULE.md) — submodule 升级流程
- [../../../../docs/architecture/codebase-map.md](../../../../docs/architecture/codebase-map.md) — 面向任务的代码地图
