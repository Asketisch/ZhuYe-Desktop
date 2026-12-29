#!/usr/bin/env bash
# 验证桌面 Release 下载矩阵生成（Fail-Closed）与工作流 make_latest 隔离不变量。
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
GEN_NOTES="${ROOT}/scripts/gen-desktop-release-notes.py"
GEN_LATEST="${ROOT}/scripts/gen-latest-json.sh"
WF_CI="${ROOT}/.github/workflows/ci.yml"
WF_MAIN="${ROOT}/.github/workflows/release.yml"

command -v python3 >/dev/null 2>&1 || {
  echo "SKIP: release-workflows test requires python3"
  exit 0
}

python3 -m py_compile "$GEN_NOTES"

# ── 用例 1：一体化内置 CEF Release 契约、make_latest: 'true'、windows-11-arm / ubuntu-24.04-arm 与退役扩展流水线断言 ──
grep -Fq "make_latest: 'true'" "$WF_MAIN"
grep -Fq "gen-latest-json.sh" "$WF_MAIN"
grep -Fq -- "--require-formats=dmg,deb,appimage,setup,msi" "$WF_MAIN"
grep -Fq "gen-desktop-release-notes.py" "$WF_MAIN"
grep -Fq -- "--mode desktop" "$WF_MAIN"
grep -Fq "cef-sdk-158.0.7" "$WF_MAIN"
grep -Fq "windows-11-arm" "$WF_CI"
grep -Fq "windows-11-arm" "$WF_MAIN"
grep -Fq "ubuntu-24.04-arm" "$WF_MAIN"
grep -Fq "os: macos-dual" "$WF_MAIN"
grep -Fq ".cef-cache-arm64" "$WF_MAIN"
grep -Fq ".cef-cache-x86_64" "$WF_MAIN"
grep -Fq "preflight:" "$WF_CI"
grep -Fq "ci-ubuntu:" "$WF_CI"
grep -Fq "ci-macos:" "$WF_CI"
grep -Fq "ci-windows:" "$WF_CI"
grep -Fq "rm -rf target/debug" "$WF_CI"
if grep -Fq "e2e-bins-" "$WF_CI"; then
  echo "FAIL: ci.yml 已合并为单机同跑，不应再通过 e2e-bins-* 中转 debug 二进制" >&2
  exit 1
fi
if grep -Eq "prefix-key:[[:space:]]*['\"]?v1-dev" "$WF_CI" "$WF_MAIN"; then
  echo "FAIL: ci.yml / release.yml 不应再保留零命中的 v1-dev 只读缓存步骤" >&2
  exit 1
fi
if grep -Eq "^[[:space:]]{2}e2e-gateway:" "$WF_MAIN"; then
  echo "FAIL: release.yml 已将 e2e-gateway 并入 gate，不应再保留独立 e2e-gateway job" >&2
  exit 1
fi
grep -Fq "cron: '0 20 * * *'" "$WF_CI"
grep -Fq "zhuye-upstream-cli-target" "$WF_CI"
grep -Fq "cargo build --manifest-path zhuye-agent/Cargo.toml --locked -p cli --bin zhuye" "$WF_CI"
# [profile.release] 必须保持 thin LTO + 16 codegen units，避免 fat LTO + CGU=1 在 CI 耗时过长或 OOM（exit 143）。
awk '/^\[profile\.release\]$/{f=1;next} /^\[/{f=0} f' "${ROOT}/Cargo.toml" | grep -Fq 'lto = "thin"'
awk '/^\[profile\.release\]$/{f=1;next} /^\[/{f=0} f' "${ROOT}/Cargo.toml" | grep -Fq 'codegen-units = 16'
grep -Fq "swapfile-zhuye" "$WF_MAIN"
for retired in \
  "${ROOT}/.github/workflows/browser-runtime.yml" \
  "${ROOT}/scripts/package-browser-runtime.sh" \
  "${ROOT}/scripts/gen-browser-runtime-manifest.sh"; do
  if [ -e "$retired" ]; then
    echo "FAIL: 已退役文件不应继续存在: $retired" >&2
    exit 1
  fi
done
if grep -Eq "browser-runtime|gen-browser-runtime-manifest|--browser-assets-dir" "$WF_MAIN"; then
  echo "FAIL: release.yml 不应再引用已退役的 browser-runtime 流水线" >&2
  exit 1
fi
if grep -Eq "windows-x86([^_]|$)|i686-pc-windows-msvc" "$WF_CI" "$WF_MAIN"; then
  echo "FAIL: ci.yml / release.yml 不应再保留 32 位 Windows 构建腿" >&2
  exit 1
fi

# GitHub-hosted Ubuntu 预装的 packages.microsoft.com 会间歇 403，apt 随后报
# “no longer signed”，使无关的 apt-get update 以 100 退出（run 49570460836）。
# 安装步必须先删掉该源，再跑 apt-get update。
ACTION="${ROOT}/.github/actions/setup-linux-gpui/action.yml"
ms_line="$(awk 'index($0, "packages") && index($0, "microsoft") { print NR; exit }' "$ACTION")"
update_line="$(awk '/^[[:space:]]*if sudo apt-get update; then/ { print NR; exit }' "$ACTION")"
if [ -z "$ms_line" ] || [ -z "$update_line" ] || [ "$ms_line" -ge "$update_line" ]; then
  echo "FAIL: setup-linux-gpui 必须在 apt-get update 之前处理 packages.microsoft.com 间歇 403" >&2
  exit 1
fi
if ! awk -v start="$ms_line" -v end="$update_line" 'NR>=start && NR<=end && /rm -f/ { found=1 } END { exit !found }' "$ACTION"; then
  echo "FAIL: 处理 packages.microsoft.com 时必须删除对应 apt 源文件" >&2
  exit 1
fi

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

# ── 用例 2：桌面端 --mode desktop 矩阵生成与缺包 Fail-Closed 校验 ──
DESK="${TMP}/desktop"
mkdir -p "$DESK"
for name in \
  "ZhuYe_0.1.21_arm64.dmg" \
  "ZhuYe_0.1.21_x86_64.dmg" \
  "ZhuYe_0.1.21_x64-setup.exe" \
  "ZhuYe_0.1.21_x64_en-US.msi" \
  "ZhuYe_0.1.21_arm64-setup.exe" \
  "ZhuYe_0.1.21_arm64_en-US.msi" \
  "ZhuYe_0.1.21_x86_64.AppImage" \
  "zhuye-desktop_0.1.21_amd64.deb" \
  "ZhuYe_0.1.21_aarch64.AppImage" \
  "zhuye-desktop_0.1.21_arm64.deb"; do
  printf 'stub-%s' "$name" > "${DESK}/${name}"
done

bash "$GEN_LATEST" --require-formats=dmg,deb,appimage,setup,msi \
  "$DESK" "0.1.21" "Asketisch/ZhuYe-Desktop" "${DESK}/latest.json" >/dev/null
printf 'deadbeef  ZhuYe_0.1.21_arm64.dmg\n' > "${DESK}/SHA256SUMS.txt"

python3 "$GEN_NOTES" \
  --mode desktop \
  --tag v0.1.21 \
  --repo Asketisch/ZhuYe-Desktop \
  --assets-dir "$DESK" \
  --out "${TMP}/desktop-body.md"

grep -Fq "https://github.com/Asketisch/ZhuYe-Desktop/releases/download/v0.1.21/ZhuYe_0.1.21_arm64.dmg" "${TMP}/desktop-body.md"
grep -Fq "https://github.com/Asketisch/ZhuYe-Desktop/releases/download/v0.1.21/ZhuYe_0.1.21_x64-setup.exe" "${TMP}/desktop-body.md"
grep -Fq "https://github.com/Asketisch/ZhuYe-Desktop/releases/download/v0.1.21/zhuye-desktop_0.1.21_amd64.deb" "${TMP}/desktop-body.md"
grep -Fq "https://github.com/Asketisch/ZhuYe-Desktop/releases/download/v0.1.21/ZhuYe_0.1.21_aarch64.AppImage" "${TMP}/desktop-body.md"
grep -Fq "https://github.com/Asketisch/ZhuYe-Desktop/releases/download/v0.1.21/zhuye-desktop_0.1.21_arm64.deb" "${TMP}/desktop-body.md"
grep -Fq "CEF" "${TMP}/desktop-body.md"
grep -Fq "<summary>SHA256SUMS.txt</summary>" "${TMP}/desktop-body.md"

rm -f "${DESK}/zhuye-desktop_0.1.21_arm64.deb"
if python3 "$GEN_NOTES" --mode desktop --tag v0.1.21 --assets-dir "$DESK" --out "${TMP}/fail-linux-arm.md" >/dev/null 2>&1; then
  echo "FAIL: expected fail-closed error when linux-arm64 installer archive is missing" >&2
  exit 1
fi
printf 'stub-%s' "zhuye-desktop_0.1.21_arm64.deb" > "${DESK}/zhuye-desktop_0.1.21_arm64.deb"

rm -f "${DESK}/ZhuYe_0.1.21_arm64.dmg"
if python3 "$GEN_NOTES" --mode desktop --tag v0.1.21 --assets-dir "$DESK" --out "${TMP}/fail-desktop.md" >/dev/null 2>&1; then
  echo "FAIL: expected fail-closed error when desktop installer archive is missing" >&2
  exit 1
fi

# ── 用例 3：package-remote-plugin.sh --skip-build 产物路径口径校验 ──
PKG_REMOTE="${ROOT}/scripts/package-remote-plugin.sh"
host_dry_out="$(bash "$PKG_REMOTE" --dry-run --skip-build --locked)"
printf '%s\n' "$host_dry_out" | grep -Fq "reuse ${ROOT}/target/release/zhuye-remote-host" || {
  echo "FAIL: --skip-build 未传 --target 时应复用 target/release/zhuye-remote-host，实际输出：$host_dry_out" >&2
  exit 1
}
target_dry_out="$(bash "$PKG_REMOTE" --dry-run --skip-build --locked --target=x86_64-pc-windows-msvc)"
printf '%s\n' "$target_dry_out" | grep -Fq "reuse ${ROOT}/target/x86_64-pc-windows-msvc/release/zhuye-remote-host.exe" || {
  echo "FAIL: --skip-build 显式 --target 时应复用 target/<triple>/release 产物，实际输出：$target_dry_out" >&2
  exit 1
}

echo "PASS: unified built-in CEF desktop release workflow & fail-closed matrix tests verified"
