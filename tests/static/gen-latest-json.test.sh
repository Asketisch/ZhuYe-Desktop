#!/usr/bin/env bash
# 验证 gen-latest-json.sh 对纯 Rust GPUI 多平台产物的清单生成与缺失强校验契约。
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
GEN="${ROOT}/scripts/gen-latest-json.sh"

command -v python3 >/dev/null 2>&1 || {
  echo "SKIP: gen-latest-json test requires python3"
  exit 0
}

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

# ── 用例 1：全平台完整产物（含双格式 Linux deb+AppImage、Windows msi+exe）──────────────
FULL_DIR="${TMP}/full"
mkdir -p "$FULL_DIR"
printf 'arm64-dmg-payload'    > "${FULL_DIR}/ZhuYe_0.0.8_arm64.dmg"
printf 'x64-dmg-payload'      > "${FULL_DIR}/ZhuYe_0.0.8_x86_64.dmg"
printf 'linux-deb-payload'    > "${FULL_DIR}/zhuye-desktop_0.0.8_amd64.deb"
printf 'linux-appimg-payload' > "${FULL_DIR}/ZhuYe_0.0.8_x86_64.AppImage"
printf 'win-exe-payload'      > "${FULL_DIR}/ZhuYe_0.0.8_x64.exe"
printf 'win-msi-payload'      > "${FULL_DIR}/ZhuYe_0.0.8_x64_en-US.msi"

FULL_OUT="${FULL_DIR}/latest.json"
bash "$GEN" --require-formats=dmg,deb,appimage,exe,msi "$FULL_DIR" "v0.0.8" "ZhuYe-Family/ZhuYe-Desktop" "$FULL_OUT" >/dev/null

python3 - "$FULL_OUT" "$FULL_DIR" <<'PY'
import hashlib, json, pathlib, sys

data = json.loads(pathlib.Path(sys.argv[1]).read_text(encoding="utf-8"))
assets = pathlib.Path(sys.argv[2])

assert data["version"] == "0.0.8", data
assert data["tag"] == "v0.0.8", data
assert set(["darwin-arm64", "darwin-aarch64", "darwin-x86_64", "linux-x86_64", "windows-x86_64"]).issubset(data["platforms"]), data["platforms"]

assert data["platforms"]["darwin-arm64"] == data["platforms"]["darwin-aarch64"]
assert data["platforms"]["linux-x86_64"]["format"] == "appimage"
assert set(data["platforms"]["linux-x86_64"]["packages"]) == {"appimage", "deb"}
assert data["platforms"]["windows-x86_64"]["format"] == "msi"
assert set(data["platforms"]["windows-x86_64"]["packages"]) == {"msi", "exe"}

for plat, entry in data["platforms"].items():
    for fmt, pkg in entry["packages"].items():
        file_path = assets / pkg["filename"]
        assert file_path.is_file(), f"missing {plat}:{fmt} -> {file_path}"
        expected_sha = hashlib.sha256(file_path.read_bytes()).hexdigest()
        assert pkg["sha256"] == expected_sha, f"sha mismatch for {pkg['filename']}"
        assert pkg["size"] == file_path.stat().st_size, f"size mismatch for {pkg['filename']}"
        assert pkg["url"] == f"https://github.com/ZhuYe-Family/ZhuYe-Desktop/releases/download/v0.0.8/{pkg['filename']}"
PY

# ── 用例 2：单格式回退（Linux 仅 deb，Windows 仅 exe）允许无 --require-formats 时通过 ──
FALLBACK_DIR="${TMP}/fallback"
mkdir -p "$FALLBACK_DIR"
printf 'arm64' > "${FALLBACK_DIR}/ZhuYe_0.0.8_arm64.dmg"
printf 'x64'   > "${FALLBACK_DIR}/ZhuYe_0.0.8_x86_64.dmg"
printf 'deb'   > "${FALLBACK_DIR}/zhuye-desktop_0.0.8_amd64.deb"
printf 'exe'   > "${FALLBACK_DIR}/ZhuYe_0.0.8_x64.exe"

FALLBACK_OUT="${FALLBACK_DIR}/latest.json"
bash "$GEN" "$FALLBACK_DIR" "0.0.8" "ZhuYe-Family/ZhuYe-Desktop" "$FALLBACK_OUT" >/dev/null

python3 - "$FALLBACK_OUT" <<'PY'
import json, pathlib, sys

data = json.loads(pathlib.Path(sys.argv[1]).read_text(encoding="utf-8"))
assert data["platforms"]["linux-x86_64"]["format"] == "deb"
assert data["platforms"]["windows-x86_64"]["format"] == "exe"
PY

# 但带 --require-formats=msi 时应强失败
if bash "$GEN" --require-formats=msi "$FALLBACK_DIR" "0.0.8" "ZhuYe-Family/ZhuYe-Desktop" "$FALLBACK_OUT" >/dev/null 2>&1; then
  echo "FAIL: expected non-zero when --require-formats=msi is missing" >&2
  exit 1
fi

# ── 用例 3：缺失任意平台（如 windows-x86_64）必须失败退出 ────────────────────────────────
MISSING_DIR="${TMP}/missing"
mkdir -p "$MISSING_DIR"
printf 'arm64' > "${MISSING_DIR}/ZhuYe_0.0.8_arm64.dmg"
printf 'x64'   > "${MISSING_DIR}/ZhuYe_0.0.8_x86_64.dmg"
printf 'deb'   > "${MISSING_DIR}/zhuye-desktop_0.0.8_amd64.deb"

if bash "$GEN" "$MISSING_DIR" "0.0.8" "ZhuYe-Family/ZhuYe-Desktop" "${MISSING_DIR}/latest.json" >/dev/null 2>&1; then
  echo "FAIL: expected non-zero when windows-x86_64 asset is missing" >&2
  exit 1
fi

echo "PASS: gen-latest-json multi-platform contract verified (3/3 cases)"
