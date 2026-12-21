# docs/ —— 正式文档目录

**何时读我**：要新建、调整或修改 `docs/` 下任何文档前；要找某主题的正式说明时。

本目录是**用户面与贡献者面的正式文档**（区别于仓库各级 `AGENTS.md` —— 那是给 agent 的操作契约，这里是给人读的系统说明与规划）。总入口在根 [README.md](../README.md)（英文版 [README.en.md](../README.en.md)）；系统架构总览见 [architecture/architecture.md](architecture/architecture.md)。

## 主题 × 语言对照（14 主题）

| 分组目录 | 主题 | 中文 | 英文 |
|---|---|---|---|
| `architecture/` | 架构总览 | [architecture.md](architecture/architecture.md) | [architecture.en.md](architecture/architecture.en.md) |
| `architecture/` | 协议桥与宿主调用面 | [protocol-bridge.md](architecture/protocol-bridge.md) | [protocol-bridge.en.md](architecture/protocol-bridge.en.md) |
| `architecture/` | 核心能力 → 桌面覆盖矩阵 | [capabilities.md](architecture/capabilities.md) | [capabilities.en.md](architecture/capabilities.en.md) |
| `architecture/` | 代码库地图（任务导向） | [codebase-map.md](architecture/codebase-map.md) | [codebase-map.en.md](architecture/codebase-map.en.md) |
| `guides/` | 桌面用户指南 | [user-guide.md](guides/user-guide.md) | [user-guide.en.md](guides/user-guide.en.md) |
| `guides/` | 免费与本地模型实践测试 | [free-model-practice.md](guides/free-model-practice.md) | [free-model-practice.en.md](guides/free-model-practice.en.md) |
| `development/` | 核心子模块升级手册 | [submodule-sync.md](development/submodule-sync.md) | [submodule-sync.en.md](development/submodule-sync.en.md) |
| `development/` | 版本更新日志（单语 SSOT） | [changelog.md](development/changelog.md) | —（版本流水由 `create_tag.sh` 单源转正） |
| `plans/` | 内置浏览器控制 | [browser-control.md](plans/browser-control.md) | [browser-control.en.md](plans/browser-control.en.md) |
| `plans/` | 应用自更新（OTA 热更新） | [hot-update.md](plans/hot-update.md) | [hot-update.en.md](plans/hot-update.en.md) |
| `plans/` | SSH 远程开发 | [ssh-remote.md](plans/ssh-remote.md) | [ssh-remote.en.md](plans/ssh-remote.en.md) |
| `plans/` | 协议上游升级与 Roadmap | [protocol-upstream.md](plans/protocol-upstream.md) | [protocol-upstream.en.md](plans/protocol-upstream.en.md) |
| `plans/` | 远程守护进程与移动端蓝图 | [remote-daemon.md](plans/remote-daemon.md) | [remote-daemon.en.md](plans/remote-daemon.en.md) |
| `plugins/` | 桌面端 WASM 插件 API 指南 | [desktop-api.md](plugins/desktop-api.md) | [desktop-api.en.md](plugins/desktop-api.en.md) |

## 约定与硬约束

- **双语同步**：除 [development/changelog.md](development/changelog.md) 外，每个主题必须同时维护 `.md` 与 `.en.md` 两份；改其一必须同步另一份，且**英文文档互链必须指向 `.en.md`**（有英文版时不得指向中文 `.md`），也不得在英文锚点中使用中文标题片段。
- **链接用相对路径**：统一使用相对路径（如 `architecture.md`、`../guides/user-guide.md`、`../../README.md`），不用仓库根路径。
- **五组两级子目录结构**：本目录按受众与职能分为 `architecture/`、`guides/`、`development/`、`plans/`、`plugins/` 五个子目录，`docs/AGENTS.md` 留在根目录作总导航。增删或移动文件时须同步根 `README(.en).md`、`AGENTS.md`、本表及既有引用。
- **静态门禁（L1 / `docs-gate.yml`）**：
  - [../tests/static/doc-hygiene.mjs](../tests/static/doc-hygiene.mjs) 校验现状文档无已退役技术栈过期措辞、全部相对链接有效、`docs/AGENTS.md` 全量登记无孤儿文件、英文版互链规范；
  - [../tests/static/run.sh](../tests/static/run.sh) 校验 `architecture/capabilities.md` 头部 `> 最近审计：submodule \`<sha>\`` 与 `zhuye-agent` 指针一致、`development/changelog.md` 覆盖根 `Cargo.toml` 当前版本，以及核心文档齐备；
  - [../.github/workflows/docs-gate.yml](../.github/workflows/docs-gate.yml) 仅在 main push 自动运行（其余分支与 PR 不自动触发，可经 `workflow_dispatch` 手动触发），常驻运行 `bash tests/run_all.sh static`。
- **行号会漂移**：引用代码位置时优先写「文件路径 + 符号名」，少写硬编码行号。

## 禁止事项

- 不在文档里写真实密钥或凭据。
- 不将尚未实现的特性写为已上线功能；规划类与未落地路线统一放入 `plans/` 并在文首诚实标注「已实现地基」与「待办 / 规划」。
- 不把各级 `AGENTS.md` 的操作契约全文复制进来 —— 两套体系各管各的，交叉用链接。
- 不在文档中引入已退役的 Tauri / React / `src-tauri/` / `app-core/` / 竞品对比作为现行描述。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) —— 仓库根篇（分层体系导航、架构红线、开发流程检查表）
- [../tests/AGENTS.md](../tests/AGENTS.md) —— 发布门禁分层与应用级测试
- [../SUBMODULE.md](../SUBMODULE.md) —— `zhuye-agent` 核心子模块复用与升级机制
- [../zhuye-agent/docs/AGENTS.md](../zhuye-agent/docs/AGENTS.md) —— 上游核心框架文档目录（只读镜像）
