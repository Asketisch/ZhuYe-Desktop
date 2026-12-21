# 烛夜桌面端 WASM 插件 API 指南（`zhuye:desktop@0.1.0`）

<p align="center">
  <b>中文</b> · <a href="desktop-api.en.md">English</a>
</p>

## 概览

在 Agent 层插件（`plugin.toml`）之外，烛夜桌面端提供基于 **WebAssembly Component Model（WASI 0.2）** 的桌面插件 API（`crates/plugin-api` + `crates/desktop-host/src/desktop_plugins/`）：

- **任意语言开发、单一 `.wasm` 跨 5 平台**：支持 Rust、TypeScript (`componentize-js`)、Python (`componentize-py`)、Go (`tinygo`)、C/C++、Zig 与 MoonBit。
- **两层社区模型**：
  - **Tier 0（纯声明包）**：仅含 `desktop.toml` + `themes/*.toml` / `locales/*.json` / 静态扩展声明，零代码执行、热重载生效。
  - **Tier 1（WASM 沙箱组件）**：实现 `zhuye:desktop@0.1.0` WIT 契约，在空 `WasiCtx`、线性内存上限（默认 32 MiB，硬上限 128 MiB）、分级 Epoch 超时（渲染/提及 ≤ 100ms、视图 2s、命令 15s）与 3 次失败熔断保护下运行。
- **一方特权边界**：需访问原始 OS Socket / SSH 或 GPU 渲染引擎的 `remote-connect` 与 `browser-host` 保留为一方扩展，不向社区包开放任意原生二进制直载。

## 插件目录结构

```text
my-plugin/
├── plugin.toml          # 既有 Agent 层清单（skills / commands / hooks / wasm_tools）
├── desktop.toml         # 可选桌面端清单（api_version = 1，deny_unknown_fields）
├── plugin.wasm          # Tier 1 单文件 WASM 组件（可配套 plugin.wasm.sig.json Ed25519 签名）
├── themes/*.toml        # 可选社区主题色板覆盖
└── locales/*.json       # 可选社区语言包或翻译覆盖层
```

## 关键扩展点（`[contributes]`）

| 扩展点 | 说明 |
|---|---|
| `themes` | TOML 语义色板覆写，支持 `#RGB` / `#RRGGBB` / `#RRGGBBAA`，卸载自动回退 Warm Graphite |
| `locales` | 运行时社区语言包（BCP-47）与 `ext:<plugin_id>:*` 文案覆盖层 |
| `views` | 支持 `sidebar` / `dock` / `inspector` / `settings` / `full_page` / `status_bar_left` / `status_bar_right` / `title_bar` |
| `commands` | 自动注入 `⌘K` 命令面板并支持点击状态栏/深链/快捷键触发 |
| `mentions` | Composer `@prefix` 候选提供者 |
| `renderers` | 自定义 `fence:<lang>` Markdown 围栏、`tool_card` 工具卡片、`custom_card` 对话卡片与 `artifact` |
| `menus` / `keybindings` / `hotkeys` | 上下文菜单、`$ZHUYE_HOME/keymaps.json` 动态改键覆盖与全局热键 |
| `uri_handlers` | 入站 `zhuye://ext/<plugin-id>/<path>` 深链处理 |

## 原生 SDUI（`UiNode`）

WASM 插件返回符合 `zhuye_plugin_api::UiNode` 的 JSON 树即可由 GPUI 原生渲染（容器：`column` / `row` / `scroll` / `card` / `tabs` / `collapsible`；展示：`heading` / `text` / `markdown` / `code` / `diff` / `svg` / `badge` / `alert` / `progress` / `spinner` / `empty` / `key_value_list` / `table` / `chart`；交互：`button` / `toggle` / `checkbox` / `input` / `select`）。

宿主强制执行防爆预算：节点 ≤ 2,000、嵌套深度 ≤ 16、单字符串 ≤ 256 KiB、总载荷 ≤ 1 MiB。

## 权限模型与信任层级

- **低风险（Low）**：`ui_contribute` / `theme_apply` / `locale_overlay` / `storage_kv` / `notifications` / `events_read`
- **中风险（Medium）**：`clipboard_read` / `clipboard_write` / `workspace_read` / `agent_read_state` / `deep_link_handle` / `global_hotkey` / `open_external_url` / `http_egress`（禁裸 `*`，仅允许域名白名单）
- **高风险（High）**：`workspace_write` / `agent_submit` / `secrets_vault` / `plugin_rpc`

中高风险权限以及社区未验签 `.wasm` 必须通过前台授权确认弹窗后才会放行；敏感配置字段通过 `secret_config_fields` 自动转存至 `zhuye-secrets` 加密库。

## 参考样板

见 `examples/plugins/`：
- `theme-nord-demo/`（Tier 0 主题 + 日语语言包）
- `quick-notes-rust/`（Rust WASM Dock 便签 + 状态栏 + KV）
- `csv-chart-ts/`（TypeScript `componentize-js` Markdown 围栏柱状图）
- `project-links-py/`（Python `componentize-py` `@links` 提及源）

## WIT 契约源

- [desktop.wit](../../crates/desktop-host/src/desktop_plugins/wit/desktop.wit)
