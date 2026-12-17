# 规划：应用自更新（OTA 热更新）

<p align="center">
  <b>中文</b> · <a href="hot-update.en.md">English</a>
</p>

> **状态**：v1「更新检查回路」已落地（纯 Rust GPUI 形态）：菜单与设置页两条检查路径 + CI 发布链产出 `latest.json` / `SHA256SUMS.txt`。**应用内下载、签名校验、安装、重启尚未实现**。
> **待办**：应用内消费 `latest.json` 的完整 OTA 环节（下载 → SHA-256 校验 → 安装 → 重启）；minisign 签名接入 CI 与应用校验（`scripts/gen-update-keys.sh` 已备好密钥生成，CI 无签名步骤）；Apple Developer ID 公证与 Windows 签名（当前 ad-hoc 签名）列为后续项。
> **目标**：用户在应用内完成「检查 → 下载 → 校验 → 安装 → 重启」的自更新回路，无需手动下载安装包。
> **关联**：[../architecture/architecture.md](../architecture/architecture.md) 第 3 节（构建与发布流水线）；[../../scripts/AGENTS.md](../../scripts/AGENTS.md)（`gen-latest-json.sh` / `gen-update-keys.sh` 契约）。

## 1. 已落地面（代码事实）

### 1.1 应用内更新检查（只检查，不下载）

两条独立检查路径，均为「探测 GitHub Releases 最新版本 → 语义化版本比较 → 呈现结果」：

| 路径 | 实现 | 消费面 |
|---|---|---|
| 原生菜单「检查更新」 | `crates/gpui/src/os/updater.rs`（`check_for_updates` → 复用宿主机 `maintenance::check_update`） | `crates/gpui/src/app/mod.rs` `MenuCommand::CheckUpdates` → toast（有新版本 / 已是最新 / 失败原因） |
| 设置页「检查更新」卡片 | `crates/desktop-host/src/services/maintenance.rs`（`check_update`：优先经 `gh-proxy.com` 探测并回退 GitHub 直连与无 API 限流的 `latest.json`，强制 HTTPS/回环协议校验 + SemVer 2.0.0 预发布排序，8s 超时，16 MiB 上限） | `crates/gpui/src/ui/settings/settings_ops.rs` `check_updates` → `crates/gpui/src/ui/settings/sections/mod.rs` 卡片展示（当前版本 / 下载与更新源切换 / 检查 / 打开发布页 / 错误详情） |

- 版本来源：编译期 `env!("CARGO_PKG_VERSION")`（workspace 根版本）。
- 端点默认 `https://api.github.com/repos/Asketisch/ZhuYe-Desktop/releases/latest`：常规模式下优先经 `gh-proxy.com`（全局 `DownloadAccelerationOptions` / `ZHUYE_GITHUB_PROXY` 可调，支持设置页与扩展中心一键切换 `AutoFailover` / `DirectFirst`）拉取并自动回退 GitHub 直连；若 GitHub REST API 匿名触发限流或不可达，自动兜底探测 Release 资产 `latest.json`（同样支持 `gh-proxy.com` → `ghfast.top` → 直连）；环境变量 `ZHUYE_UPDATE_URL` 显式设置时固定单源覆盖。
- 探测失败返回结构化错误（`UpdateInfo.error`）而非阻断 UI；无任何下载 / 安装 / 重启代码。

### 1.2 发布链（CI 产物元数据）

`.github/workflows/release.yml`（tag push 触发）：收集各平台构建产物 → `scripts/gen-latest-json.sh` 生成 `latest.json`（逐平台 SHA-256、字节数、下载 URL；强校验 `darwin-arm64` / `darwin-x86_64` / `linux-x86_64` / `linux-arm64` / `windows-x86_64` / `windows-arm64` 六架构齐备，并写 `darwin-aarch64` / `linux-aarch64` / `windows-aarch64` 兼容别名；`--require-formats=dmg,deb,appimage,setup,msi` 缺格式即失败）→ 生成 `SHA256SUMS.txt` → 一并上传 GitHub Release。

`scripts/gen-update-keys.sh` 可生成 OTA 专用 minisign 密钥对（默认 `~/.zhuye/zhuye-updater.key`，`ZHUYE_UPDATE_KEY_PATH` 可覆盖）。**当前 CI 无签名步骤、应用侧无 `latest.json` 消费方**——密钥脚本是后续下载校验环节的前置准备。

## 2. 剩余规划（应用内 OTA 回路）

应用侧已具备版本探测；缺的是「拿到新版本后装进机器」的闭环。最小可行设计（以现状代码为基点）：

1. **消费 `latest.json`**：检查路径升级为拉取 Release 附件 `latest.json`（比 GitHub API 多拿 SHA-256 与分格式 packages），按当前平台与架构选主安装包。
2. **下载 + 校验**：流式下载到临时目录，比对 `latest.json` 内 `sha256` 与 `SHA256SUMS.txt`；后续接入 minisign 时追加对清单/签名的验签（公钥经 `gen-update-keys.sh` 生成、`ZHUYE_UPDATE_PUBKEY` 或内置常量分发）。
3. **安装与重启**：分平台落盘替换——macOS 覆盖 `.app`（沿用 `build.sh --sync-app` 的替换+重签思路）、Windows 替换 `.exe` / 调用 `.msi` 静默安装、Linux 覆盖二进制或调包管理器；替换完成后进程重启（托盘常驻语义下需先解除 close-to-tray 状态）。
4. **前端**：设置卡与 toast 增加「下载中（进度）/ 待重启」状态；沿用现有 `UpdateInfo` DTO 扩展字段，不新增协议面（更新是宿主机服务，不走 `EventMsg`）。

## 3. 风险

- **签名缺位前的信任问题**：当前下载校验只能到 SHA-256（清单本身经 GitHub HTTPS 传输）。minisign 签名接入前，OTA 安装环节的信任根是 GitHub TLS + 私钥保管，建议签名步骤与安装环节同期落地。
- **ad-hoc 签名替换**：macOS 无 Developer ID 时，updater 覆盖 `.app` 后需重签 ad-hoc 并清 quarantine（参考 `--sync-app` 现有实现）；否则重启后触发 Gatekeeper。
- **断网/半程失败**：下载必须完整落盘并校验通过后才允许替换原包，替换动作本身原子化（临时目录 + rename）。
- **平台差异**：Windows `.msi` 静默安装需提权，Linux 包管理器路径因发行版而异——v2 可先只做「替换二进制 / .app」的等价路径，安装包类后续项。

## 4. 实施拆分（后续项开工时）

1. 宿主服务：`crates/desktop-host/src/services/maintenance.rs` 扩展 `download_update` / `apply_update` / `relaunch`（`latest.json` 解析 + 平台分派）。
2. GPUI：`crates/gpui/src/os/updater.rs` 与设置卡接入进度与重启状态（`ui/settings/sections/mod.rs`）。
3. 发布链：`release.yml` 增 minisign 签名步骤（依赖 GitHub secrets 注入私钥，仓库外手工步骤）；`scripts/AGENTS.md` 速览表登记新脚本行为。
4. 门禁与文档：L3 宿主机测试（错误路径 / 校验失败路径 / 平台分派纯函数）、[../../tests/COVERAGE.md](../../tests/COVERAGE.md) 补行、本文件与 [../development/changelog.md](../development/changelog.md) 同步。
