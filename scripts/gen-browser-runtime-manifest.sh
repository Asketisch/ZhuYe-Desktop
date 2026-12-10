#!/usr/bin/env bash
# gen-browser-runtime-manifest.sh —— 汇总多平台 CEF 浏览器扩展包并生成 browser-runtime-manifest.json。
#
# 用法：
#   bash scripts/gen-browser-runtime-manifest.sh [options] <assets_dir> [out_json]
#
# 说明：
#   - 扫描 <assets_dir> 下 zhuye-browser-cef-*-<platform>.tar.* 归档及其可选 .meta.json 边车信息
#   - 输出符合 crates/zhuye-desktop-host BrowserRuntimeManifest 结构的 camelCase 清单
#   - 支持 --require-platforms=macosarm64,macosx64,windows64,windowsarm64,linux64 强校验

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

REQUIRE_PLATFORMS=""
RELEASE_VERSION="0.1.0"
RELEASE_TAG=""
CEF_VERSION="158.0.7+g8900448+chromium-158.0.8127.108"
IPC_PROTOCOL_VERSION=""

usage() {
  cat <<'EOF'
Usage: bash scripts/gen-browser-runtime-manifest.sh [options] <assets_dir> [out_json]

Options:
  --release-version=VER        Default release version (default: 0.1.0)
  --release-tag=TAG            GitHub Release tag owning these assets (default: browser-runtime-v<VER>)
  --cef-version=VER            Default CEF version
  --ipc-version=NUM            Expected zhuye-browser-ipc version (auto-read if omitted)
  --require-platforms=LIST     Comma-separated required platform slugs
  -h, --help                   Show this help
EOF
}

POSITIONAL=()
while [ $# -gt 0 ]; do
  arg="$1"
  case "$arg" in
    --release-version=*) RELEASE_VERSION="${arg#--release-version=}" ;;
    --release-tag=*)     RELEASE_TAG="${arg#--release-tag=}" ;;
    --cef-version=*)     CEF_VERSION="${arg#--cef-version=}" ;;
    --ipc-version=*)     IPC_PROTOCOL_VERSION="${arg#--ipc-version=}" ;;
    --require-platforms=*) REQUIRE_PLATFORMS="${arg#--require-platforms=}" ;;
    -h|--help) usage; exit 0 ;;
    -*)
      echo "ERROR: 未知参数: ${arg}" >&2
      usage >&2
      exit 2
      ;;
    *)
      POSITIONAL+=("$arg")
      ;;
  esac
  shift
done

if [ "${#POSITIONAL[@]}" -lt 1 ] || [ "${#POSITIONAL[@]}" -gt 2 ]; then
  usage >&2
  exit 2
fi

ASSETS_DIR="${POSITIONAL[0]}"
OUT_JSON="${POSITIONAL[1]:-${ASSETS_DIR}/browser-runtime-manifest.json}"

if [ ! -d "$ASSETS_DIR" ]; then
  echo "ERROR: 产物目录不存在: ${ASSETS_DIR}" >&2
  exit 1
fi

command -v python3 >/dev/null 2>&1 || {
  echo "ERROR: 需要 python3 来生成 browser-runtime-manifest.json" >&2
  exit 1
}

if [ -z "$IPC_PROTOCOL_VERSION" ]; then
  IPC_PROTOCOL_VERSION="$(python3 - "$REPO_ROOT/crates/zhuye-browser-ipc/src/lib.rs" <<'PY'
import pathlib, re, sys
text = pathlib.Path(sys.argv[1]).read_text(encoding="utf-8")
m = re.search(r"pub\s+const\s+IPC_PROTOCOL_VERSION\s*:\s*u32\s*=\s*(\d+)\s*;", text)
print(m.group(1) if m else "1")
PY
)"
fi

python3 - "$ASSETS_DIR" "$OUT_JSON" "$RELEASE_VERSION" "$RELEASE_TAG" "$CEF_VERSION" "$IPC_PROTOCOL_VERSION" "$REQUIRE_PLATFORMS" <<'PY'
import datetime
import hashlib
import json
import os
import pathlib
import re
import sys

assets_dir = pathlib.Path(sys.argv[1])
out_json = pathlib.Path(sys.argv[2])
default_release = sys.argv[3].strip().lstrip("v")
explicit_tag = sys.argv[4].strip()
default_cef = sys.argv[5].strip()
default_ipc = int(sys.argv[6].strip())
require_platforms = [p.strip() for p in sys.argv[7].split(",") if p.strip()]

known_platforms = (
    "macosarm64",
    "macosx64",
    "windows64",
    "windowsarm64",
    "linux64",
    "linuxarm64",
)

def default_layout(platform: str) -> tuple[str, str]:
    if platform.startswith("macos"):
        return ("ZhuyeBrowserHost.app/Contents/MacOS/zhuye-browser-host", "ZhuyeBrowserHost.app/Contents/Frameworks")
    if platform.startswith("windows"):
        return ("zhuye-browser-host.exe", ".")
    return ("zhuye-browser-host", ".")

def sha256_and_size(path: pathlib.Path) -> tuple[str, int]:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest(), path.stat().st_size

archives = []
for root, _, filenames in os.walk(assets_dir):
    for fn in sorted(filenames):
        if fn.endswith((".tar.xz", ".tar.gz", ".tar.bz2")) and fn.startswith("zhuye-browser-cef-"):
            archives.append(pathlib.Path(root) / fn)

if not archives:
    print(f"ERROR: 目录 {assets_dir} 下未发现任何 zhuye-browser-cef-*.tar.* 归档", file=sys.stderr)
    sys.exit(1)

platforms: dict[str, dict] = {}
release_ver = default_release
cef_ver = default_cef
ipc_ver = default_ipc

for arc in archives:
    meta_sidecar = arc.parent / f"{arc.name}.meta.json"
    sidecar_meta = {}
    if meta_sidecar.is_file():
        sidecar_meta = json.loads(meta_sidecar.read_text(encoding="utf-8"))

    plat = sidecar_meta.get("platform")
    if not plat:
        m = re.match(r"^zhuye-browser-cef-.+-([a-z0-9]+)\.tar\.(?:xz|gz|bz2)$", arc.name)
        plat = m.group(1) if m else None
    if plat not in known_platforms:
        print(f"WARN: 跳过未识别平台的归档 {arc.name} (platform={plat})", file=sys.stderr)
        continue

    sha, size_bytes = sha256_and_size(arc)
    def_sidecar, def_cef = default_layout(plat)
    release_ver = sidecar_meta.get("releaseVersion") or release_ver
    cef_ver = sidecar_meta.get("cefVersion") or cef_ver
    ipc_ver = int(sidecar_meta.get("ipcProtocolVersion") or ipc_ver)

    platforms[plat] = {
        "filename": arc.name,
        "sha256": sha,
        "sizeBytes": size_bytes,
        "sidecarRelPath": sidecar_meta.get("sidecarRelPath") or def_sidecar,
        "cefRelPath": sidecar_meta.get("cefRelPath") or def_cef,
        "cefOsr": bool(sidecar_meta.get("cefOsr", True)),
    }

missing = [p for p in require_platforms if p not in platforms]
if missing:
    print(f"ERROR: 缺少必需平台归档: {', '.join(missing)}", file=sys.stderr)
    sys.exit(1)

if not platforms:
    print("ERROR: 未收集到任何有效平台条目", file=sys.stderr)
    sys.exit(1)

release_tag = explicit_tag or f"browser-runtime-v{release_ver}"
manifest = {
    "schemaVersion": 1,
    "releaseVersion": release_ver,
    "releaseTag": release_tag,
    "cefVersion": cef_ver,
    "ipcProtocolVersion": ipc_ver,
    "generatedAt": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    "platforms": platforms,
}

out_json.parent.mkdir(parents=True, exist_ok=True)
out_json.write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
print(f"OK: generated {out_json} with platforms: {', '.join(sorted(platforms))}")
PY
