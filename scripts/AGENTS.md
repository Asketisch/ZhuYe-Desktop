# scripts/ —— 构建、发版、安装、图标与磁盘治理自动化脚本

> **何时读我**：要新增或修改构建打包、发版打 tag、产物安装、图标再生成或 `target/` 磁盘治理这类仓库级脚本时，先读本文。

## 目录职责

本目录是纯 Rust 仓库级自动化的唯一脚本集：release 构建、发版流水线、本机安装、图标再生成与 `target/` 磁盘治理，不含日常开发命令（见根 AGENTS.md「常用命令」）。本篇正文里的文件路径一律相对仓库根目录。

## 脚本速览（以文件系统为准）

| 脚本 | 干什么 | 关键入口 |
|---|---|---|
| `build.sh` | 按 OS 选默认打包目标、全量内置 CEF OSR 与按 `plugins/builtin-plugins.toml` 随包打包内置插件的纯 Rust GPUI 原生构建 | `--fast` / `--offline` / `--locked` / `--universal` / `--with-remote-host` / `--bundles=` / `--target=` / `--builtin-plugins=` / `--builtin-plugins-dir=` / `--sync-app` / `--compare-compression` / `--dry-run` |
| `setup-windows-build-env.ps1` | Windows 本地打包编译环境幂等安装（Git Bash、Rust MSVC、VS 2022 生成工具、ARM64 LLVM、CMake、Ninja、Inno Setup 6、WiX v3/v5、Pillow） | `-DryRun` / `-SkipMsi` |
| `fetch-builtin-plugins.sh` | 按 `plugins/builtin-plugins.toml`（或 `--plugins=`）从 `Asketisch/ZhuYe-Plugins` 拉取 `plugins-index.json` 与指定三元组插件包并校验 SHA-256 解包 | `--target=` / `--out-dir=` / `--plugins=` / `--manifest=` / `--repo=` / `--catalog-tag=` / `--base-url=` / `--index-file=` / `--offline` / `--dry-run` |
| `stage-cef-bundle.sh` | 跨平台内置 CEF OSR Sidecar 定位、locale 裁剪、`runtime-meta.json` 写入、macOS Helper 签名与通用 WiX XML 目录树装配助手（供 `build.sh` 调用） | `find_target_cef_dir` / `stage_cef_macos_bundle` / `merge_universal_macos_cef` / `stage_cef_flat_bundle` / `emit_tree_wix_fragments` / `emit_cef_wix_fragments` |
| `package-remote-plugin.sh` | 将独立远程扩展 `remote-connect` 与 `zhuye-remote-host[.exe]` 按目标三元组打成 `.tar.gz`/`.zip` 及 `.sha256` 发布归档 | `--target=` / `--out-dir=` / `--fast` / `--locked` / `--offline` / `--skip-build` / `--dry-run` |
| `create_tag.sh` | 两段式严谨发版（`--skip-remote-check` 时打印本仓与上游 ci/docs-gate 的人工核验入口，适配无 gh CLI 环境）：`--prepare`（本地终检+bump/支持 `--allow-current`+CHANGELOG 转正+推 `main`）/ `--status` / `--tag`（智能免重复 CEF 重编，改过打包链再自动要求 `release` 演练；flags 数组以 `${arr[@]+...}` 安全展开，兼容 macOS 系统 bash 3.2 + `set -u`） | `--prepare` / `--status` / `--tag` / `--allow-current` / `--require-release-drill` / `--skip-release-drill` / `--full` / `--dispatch` / `--watch` / `--dry-run` / `--no-push` / `--yes` |
| `verify_all.sh` | 9 阶段本地全链路顺序预检（除触发 GitHub Actions、远端下载与真模型外全覆盖：L1 静态 + 图标 + audit → 宿主 Rust L2/L3 → `e2e-gateway` + L5 窗口 → `macos-pkg` → Docker Linux x64 全量+打包 → Windows x64/ARM64 `xwin` → 可选 Linux ARM64 → `release-fast` 全量性能+矩阵干跑 → SHA256/工作区洁净守卫）。静态阶段打印 `select_reliability.py` 输出，不再丢弃 | `--ci-only` / `--fast-pkg` / `--release-docker-pkg` / `--with-macos-x86-pkg` / `--with-linux-arm64` / `--skip-window-e2e` / `--fetch-audit` / `--from` / `--only` / `--skip` / `--clean-after` / `--keep-going` / `--list` / `--dry-run` |
| `workflow.sh` | 零参数交互总控入口：展示仓库状态与方案菜单（日常轻检 / Docker 跨平台 / CI 演练 / 发版打 Tag / 本地全链路顺序测试 / 清缓存），回显等价命令并调用其余脚本 | 无参数（支持 `--once` / `--all [verify_all参数...]` / `-h`） |
| `release_preflight.sh` | 发布前本地终检入口（平时不增负，仅发版准备/打 tag 前校验；含 `test_verify_scripts` 守卫，支持 `--docker` / `--docker-full` 联动跨平台容器检查）。调度器自测之后打印可靠性选择器输出 | `--fast` / `--standard` / `--full` / `--docker` / `--docker-full` |
| `docker_ci.sh` | 优先复用 `zhuye-agent/docker/` 跨平台底座，在 Kiri Ubuntu 24.04 容器内跑本仓 Linux 与 Windows MSVC 交叉检查（含 `docker compose` / `buildx` 缺失插件时自动回退至 Kiri 随附或独立插件、`win-arm64` `ring` `/imsvc` 兼容修补、`</dev/null` + `exec_in_repo_stdin` 防假绿）、headless 门禁、打包审计与缓存清理 | `build-image` / `check`（`--with-pkg` / `--pkg-profile fast\|release` / `--fetch-audit`）/ `pkg` / `exec` / `shell` / `down` / `gc` |
| `ci_dispatch.sh` | 手动触发本仓 GitHub Actions 预演（默认 `ci.yml` + `docs-gate.yml` + `audit.yml` 三件套，可选 `release.yml` 发版演练）并等待全绿（自动触发仅限 main push 与 v* tag，其余分支经本脚本 `workflow_dispatch` 任意分支演练） | `--ref` / `--with-release` / `--watch` / `--timeout` / `--dry-run` |
| `check_release_ready.py` | 校验版本继承、CHANGELOG、父仓锁定 `zhuye-agent` 指针（合入上游 `main` 且上游 `CI`/`docs-gate` 绿灯）、本仓 `ci`/`docs-gate` 及按需 `release` 状态 | `--tag` / `--commit` / `--require-release-drill` / `--skip-release-drill` / `--skip-remote` / `--json` |
| `git_pre_push_tag_gate.sh` | Git `pre-push` 发布 tag 专属守卫（普通分支零耗时放行，推 `v*` tag 自动拦截未演练提交；flags 数组以 `${arr[@]+...}` 安全展开，兼容系统 bash 3.2） | `--install` |
| `gc.sh` | Cargo 1.100+ 智能缓存治理：按包/类型/目标保留最新 `GC_KEEP_HASHES` 份去重、清外部 `.rcgu.o`、裁剪非自有增量缓存与 `GC_INC_MAX_MB` 上限 | `bash scripts/gc.sh` / `--dry-run` / `status` / `gc-release-build` / `gc-deep` |
| `gen-update-keys.sh` | 生成 OTA 自更新的 minisign 密钥对（私钥不入库） | 直接运行（依赖 `minisign -G`） |
| `gen-latest-json.sh` | 汇总各平台原生安装包生成更新清单 `latest.json`（release CI 专用） | `[--require-formats=] <目录> <版本> <owner/repo> [输出]` |
| `gen-desktop-release-notes.py` | 扫描 `latest.json` 生成结构化 Fail-Closed Release 下载矩阵正文（含内置 CEF 说明；`release.yml` 将 `e2e-gateway` 并入 `gate` 同机执行，`macos-dual` 在单台 `macos-15` 上串行产双架构并拆分 `.cef-cache-arm64`/`.cef-cache-x86_64`） | `--mode desktop --tag --assets-dir --out` |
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

打包前运行 `gen-icons.sh --check`，图标落后于 submodule 源图只打 WARN，不阻断；在调用 Cargo 编译前即校验 `--bundles` 合法性与冲突标志（`validate_bundles`）；所有平台均无条件编译 `zhuye-browser-host --features cef-osr`（macOS 同步编译 `zhuye-browser-helper`）并调用 `stage-cef-bundle.sh` 内置完整 CEF 158 OSR 运行时（SDK 或 Sidecar 缺失时 Fail-Closed 阻断，保留 `--with-cef` 为静默兼容空参数）；若 `plugins/builtin-plugins.toml` 声明了插件（或传入 `--builtin-plugins=` / `--builtin-plugins-dir=`），调用 `fetch-builtin-plugins.sh` 校验并按平台打入 macOS `Contents/Resources/plugins/`（签名前逐个重签 Mach-O）、Linux `usr/share/zhuye-desktop/plugins/`、Windows Inno `{app}\plugins\` 与 WiX `BuiltinPluginsComponents`（默认 `plugins = []` 时跳过零网络请求）。按平台输出至 `target/<triple?>/<profile>/bundle/`：
- Windows 的 CEF 目录定位将原生 Windows 路径转换为 Git Bash 路径，并优先查找显式配置的 SDK；定位必须先经 `cef_runtime_dir_complete` 按装配硬校验清单逐项核完整性，残缺目录（仅有单个 `libcef.*` 的构建副本）不得被误选。
- macOS：`app,dmg`（装配 `ZhuYe.app`、`Info.plist` 读 `[workspace.package].version`、嵌入 `Contents/Frameworks/ZhuyeBrowserHost.app`（含 `zhuye-browser-host`、5 个 `Helper*.app`、`Chromium Embedded Framework.framework` 与 `Contents/Resources/runtime-meta.json`）、嵌入 `assets/macos/Entitlements.plist` 逐层 `codesign` 并严格校验 `--verify --deep --strict`，再经 `hdiutil` 生成 `ZhuYe_<ver>_arm64.dmg` / `ZhuYe_<ver>_x86_64.dmg` —— 即便显式 `--target=aarch64-apple-darwin` 亦统一归一化输出 `arm64` 文件名，展示文案标注 `arm64 (aarch64)`；`--universal` 需双架构 CEF SDK `lipo` 合并）
- Linux：`deb`（默认；或显式 `--bundles=deb,appimage`，需 `appimagetool`，打包阶段启用 `APPIMAGE_EXTRACT_AND_RUN=1` 以兼容无 FUSE 容器；装配 `/usr/bin/zhuye-desktop`、`/usr/bin/zhuye-browser-host` 与 `/usr/bin/cef/`、多分辨率图标、`.desktop` 与 `DEBIAN/control` 按目标架构计算）
- Windows：`setup`（默认通过 Inno Setup 6 `ISCC.exe` 生成支持用户级/提权切换与原生架构拦截的双语图形安装向导 `ZhuYe_<ver>_<arch>-setup.exe`）、`msi`（自动探测 WiX Toolset v3 `candle`/`light` 或 v4 `wix` CLI 生成 `ZhuYe_<ver>_<arch>_en-US.msi`，v3 下 `arm64` 显式设 `InstallerVersion="500"`，并经 `emit_cef_wix_fragments` 将 `zhuye-browser-host.exe` 与 `cef\` 组件打入 `<Feature>`）与可选便携单文件 `exe`；MSVC 构建通过 `crates/gpui/build.rs` 内嵌 `assets/windows/app-manifest.xml`、`assets/icons/icon.ico` 与 `VS_VERSION_INFO`（`embed-resource`），目标架构由 `--target` 或 `rustc -vV` 推导（支持 `x64` / `arm64`，已停止 32 位 `x86` 支持）
- `gen-latest-json.sh`：扫描 `.dmg` / `.AppImage` / `.deb` / `-setup.exe` / `.msi` / `.exe`，输出含 SHA-256、字节大小与分格式 `packages` 的 `latest.json`（Windows 主格式优先 `setup` → `msi` → `exe`；强校验 `darwin-arm64` / `darwin-x86_64` / `linux-x86_64` / `linux-arm64` / `windows-x86_64` / `windows-arm64` 六大主键与可选 `--require-formats=`，并写入 `darwin-aarch64` / `linux-aarch64` / `windows-aarch64` 兼容别名；门禁自测 `tests/static/gen-latest-json.test.sh`）
- `gen-desktop-release-notes.py`：配合 `.github/workflows/release.yml`（`make_latest: 'true'`）产出结构化可点击下载矩阵、内置 CEF OSR 说明与折叠 SHA256SUMS，缺包时 Fail-Closed 报错阻断发布；门禁自测 `tests/static/release-workflows.test.sh`
- 安装包压缩采用 macOS ULMO、Windows Setup LZMA2 ultra64、MSI high、Linux DEB xz 9 和 AppImage zstd 19。按需传 `--compare-compression` 或设 `ZHUYE_COMPARE_COMPRESSION=1` 生成同输入压缩对照，未缩小时保留基线；CI 默认仅按最优压缩参数打包一次以缩短发版耗时。macOS 保留全部 CEF 语言。
- `--offline` 在启动 Cargo 前验证本地 CEF Minimal SDK 的版本、架构和必要文件，缺失即失败，避免构建脚本自行联网。
- macOS 工具链自愈：AppleClang 在 Darwin 上只把「开发者目录」下的 `usr/include/c++/v1` 当作 C++ 标准库头搜索路径，且不会回退到 SDK 内的副本；历史 Command Line Tools 反复升级/安装可能把该目录覆盖成只含个位数残片的空壳（目录仍在 → clang 认为已定位标准库而不回退），导致所有 C++ 目标报 `'atomic' file not found`（编译 CEF wrapper 首当其冲，与 CEF SDK 本身无关）。`build.sh` 在平台识别后以 `<atomic>` / `<map>` / `<cassert>` / `<type_traits>` 探针实测编译器能否解析标准库头；失败时在开发者目录与 `xcrun --show-sdk-path` 指向的 SDK 内定位完整 libc++ 头目录、以候选目录复探一次防假绿，再经 `CPLUS_INCLUDE_PATH` 注入（clang 直接读取该环境变量，覆盖 cargo → cmake → ninja → c++ 全链路），因此**无需安装完整 Xcode**；两者皆不可用时 Fail-Closed 报错并提示重装 CLT 或手动设置 `CPLUS_INCLUDE_PATH`。
- `--fast` 使用 `--profile release-fast`；`--offline` / `--locked` 透传 Cargo；`--with-remote-host` 在非 universal 路径将 `remote-host` 合并入同一次 Cargo 编译（配合 `package-remote-plugin.sh --skip-build` 避免重复图解析）；`CARGO_BUILD_ARGS` 支持追加构建参数；`--universal`（仅 macOS）并行编译 arm64/x86_64（含双架构 CEF Slice）后 `lipo -create`；`--sync-app` 快速替换现有 `ZhuYe.app` 内的 `zhuye-desktop` 并保持/更新内置 `ZhuyeBrowserHost.app` 重签；`--dry-run` 打印执行计划不写入。

### `create_tag.sh` —— 两段式严谨发版与工作区版本同步契约

- 版本号唯一权威：`Cargo.toml` 的 `[workspace.package].version`（成员 `crates/remote-ipc`、`crates/remote-host`、`crates/browser-ipc`、`crates/browser-host`、`crates/desktop-host`、`crates/gpui` 均以 `version.workspace = true` 继承；`plugins/remote-connect/plugin.toml` 独立维护 SemVer，不随桌面端发版强制 bump；`Cargo.lock` 由 `cargo check` 刷新）。
- 锁文件刷新守卫：`bump_promote_and_refresh_lock` 以 `if git -C "$ROOT" diff --quiet -- Cargo.lock; then die ...; fi` 判定「锁文件未被刷新」（diff 为空才报错）；该守卫不得写成函数末尾的 `&&` 链 —— 锁文件一旦真的被刷新，`git diff --quiet` 返回 1 会让函数以 1 退出，`set -e` 下 `--prepare` 无任何提示中止。
- 两段式流程（兼顾下游重型 CEF 桌面端特点，不强制每次双跑 6 平台全量打包）：
  1. `./scripts/create_tag.sh --prepare [ver] [--allow-current] [--full] [--dispatch]`：前置校验（`main` 分支 + 工作区干净 + 不落后远端 + 父仓锁定 `zhuye-agent` 指针已合入上游跟踪分支）→ 跑 `release_preflight.sh` → bump `[workspace.package].version` → CHANGELOG「未发布」段转正 → `tests/static/run.sh` → 提交并推送 `main`（不打 tag）；
  2. `./scripts/create_tag.sh --status [ver]`：通过 `check_release_ready.py` 核对上游 `zhuye-agent`（`CI` + `docs-gate`）与本仓 `ci`（`preflight` + `ci-ubuntu` / `ci-macos` / `ci-windows` 单机含打包审计）+ `docs-gate` 状态；**仅当自上个 `v*` tag 以来修改过 `release.yml` / `build.sh` / `stage-cef-bundle.sh` / `gen-latest-json.sh` / `gen-desktop-release-notes.py` 或显式传 `--require-release-drill` 时，才额外要求 `release` 演练绿灯**；
  3. `./scripts/create_tag.sh --tag [ver]`：确认全绿后在当前 `HEAD` 原地打 annotated `v*` tag 并推送（`git_pre_push_tag_gate.sh --install` 安装的 `pre-push` 钩子同步拦截未满足条件的 tag 推送）。

### `gc.sh` —— 磁盘治理契约

- `gc`（默认，亦支持 `--dry-run` / `status` 预览）：按 Cargo 1.100+ `target/*/build/<pkg>/<hash>/` 布局对同一包、产物类型与目标名（`rlib` / `rmeta` / `script`）保留最新 `GC_KEEP_HASHES` 份（默认 `2`，同时兼顾 `check` 与 `clippy`/不同特征；大型 `bin` 测试可执行文件保留最新 `1` 份），仅对 `>= GC_MIN_DEDUP_MB`（默认 `80` MiB）的重型构建单元做同日去重；清理非自有 crate（`debug = 0`）在 `out/` 残留的 `*.rcgu.o`；清理 `llvm-cov-target/`、`tmp/`、`timings/`、`release-fast/incremental/` 与非自有 crate 的增量缓存，自有 6 crate 增量会话按 `GC_INC_DAYS`（默认 3 天）与 `GC_INC_MAX_MB`（默认 1600 MiB）LRU 限流。
- `gc-release-build`：在默认 `gc` 基础上额外清理 `{release,release-fast}/build` 中间目录，保留 `bundle/` 成品安装包与可执行文件。
- `gc-deep`：清空全部 `target/*/build` 与 `incremental/`（配合全局 `sccache` 可快速回填；不再引用 Cargo v1 的 `target/debug/deps`）。

### `install.sh`

- 安装 `target/release/zhuye-desktop`（或 `$ZHUYE_INSTALL_BIN`）到 `--prefix`（默认 `/usr/local/bin`）+ `ZhuYe.app`（或 `$ZHUYE_INSTALL_APP`）到 `--app-dir`（默认 `~/Applications`）；`--dry-run` 只预演不复制。

## 禁止事项

- 不要在脚本里新增隐式改宿主状态的步骤（`cargo install` 类必须显式声明或前置探测）。
- 不要新增或改名脚本而不登记上方速览表。
- 不要在发版测试阶段打 tag —— annotated tag 只能由 `create_tag.sh` 在门禁通过后打。
- 不要绕过 `zhuye-agent/res/` 双源图契约直接手改 `assets/icons/` 下的产物。
- 不要让脚本写入 `zhuye-agent/**`（submodule 只读，升级流程见 `../SUBMODULE.md`）。

## 深入阅读

- [../AGENTS.md](../AGENTS.md) —— 根契约：常用命令与功能迭代验证口径
- [../tests/AGENTS.md](../tests/AGENTS.md) —— 发布门禁分层与测试规范
- [../SUBMODULE.md](../SUBMODULE.md) —— `zhuye-agent` 子模块升级流程
- [../docs/development/changelog.md](../docs/development/changelog.md) —— 版本更新日志与「未发布」段约定
