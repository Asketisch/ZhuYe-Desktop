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

# ── 用例 1：全平台完整产物（macOS 双架构 dmg、Linux x64/arm64 deb+AppImage、Windows x64/arm64 setup+msi+exe）──
FULL_DIR="${TMP}/full"
mkdir -p "$FULL_DIR"
printf 'arm64-dmg-payload'       > "${FULL_DIR}/ZhuYe_0.0.8_arm64.dmg"
printf 'x64-dmg-payload'         > "${FULL_DIR}/ZhuYe_0.0.8_x86_64.dmg"
printf 'linux-deb-payload'       > "${FULL_DIR}/zhuye-desktop_0.0.8_amd64.deb"
printf 'linux-appimg-payload'    > "${FULL_DIR}/ZhuYe_0.0.8_x86_64.AppImage"
printf 'linux-arm-deb-payload'   > "${FULL_DIR}/zhuye-desktop_0.0.8_arm64.deb"
printf 'linux-arm-appimg'        > "${FULL_DIR}/ZhuYe_0.0.8_aarch64.AppImage"
printf 'win-x64-setup'           > "${FULL_DIR}/ZhuYe_0.0.8_x64-setup.exe"
printf 'win-x64-msi'          > "${FULL_DIR}/ZhuYe_0.0.8_x64_en-US.msi"
printf 'win-x64-exe'          > "${FULL_DIR}/ZhuYe_0.0.8_x64.exe"
printf 'win-arm64-setup'      > "${FULL_DIR}/ZhuYe_0.0.8_arm64-setup.exe"
printf 'win-arm64-msi'        > "${FULL_DIR}/ZhuYe_0.0.8_arm64_en-US.msi"
printf 'win-arm64-exe'        > "${FULL_DIR}/ZhuYe_0.0.8_arm64.exe"

FULL_OUT="${FULL_DIR}/latest.json"
bash "$GEN" --require-formats=dmg,deb,appimage,setup,msi,exe "$FULL_DIR" "v0.0.8" "ZhuYe-Family/ZhuYe-Desktop" "$FULL_OUT" >/dev/null

python3 - "$FULL_OUT" "$FULL_DIR" <<'PY'
import hashlib, json, pathlib, sys

data = json.loads(pathlib.Path(sys.argv[1]).read_text(encoding="utf-8"))
assets = pathlib.Path(sys.argv[2])

assert data["version"] == "0.0.8", data
assert data["tag"] == "v0.0.8", data
expected_keys = {
    "darwin-arm64",
    "darwin-aarch64",
    "darwin-x86_64",
    "linux-x86_64",
    "linux-arm64",
    "linux-aarch64",
    "windows-x86_64",
    "windows-arm64",
    "windows-aarch64",
}
assert expected_keys.issubset(data["platforms"]), data["platforms"]
assert "windows-x86" not in data["platforms"]
assert "windows-i686" not in data["platforms"]

assert data["platforms"]["darwin-arm64"] == data["platforms"]["darwin-aarch64"]
assert data["platforms"]["linux-arm64"] == data["platforms"]["linux-aarch64"]
assert data["platforms"]["windows-arm64"] == data["platforms"]["windows-aarch64"]

assert data["platforms"]["linux-x86_64"]["format"] == "appimage"
assert set(data["platforms"]["linux-x86_64"]["packages"]) == {"appimage", "deb"}
assert data["platforms"]["linux-arm64"]["format"] == "appimage"
assert set(data["platforms"]["linux-arm64"]["packages"]) == {"appimage", "deb"}
assert data["platforms"]["linux-arm64"]["packages"]["deb"]["filename"] == "zhuye-desktop_0.0.8_arm64.deb"
assert data["platforms"]["linux-arm64"]["packages"]["appimage"]["filename"] == "ZhuYe_0.0.8_aarch64.AppImage"

for win_plat, token in (
    ("windows-x86_64", "x64"),
    ("windows-arm64", "arm64"),
):
    entry = data["platforms"][win_plat]
    assert entry["format"] == "setup", entry
    assert set(entry["packages"]) == {"setup", "msi", "exe"}, entry
    assert f"_{token}-setup.exe" in entry["packages"]["setup"]["filename"], entry
    assert f"_{token}_en-US.msi" in entry["packages"]["msi"]["filename"], entry
    assert f"_{token}.exe" in entry["packages"]["exe"]["filename"], entry

for plat, entry in data["platforms"].items():
    for fmt, pkg in entry["packages"].items():
        file_path = assets / pkg["filename"]
        assert file_path.is_file(), f"missing {plat}:{fmt} -> {file_path}"
        expected_sha = hashlib.sha256(file_path.read_bytes()).hexdigest()
        assert pkg["sha256"] == expected_sha, f"sha mismatch for {pkg['filename']}"
        assert pkg["size"] == file_path.stat().st_size, f"size mismatch for {pkg['filename']}"
        assert pkg["url"] == f"https://github.com/ZhuYe-Family/ZhuYe-Desktop/releases/download/v0.0.8/{pkg['filename']}"
PY

# ── 用例 2：发布契约（Windows 仅 setup+msi、无裸便携 .exe）与 x86_64 非误匹配 ──
REL_DIR="${TMP}/release"
mkdir -p "$REL_DIR"
printf 'arm64-dmg'   > "${REL_DIR}/ZhuYe_0.0.8_arm64.dmg"
printf 'x64-dmg'     > "${REL_DIR}/ZhuYe_0.0.8_x86_64.dmg"
printf 'deb'         > "${REL_DIR}/zhuye-desktop_0.0.8_amd64.deb"
printf 'appimg'      > "${REL_DIR}/ZhuYe_0.0.8_x86_64.AppImage"
printf 'arm-deb'     > "${REL_DIR}/zhuye-desktop_0.0.8_arm64.deb"
printf 'arm-appimg'  > "${REL_DIR}/ZhuYe_0.0.8_aarch64.AppImage"
printf 'x64-setup'   > "${REL_DIR}/ZhuYe_0.0.8_x86_64-setup.exe"
printf 'x64-msi'     > "${REL_DIR}/ZhuYe_0.0.8_x86_64_en-US.msi"
printf 'arm64-setup' > "${REL_DIR}/ZhuYe_0.0.8_arm64-setup.exe"
printf 'arm64-msi'   > "${REL_DIR}/ZhuYe_0.0.8_arm64_en-US.msi"

REL_OUT="${REL_DIR}/latest.json"
bash "$GEN" --require-formats=dmg,deb,appimage,setup,msi "$REL_DIR" "v0.0.8" "ZhuYe-Family/ZhuYe-Desktop" "$REL_OUT" >/dev/null
python3 - "$REL_OUT" <<'PY'
import json, pathlib, sys
data = json.loads(pathlib.Path(sys.argv[1]).read_text(encoding="utf-8"))
assert data["platforms"]["windows-x86_64"]["packages"]["setup"]["filename"] == "ZhuYe_0.0.8_x86_64-setup.exe"
assert data["platforms"]["windows-arm64"]["packages"]["setup"]["filename"] == "ZhuYe_0.0.8_arm64-setup.exe"
assert "exe" not in data["platforms"]["windows-x86_64"]["packages"]
PY

if bash "$GEN" --require-formats=exe "$REL_DIR" "v0.0.8" "ZhuYe-Family/ZhuYe-Desktop" "$REL_OUT" >/dev/null 2>&1; then
  echo "FAIL: expected non-zero when --require-formats=exe is missing" >&2
  exit 1
fi

# ── 用例 3：单格式回退允许无 --require-formats 时通过 ──
FALLBACK_DIR="${TMP}/fallback"
mkdir -p "$FALLBACK_DIR"
printf 'arm64'     > "${FALLBACK_DIR}/ZhuYe_0.0.8_arm64.dmg"
printf 'x64'       > "${FALLBACK_DIR}/ZhuYe_0.0.8_x86_64.dmg"
printf 'deb'       > "${FALLBACK_DIR}/zhuye-desktop_0.0.8_amd64.deb"
printf 'arm-deb'   > "${FALLBACK_DIR}/zhuye-desktop_0.0.8_arm64.deb"
printf 'win-x64'   > "${FALLBACK_DIR}/ZhuYe_0.0.8_x64.exe"
printf 'win-arm64' > "${FALLBACK_DIR}/ZhuYe_0.0.8_arm64_en-US.msi"

FALLBACK_OUT="${FALLBACK_DIR}/latest.json"
bash "$GEN" "$FALLBACK_DIR" "0.0.8" "ZhuYe-Family/ZhuYe-Desktop" "$FALLBACK_OUT" >/dev/null

python3 - "$FALLBACK_OUT" <<'PY'
import json, pathlib, sys

data = json.loads(pathlib.Path(sys.argv[1]).read_text(encoding="utf-8"))
assert data["platforms"]["linux-x86_64"]["format"] == "deb"
assert data["platforms"]["linux-arm64"]["format"] == "deb"
assert data["platforms"]["windows-x86_64"]["format"] == "exe"
assert data["platforms"]["windows-arm64"]["format"] == "msi"
PY

# 但带 --require-formats=setup 或 appimage 时因缺完整架构包必须强失败
if bash "$GEN" --require-formats=setup "$FALLBACK_DIR" "0.0.8" "ZhuYe-Family/ZhuYe-Desktop" "$FALLBACK_OUT" >/dev/null 2>&1; then
  echo "FAIL: expected non-zero when --require-formats=setup is incomplete across Windows arches" >&2
  exit 1
fi
if bash "$GEN" --require-formats=appimage "$FALLBACK_DIR" "0.0.8" "ZhuYe-Family/ZhuYe-Desktop" "$FALLBACK_OUT" >/dev/null 2>&1; then
  echo "FAIL: expected non-zero when --require-formats=appimage is missing on Linux" >&2
  exit 1
fi

# ── 用例 4：缺失任意必需架构（如 windows-arm64 或 linux-arm64）必须失败退出 ───────────────────────
MISSING_DIR="${TMP}/missing"
mkdir -p "$MISSING_DIR"
printf 'arm64'   > "${MISSING_DIR}/ZhuYe_0.0.8_arm64.dmg"
printf 'x64'     > "${MISSING_DIR}/ZhuYe_0.0.8_x86_64.dmg"
printf 'deb'     > "${MISSING_DIR}/zhuye-desktop_0.0.8_amd64.deb"
printf 'arm-deb' > "${MISSING_DIR}/zhuye-desktop_0.0.8_arm64.deb"
printf 'x64-msi' > "${MISSING_DIR}/ZhuYe_0.0.8_x64_en-US.msi"

if bash "$GEN" "$MISSING_DIR" "0.0.8" "ZhuYe-Family/ZhuYe-Desktop" "${MISSING_DIR}/latest.json" >/dev/null 2>&1; then
  echo "FAIL: expected non-zero when windows-arm64 asset is missing" >&2
  exit 1
fi

MISSING_LINUX_ARM="${TMP}/missing-linux-arm"
mkdir -p "$MISSING_LINUX_ARM"
printf 'arm64'     > "${MISSING_LINUX_ARM}/ZhuYe_0.0.8_arm64.dmg"
printf 'x64'       > "${MISSING_LINUX_ARM}/ZhuYe_0.0.8_x86_64.dmg"
printf 'deb'       > "${MISSING_LINUX_ARM}/zhuye-desktop_0.0.8_amd64.deb"
printf 'x64-msi'   > "${MISSING_LINUX_ARM}/ZhuYe_0.0.8_x64_en-US.msi"
printf 'arm64-msi' > "${MISSING_LINUX_ARM}/ZhuYe_0.0.8_arm64_en-US.msi"

if bash "$GEN" "$MISSING_LINUX_ARM" "0.0.8" "ZhuYe-Family/ZhuYe-Desktop" "${MISSING_LINUX_ARM}/latest.json" >/dev/null 2>&1; then
  echo "FAIL: expected non-zero when linux-arm64 asset is missing" >&2
  exit 1
fi

echo "PASS: gen-latest-json multi-platform contract verified (4/4 cases)"
