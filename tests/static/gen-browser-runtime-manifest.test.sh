#!/usr/bin/env bash
# 验证 browser-runtime 打包与跨平台清单生成契约（脚本语法、--skip-build 组装与缺失强校验）。
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
PKG="${ROOT}/scripts/package-browser-runtime.sh"
GEN="${ROOT}/scripts/gen-browser-runtime-manifest.sh"

command -v python3 >/dev/null 2>&1 || {
  echo "SKIP: gen-browser-runtime-manifest test requires python3"
  exit 0
}

bash -n "$PKG"
bash -n "$GEN"

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

# ── 用例 1：全五平台扩展包清单生成 + SHA256/layout/protocol 版本校验 ──
FULL="${TMP}/full"
mkdir -p "$FULL"
printf 'mac-arm-xz' > "${FULL}/zhuye-browser-cef-0.1.0-macosarm64.tar.xz"
printf 'mac-x64-xz' > "${FULL}/zhuye-browser-cef-0.1.0-macosx64.tar.xz"
printf 'win-x64-xz' > "${FULL}/zhuye-browser-cef-0.1.0-windows64.tar.xz"
printf 'win-arm-xz' > "${FULL}/zhuye-browser-cef-0.1.0-windowsarm64.tar.xz"
printf 'lin-x64-xz' > "${FULL}/zhuye-browser-cef-0.1.0-linux64.tar.xz"

OUT="${FULL}/browser-runtime-manifest.json"
bash "$GEN" \
  --release-version=0.1.0 \
  --require-platforms=macosarm64,macosx64,windows64,windowsarm64,linux64 \
  "$FULL" "$OUT" >/dev/null

python3 - "$OUT" "$FULL" <<'PY'
import hashlib, json, pathlib, sys

doc = json.loads(pathlib.Path(sys.argv[1]).read_text(encoding="utf-8"))
root = pathlib.Path(sys.argv[2])

assert doc["schemaVersion"] == 1, doc
assert doc["releaseVersion"] == "0.1.0", doc
assert doc["releaseTag"] == "browser-runtime-v0.1.0", doc
assert doc["ipcProtocolVersion"] >= 1, doc
assert set(doc["platforms"]) == {"macosarm64", "macosx64", "windows64", "windowsarm64", "linux64"}, doc["platforms"]

for slug, entry in doc["platforms"].items():
    p = root / entry["filename"]
    assert entry["sha256"] == hashlib.sha256(p.read_bytes()).hexdigest()
    assert entry["sizeBytes"] == p.stat().st_size
    assert entry["cefOsr"] is True
    if slug.startswith("macos"):
        assert entry["sidecarRelPath"] == "ZhuyeBrowserHost.app/Contents/MacOS/zhuye-browser-host"
        assert entry["cefRelPath"] == "ZhuyeBrowserHost.app/Contents/Frameworks"
    elif slug.startswith("windows"):
        assert entry["sidecarRelPath"] == "zhuye-browser-host.exe"
        assert entry["cefRelPath"] == "."
    else:
        assert entry["sidecarRelPath"] == "zhuye-browser-host"
        assert entry["cefRelPath"] == "."
PY

# ── 用例 2：缺失必选平台时必须失败退出 ──
MISSING="${TMP}/missing"
mkdir -p "$MISSING"
printf 'only-mac' > "${MISSING}/zhuye-browser-cef-0.1.0-macosarm64.tar.xz"
if bash "$GEN" --require-platforms=macosarm64,linux64 "$MISSING" >/dev/null 2>&1; then
  echo "FAIL: expected non-zero when required platform linux64 is missing" >&2
  exit 1
fi

# ── 用例 3：--skip-build 模拟汇编并验证归档与 .meta.json ──
MOCK_BIN="${TMP}/bin"
MOCK_CEF="${TMP}/cef-sdk"
MOCK_OUT="${TMP}/out"
mkdir -p "$MOCK_BIN" "$MOCK_CEF" "$MOCK_OUT"
HOST_OS="$(uname -s)"
if [ "$HOST_OS" = "Darwin" ]; then
  PLAT="macosarm64"
  printf '#!/bin/sh\necho ok\n' > "${MOCK_BIN}/zhuye-browser-host"
  chmod +x "${MOCK_BIN}/zhuye-browser-host"
  mkdir -p "${MOCK_CEF}/Chromium Embedded Framework.framework"
  printf 'fw' > "${MOCK_CEF}/Chromium Embedded Framework.framework/Chromium Embedded Framework"
else
  PLAT="linux64"
  printf '#!/bin/sh\necho ok\n' > "${MOCK_BIN}/zhuye-browser-host"
  chmod +x "${MOCK_BIN}/zhuye-browser-host"
  printf 'so' > "${MOCK_CEF}/libcef.so"
fi

bash "$PKG" --skip-build --platform="$PLAT" --binary-dir="$MOCK_BIN" --cef-dir="$MOCK_CEF" --out-dir="$MOCK_OUT" >/dev/null
[ -f "${MOCK_OUT}/zhuye-browser-cef-0.1.0-${PLAT}.tar.xz" ]
[ -f "${MOCK_OUT}/zhuye-browser-cef-0.1.0-${PLAT}.tar.xz.meta.json" ]
bash "$GEN" --require-platforms="$PLAT" "$MOCK_OUT" >/dev/null

echo "PASS: browser-runtime packaging & manifest contract verified (3/3 cases)"
