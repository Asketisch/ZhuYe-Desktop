#!/usr/bin/env bash
# 验证桌面 Release 下载矩阵生成（Fail-Closed）与工作流 make_latest 隔离不变量。
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
GEN_NOTES="${ROOT}/scripts/gen-desktop-release-notes.py"
GEN_LATEST="${ROOT}/scripts/gen-latest-json.sh"
GEN_BROWSER="${ROOT}/scripts/gen-browser-runtime-manifest.sh"
WF_CI="${ROOT}/.github/workflows/ci.yml"
WF_MAIN="${ROOT}/.github/workflows/release.yml"
WF_BROWSER="${ROOT}/.github/workflows/browser-runtime.yml"

command -v python3 >/dev/null 2>&1 || {
  echo "SKIP: release-workflows test requires python3"
  exit 0
}

python3 -m py_compile "$GEN_NOTES"

# ── 用例 1：工作流 make_latest、原生 windows-11-arm 与去 32 位契约断言 ──
grep -Fq "make_latest: 'true'" "$WF_MAIN"
grep -Fq "gen-desktop-release-notes.py" "$WF_MAIN"
grep -Fq -- "--mode desktop" "$WF_MAIN"
grep -Fq "make_latest: 'false'" "$WF_BROWSER"
grep -Fq "browser-runtime-latest" "$WF_BROWSER"
grep -Fq "gen-desktop-release-notes.py" "$WF_BROWSER"
grep -Fq -- "--mode browser-runtime" "$WF_BROWSER"
grep -Fq "windows-11-arm" "$WF_CI"
grep -Fq "windows-11-arm" "$WF_MAIN"
grep -Fq "windows-11-arm" "$WF_BROWSER"
if grep -Eq "windows-x86([^_]|$)|i686-pc-windows-msvc" "$WF_CI" "$WF_MAIN"; then
  echo "FAIL: ci.yml / release.yml 不应再保留 32 位 Windows 构建腿" >&2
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
  "zhuye-desktop_0.1.21_amd64.deb"; do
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
grep -Fq "<summary>SHA256SUMS.txt</summary>" "${TMP}/desktop-body.md"

rm -f "${DESK}/ZhuYe_0.1.21_arm64.dmg"
if python3 "$GEN_NOTES" --mode desktop --tag v0.1.21 --assets-dir "$DESK" --out "${TMP}/fail-desktop.md" >/dev/null 2>&1; then
  echo "FAIL: expected fail-closed error when desktop installer archive is missing" >&2
  exit 1
fi

# ── 用例 3：扩展包 --mode browser-runtime 五平台矩阵生成与缺包 Fail-Closed 校验 ──
BR="${TMP}/browser"
mkdir -p "$BR"
for plat in macosarm64 macosx64 windows64 windowsarm64 linux64; do
  printf 'cef-%s' "$plat" > "${BR}/zhuye-browser-cef-0.1.0-${plat}.tar.xz"
done

bash "$GEN_BROWSER" --release-version=0.1.0 \
  --require-platforms=macosarm64,macosx64,windows64,windowsarm64,linux64 \
  "$BR" "${BR}/browser-runtime-manifest.json" >/dev/null
printf 'cafebabe  zhuye-browser-cef-0.1.0-macosarm64.tar.xz\n' > "${BR}/SHA256SUMS.txt"

python3 "$GEN_NOTES" \
  --mode browser-runtime \
  --tag browser-runtime-v0.1.0 \
  --repo Asketisch/ZhuYe-Desktop \
  --assets-dir "$BR" \
  --out "${TMP}/browser-body.md"

grep -Fq "https://github.com/Asketisch/ZhuYe-Desktop/releases/download/browser-runtime-v0.1.0/zhuye-browser-cef-0.1.0-macosarm64.tar.xz" "${TMP}/browser-body.md"
grep -Fq "browser-runtime-manifest.json" "${TMP}/browser-body.md"

rm -f "${BR}/zhuye-browser-cef-0.1.0-linux64.tar.xz"
if python3 "$GEN_NOTES" --mode browser-runtime --tag browser-runtime-v0.1.0 --assets-dir "$BR" --out "${TMP}/fail-browser.md" >/dev/null 2>&1; then
  echo "FAIL: expected fail-closed error when browser runtime archive is missing" >&2
  exit 1
fi

echo "PASS: release workflow make_latest & fail-closed matrix tests verified (3/3 cases)"
