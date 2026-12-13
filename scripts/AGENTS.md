# scripts/ —— 构建、发版、安装、图标与磁盘治理自动化脚本

> **何时读我**：要新增或修改构建打包、发版打 tag、产物安装、图标再生成或 `target/` 磁盘治理这类仓库级脚本时，先读本文。

## 目录职责

本目录是纯 Rust 仓库级自动化的唯一脚本集：release 构建、发版流水线、本机安装、图标再生成与 `target/` 磁盘治理，不含日常开发命令（见根 AGENTS.md「常用命令」）。本篇正文里的文件路径一律相对仓库根目录。

## 脚本速览（以文件系统为准）

| 脚本 | 干什么 | 关键入口 |
|---|---|---|
| `build.sh` | 按 OS 选默认打包目标的纯 Rust GPUI 原生构建 | `--fast` / `--offline` / `--locked` / `--universal` / `--bundles=` / `--target=` / `--sync-app` / `--with-cef` / `--dry-run` |
| `create_tag.sh` | 一站式发版：版本 bump + CHANGELOG 转正 + 提交 + tag + 推送 | `--dry-run` / `--no-push` / `--yes` |
| `gc.sh` | 磁盘治理：清 `incremental` / `llvm-cov-target` / `examples` 与 Cargo 1.100 过期构建单元 | `bash scripts/gc.sh` / `gc-deep` |
| `gen-update-keys.sh` | 生成 OTA 自更新的 minisign 密钥对（私钥不入库） | 直接运行（依赖 `minisign -G`） |
| `gen-latest-json.sh` | 汇总各平台原生安装包生成更新清单 `latest.json`（release CI 专用） | `[--require-formats=] <目录> <版本> <owner/repo> [输出]` |
| `gen-desktop-release-notes.py` | 扫描 `latest.json` / `browser-runtime-manifest.json` 生成结构化 Fail-Closed Release 下载矩阵正文 | `--mode desktop\|browser-runtime --tag --assets-dir --out` |
| `package-browser-runtime.sh` | 独立编译打包 `browser-host`（`--features cef-osr`，可执行名 `zhuye-browser-host`）+ CEF 为 `.tar.xz` 扩展 | `--platform=` / `--target=` / `--cef-dir=` / `--self-check` / `--skip-build` |
| `gen-browser-runtime-manifest.sh` | 汇总多平台 CEF 扩展 `.tar.xz` 生成 `browser-runtime-manifest.json` | `[--require-platforms=] <目录> [输出]` |
| `gen-icons.sh` | `zhuye-agent/res/logo.png` → `assets/icons/` 全套应用图标；`res/clear-logo.png` → 彩色托盘图标 `icon32.png` + `brand-mark.png` | `--check` / `--dry-run` / `--local` / `--tray-keep` |
| `install.sh` | 装 `zhuye-desktop` 二进制与 `ZhuYe.app` 到本机 | `--prefix=` / `--app-dir=` / `--dry-run` |

## 各脚本本地契约

### `gen-icons.sh` —— 图标双源图契约（源图在 submodule）

- `zhuye-agent/res/logo.png`（submodule 资源，只读）是**应用图标**源图（与调用目录无关）；产物 = `assets/icons/` 全套 PNG / `.icns` / `.ico` + `brand-mark.png`。submodule 未初始化时脚本以「源图不存在」显式失败并提示 `git submodule update --init`。
- `zhuye-agent/res/clear-logo.png`（submodule 资源，只读）是**托盘图标**独立源图（透明底彩色徽章）；`assets/icons/icon32.png` 从它以 `alpha > 16` 紧贴裁去外围透明/杂边并满幅等比缩放到 32×32（保留原色与原 alpha 通道直出）；macOS 原生前端 `crates/gpui/src/os/tray.rs` 直接编译期 `include_bytes!` 嵌入 `clear-logo.png` 做高分紧贴裁剪并设 21pt 展示高度。
- `--check` 只校验不写入：齐全、尺寸、托盘透明底、源文件时间戳与产物一致。
- 生成链路：纯 `python3 + Pillow`（macOS `.icns` 配合 `iconutil`），零 Node/CLI 依赖。
- 环境变量钩子：`ZHUYE_ICON_SOURCE` / `ZHUYE_TRAY_SOURCE` / `ZHUYE_ICONS_DIR` / `ZHUYE_BRAND_MARK`，门禁自测 `tests/static/gen-icons.test.sh` 靠它们在临时目录独立运行。

### `build.sh` —— 纯 Rust GPUI 原生打包契约

打包前运行 `gen-icons.sh --check`，图标落后于 submodule 源图只打 WARN，不阻断；在调用 Cargo 编译前即校验 `--bundles` 合法性与冲突标志（`validate_bundles`）。按平台输出至 `target/<triple?>/<profile>/bundle/`：
- macOS：`app,dmg`（装配 `ZhuYe.app`、`Info.plist` 读 `[workspace.package].version`、嵌入 `assets/macos/Entitlements.plist` 并执行 `codesign` 与 `--verify --deep --strict`，再经 `hdiutil` 生成 `ZhuYe_<ver>_arm64.dmg` / `ZhuYe_<ver>_x86_64.dmg` —— 即便显式 `--target=aarch64-apple-darwin` 亦统一归一化输出 `arm64` 文件名，展示文案标注 `arm64 (aarch64)`）
- Linux：`deb`（默认；或显式 `--bundles=deb,appimage`，需 `appimagetool`，打包阶段启用 `APPIMAGE_EXTRACT_AND_RUN=1` 以兼容无 FUSE 容器；装配 `/usr/bin/zhuye-desktop`、多分辨率图标、`.desktop` 与 `DEBIAN/control` 按目标架构计算；`--with-cef` 同步打包 `/usr/bin/zhuye-browser-host` 及可选 `/usr/bin/cef`）
- Windows：`setup`（默认通过 Inno Setup 6 `ISCC.exe` 生成支持用户级/提权切换与原生架构拦截的双语图形安装向导 `ZhuYe_<ver>_<arch>-setup.exe`）、`msi`（自动探测 WiX Toolset v3 `candle`/`light` 或 v4 `wix` CLI 生成 `ZhuYe_<ver>_<arch>_en-US.msi`，v3 下 `arm64` 显式设 `InstallerVersion="500"`）与可选便携单文件 `exe`（`--with-cef` 下 `setup`/`msi` 同步安装 `zhuye-browser-host.exe` 及可选 `cef` 目录）；MSVC 构建通过 `crates/gpui/build.rs` 内嵌 `assets/windows/app-manifest.xml`、`assets/icons/icon.ico` 与 `VS_VERSION_INFO`（`embed-resource`），目标架构由 `--target` 或 `rustc -vV` 推导（支持 `x64` / `arm64`，已停止 32 位 `x86` 支持）
- `gen-latest-json.sh`：扫描 `.dmg` / `.AppImage` / `.deb` / `-setup.exe` / `.msi` / `.exe`，输出含 SHA-256、字节大小与分格式 `packages` 的 `latest.json`（Windows 主格式优先 `setup` → `msi` → `exe`；强校验 `darwin-arm64` / `darwin-x86_64` / `linux-x86_64` / `windows-x86_64` / `windows-arm64` 五大主键与可选 `--require-formats=`，并写入 `darwin-aarch64` / `windows-aarch64` 兼容别名；门禁自测 `tests/static/gen-latest-json.test.sh`）
- `gen-desktop-release-notes.py`：配合 `.github/workflows/release.yml`（`make_latest: 'true'`）与 `browser-runtime.yml`（`make_latest: 'false'` 防劫持 `/releases/latest`）产出结构化可点击下载矩阵与折叠 SHA256SUMS，缺包时 Fail-Closed 报错阻断发布；主发布 `--mode desktop` 支持通过 `--browser-assets-dir` 附带展示同版 `browser-runtime` 扩展矩阵；门禁自测 `tests/static/release-workflows.test.sh`
- `package-browser-runtime.sh` + `gen-browser-runtime-manifest.sh`：由 `release.yml` 在推主版 tag `v*` 时通过 `browser-runtime.yml`（`workflow_call`）同步触发编译并合并附着于同版 `v*` Release（同时更新轻量滚动清单 `browser-runtime-latest` 保持 `make_latest: 'false'`；保留 `browser-runtime-v*` 供独立热修）；产出全平台 `zhuye-browser-cef-<ver>-<platform>.tar.xz`（macOS 装配 `ZhuyeBrowserHost.app` + 5 个 `Helper*.app` 并签名）与含 `releaseTag` 字段的 `browser-runtime-manifest.json`；门禁自测 `tests/static/gen-browser-runtime-manifest.test.sh`
- `--fast` 使用 `--profile release-fast`；`--offline` / `--locked` 透传 Cargo；`CARGO_BUILD_ARGS` 支持追加构建参数；`--with-cef` 经 `build_sidecar_args` 按 `ZHUYE_CEF_DIR`/`CEF_PATH`/`ZHUYE_CEF_OSR=1` 自动附带 `--features cef-osr` 编译并随各平台包收录 `zhuye-browser-host`；`--universal`（仅 macOS）并行编译 arm64/x86_64 后 `lipo -create`；`--sync-app` 快速替换现有 `ZhuYe.app` 内的 `zhuye-desktop` 并重签；`--dry-run` 打印执行计划不写入。

### `create_tag.sh` —— 工作区版本同步契约

- 版本号唯一权威：`Cargo.toml` 的 `[workspace.package].version`（成员 `crates/desktop-host`、`crates/gpui` 均以 `version.workspace = true` 继承；`Cargo.lock` 由 `cargo check` 刷新）。
- 流程：前置校验（`main` 分支 + 工作区干净 + 不落后远端 + submodule 指针已推上远端）→ bump `[workspace.package].version` → CHANGELOG「未发布」段转正 → 跑 `bash tests/run_all.sh static` → 提交 + annotated tag + 推送。

### `gc.sh` —— 磁盘治理契约

- `gc`（默认）清理 `target/**/incremental` + `target/llvm-cov-target/` + `target/debug/examples` + Cargo 1.100 布局下超过 `GC_DAYS`（默认 7 天）的过期构建单元；保留近期热单元与 `.fingerprint`，避免下次全量重编。
- `gc-deep` 追加清理 `target/{debug,release,release-fast}/build` 与 `target/debug/deps`（配合全局 `sccache` 可快速回填）。

### `install.sh`

- 安装 `target/release/zhuye-desktop`（或 `$ZHUYE_INSTALL_BIN`）到 `--prefix`（默认 `/usr/local/bin`）+ `ZhuYe.app`（或 `$ZHUYE_INSTALL_APP`）到 `--app-dir`（默认 `~/Applications`）；`--dry-run` 只预演不复制。

## 禁止事项

- 不要在脚本里新增隐式改宿主状态的步骤（`cargo install` 类必须显式声明或前置探测）。
- 不要新增或改名脚本而不登记上方速览表。
- 不要在发版测试阶段打 tag —— annotated tag 只能由 `create_tag.sh` 在门禁通过后打。
- 不要绕过 `zhuye-agent/res/` 双源图契约直接手改 `assets/icons/` 下的产物。
- 不要让脚本写入 `zhuye-agent/**`（submodule 只读，升级流程见 `../SUBMODULE.md`）。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) —— 根契约：常用命令、验证矩阵、门禁分层
- [../tests/AGENTS.md](../tests/AGENTS.md) —— 发布门禁测试规范
- [../SUBMODULE.md](../SUBMODULE.md) —— `zhuye-agent` 子模块升级流程
- [../docs/development/changelog.md](../docs/development/changelog.md) —— 版本更新日志与「未发布」段约定
