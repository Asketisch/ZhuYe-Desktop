#!/usr/bin/env bash
# package-browser-runtime.sh —— 独立编译并打包 `zhuye-browser-host`（`--features cef-osr`）+ 精简 CEF 运行时为 `.tar.xz`。
#
# 用法：
#   bash scripts/package-browser-runtime.sh [options]
#
# 说明：
#   - 产出的扩展包发布于独立 GitHub Release tag（browser-runtime-v*），
#     避免内置 100+ MB CEF 膨胀主安装包，并支持多路 GitHub 加速代理、断点续传与离线导入。
#   - 同时输出 `<archive>.meta.json` 供 gen-browser-runtime-manifest.sh 汇总跨平台清单。

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

PLATFORM=""
RELEASE_VERSION="${ZHUYE_BROWSER_RUNTIME_VERSION:-0.1.0}"
CEF_VERSION="158.0.7+g8900448+chromium-158.0.8127.108"
TARGET_TRIPLE=""
CEF_DIR_OVERRIDE="${ZHUYE_CEF_DIR:-${CEF_PATH:-}}"
OUT_DIR="${REPO_ROOT}/dist/browser-runtime"
BINARY_DIR=""
RUN_SELF_CHECK=false
SKIP_BUILD=false
ENABLE_CEF_OSR=true
SIGNING_IDENTITY="${SIGNING_IDENTITY:--}"

usage() {
  cat <<'EOF'
Usage: bash scripts/package-browser-runtime.sh [options]

Options:
  --platform=SLUG          Target platform slug (macosarm64, macosx64, windows64, windowsarm64, linux64, linuxarm64)
  --release-version=VER    Extension release version without 'v' (default: 0.1.0)
  --cef-version=VER        Pinned CEF version string
  --target=TRIPLE          Explicit Rust target triple (e.g. x86_64-apple-darwin)
  --cef-dir=PATH           Path to extracted/exported CEF runtime directory
  --binary-dir=PATH        Override directory containing prebuilt zhuye-browser-host(+helper)
  --out-dir=PATH           Output directory for .tar.xz and .meta.json (default: dist/browser-runtime)
  --self-check             Run sidecar --self-check after staging bundle
  --skip-build             Skip cargo build (expect --binary-dir or existing target binaries)
  --no-cef-osr             Package fallback sidecar without --features cef-osr (testing only)
  -h, --help               Show this help
EOF
}

for arg in "$@"; do
  case "$arg" in
    --platform=*)        PLATFORM="${arg#--platform=}" ;;
    --release-version=*) RELEASE_VERSION="${arg#--release-version=}" ;;
    --cef-version=*)     CEF_VERSION="${arg#--cef-version=}" ;;
    --target=*)          TARGET_TRIPLE="${arg#--target=}" ;;
    --cef-dir=*)         CEF_DIR_OVERRIDE="${arg#--cef-dir=}" ;;
    --binary-dir=*)      BINARY_DIR="${arg#--binary-dir=}" ;;
    --out-dir=*)         OUT_DIR="${arg#--out-dir=}" ;;
    --self-check)        RUN_SELF_CHECK=true ;;
    --skip-build)        SKIP_BUILD=true ;;
    --no-cef-osr)        ENABLE_CEF_OSR=false ;;
    -h|--help)           usage; exit 0 ;;
    *)
      echo "ERROR: 未知参数: ${arg}" >&2
      usage >&2
      exit 2
      ;;
  esac
done

detect_host_platform() {
  local os arch rust_host ps_arch
  os="$(uname -s)"
  arch="$(uname -m)"
  case "${os}:${arch}" in
    Darwin:arm64|Darwin:aarch64)  echo "macosarm64" ;;
    Darwin:x86_64)                echo "macosx64" ;;
    Linux:x86_64|Linux:amd64)     echo "linux64" ;;
    Linux:aarch64|Linux:arm64)    echo "linuxarm64" ;;
    MINGW*:arm64|MINGW*:aarch64|MSYS*:arm64|MSYS*:aarch64|CYGWIN*:arm64|CYGWIN*:aarch64)
      echo "windowsarm64"
      ;;
    MINGW*:x86_64|MSYS*:x86_64|CYGWIN*:x86_64)
      # Windows ARM64 上的 Git Bash 常在 x64 模拟层运行（uname -m = x86_64），需依次核对真实宿主架构
      case "${TARGET_TRIPLE:-}" in
        aarch64-pc-windows-*) echo "windowsarm64"; return 0 ;;
        x86_64-pc-windows-*)  echo "windows64"; return 0 ;;
      esac
      if [ "$(printf '%s' "${RUNNER_ARCH:-}" | tr '[:upper:]' '[:lower:]')" = "arm64" ]; then
        echo "windowsarm64"; return 0
      fi
      if command -v rustc >/dev/null 2>&1; then
        rust_host="$(rustc -vV 2>/dev/null | sed -n 's/^host: //p' | head -n1 || true)"
        case "$rust_host" in
          aarch64-pc-windows-*) echo "windowsarm64"; return 0 ;;
        esac
      fi
      if command -v powershell.exe >/dev/null 2>&1; then
        ps_arch="$(powershell.exe -NoProfile -NonInteractive -Command '[System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture' 2>/dev/null | tr -d '\r' | tr '[:upper:]' '[:lower:]' || true)"
        if [ "$ps_arch" = "arm64" ]; then
          echo "windowsarm64"; return 0
        fi
      fi
      echo "windows64"
      ;;
    *)
      echo "ERROR: 无法识别宿主平台 ${os}:${arch}，请显式传入 --platform=..." >&2
      exit 1
      ;;
  esac
}

if [ -z "$PLATFORM" ]; then
  PLATFORM="$(detect_host_platform)"
fi

read_ipc_protocol_version() {
  python3 - "$REPO_ROOT/crates/zhuye-browser-ipc/src/lib.rs" <<'PY'
import pathlib, re, sys
text = pathlib.Path(sys.argv[1]).read_text(encoding="utf-8")
m = re.search(r"pub\s+const\s+IPC_PROTOCOL_VERSION\s*:\s*u32\s*=\s*(\d+)\s*;", text)
if not m:
    raise SystemExit("ERROR: 未找到 IPC_PROTOCOL_VERSION 常量")
print(m.group(1))
PY
}

IPC_PROTOCOL_VERSION="$(read_ipc_protocol_version)"

if [ -z "$BINARY_DIR" ]; then
  if [ -n "$TARGET_TRIPLE" ]; then
    BINARY_DIR="${REPO_ROOT}/target/${TARGET_TRIPLE}/release"
  else
    BINARY_DIR="${REPO_ROOT}/target/release"
  fi
fi

if ! $SKIP_BUILD; then
  cargo_args=(
    build --manifest-path "${REPO_ROOT}/Cargo.toml"
    -p zhuye-browser-host
    --release --locked
    --bin zhuye-browser-host
  )
  if [[ "$PLATFORM" == macos* ]]; then
    cargo_args+=(--bin zhuye-browser-helper)
  fi
  if $ENABLE_CEF_OSR; then
    cargo_args+=(--features cef-osr)
  fi
  if [ -n "$TARGET_TRIPLE" ]; then
    cargo_args+=(--target "$TARGET_TRIPLE")
  fi
  echo "▶ 编译 zhuye-browser-host (${PLATFORM}, cef-osr=${ENABLE_CEF_OSR})..."
  cargo "${cargo_args[@]}"
fi

find_cef_dir() {
  local cand
  local search_roots=()
  [ -n "$CEF_DIR_OVERRIDE" ] && search_roots+=("$CEF_DIR_OVERRIDE")
  search_roots+=("$BINARY_DIR" "${REPO_ROOT}/target")
  for root in "${search_roots[@]}"; do
    [ -e "$root" ] || continue
    if [[ "$PLATFORM" == macos* ]]; then
      if [ -d "${root}/Chromium Embedded Framework.framework" ]; then
        printf '%s' "$root"; return 0
      fi
      cand="$(find "$root" -maxdepth 5 -type d -name "Chromium Embedded Framework.framework" 2>/dev/null | head -n 1 || true)"
      if [ -n "$cand" ]; then
        dirname "$cand"; return 0
      fi
    elif [[ "$PLATFORM" == windows* ]]; then
      if [ -f "${root}/libcef.dll" ]; then
        printf '%s' "$root"; return 0
      fi
      cand="$(find "$root" -maxdepth 5 -type f -name "libcef.dll" 2>/dev/null | head -n 1 || true)"
      if [ -n "$cand" ]; then
        dirname "$cand"; return 0
      fi
    else
      if [ -f "${root}/libcef.so" ]; then
        printf '%s' "$root"; return 0
      fi
      cand="$(find "$root" -maxdepth 5 -type f -name "libcef.so" 2>/dev/null | head -n 1 || true)"
      if [ -n "$cand" ]; then
        dirname "$cand"; return 0
      fi
    fi
  done
  return 1
}

CEF_SRC_DIR="$(find_cef_dir || true)"
if [ -z "$CEF_SRC_DIR" ] || [ ! -d "$CEF_SRC_DIR" ]; then
  echo "ERROR: 未找到 CEF 运行时目录（请通过 --cef-dir 或 ZHUYE_CEF_DIR/CEF_PATH 指定）" >&2
  exit 1
fi
echo "▶ 使用 CEF 运行时目录: ${CEF_SRC_DIR}"

STAGE="$(mktemp -d "${TMPDIR:-/tmp}/zhuye-browser-pkg.XXXXXX")"
cleanup() {
  rm -rf "$STAGE" 2>/dev/null || true
}
trap cleanup EXIT

BUNDLE_ROOT="${STAGE}/zhuye-browser-cef-${RELEASE_VERSION}-${PLATFORM}"
mkdir -p "$BUNDLE_ROOT" "$OUT_DIR"

write_helper_plist() {
  local plist_path="$1"
  local exe_name="$2"
  local bundle_id="$3"
  local ui_element="$4"
  cat > "$plist_path" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleDisplayName</key><string>${exe_name}</string>
  <key>CFBundleExecutable</key><string>${exe_name}</string>
  <key>CFBundleIdentifier</key><string>${bundle_id}</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>${exe_name}</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${RELEASE_VERSION}</string>
  <key>CFBundleVersion</key><string>${RELEASE_VERSION}</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSUIElement</key><${ui_element}/>
  <key>LSEnvironment</key><dict><key>MallocNanoZone</key><string>0</string></dict>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
</dict>
</plist>
PLIST
}

trim_locales_dir() {
  local ldir="$1"
  [ -d "$ldir" ] || return 0
  find "$ldir" -maxdepth 1 -type f -name '*.pak' \
    ! -name 'en-US.pak' ! -name 'zh-CN.pak' ! -name 'zh-TW.pak' \
    ! -name 'ja.pak' ! -name 'ko.pak' -delete || true
}

if [[ "$PLATFORM" == macos* ]]; then
  MAIN_BIN="${BINARY_DIR}/zhuye-browser-host"
  HELPER_BIN="${BINARY_DIR}/zhuye-browser-helper"
  [ -f "$HELPER_BIN" ] || HELPER_BIN="$MAIN_BIN"
  [ -f "$MAIN_BIN" ] || { echo "ERROR: 缺少 Sidecar 二进制: ${MAIN_BIN}" >&2; exit 1; }

  APP="${BUNDLE_ROOT}/ZhuyeBrowserHost.app"
  mkdir -p "${APP}/Contents/MacOS" "${APP}/Contents/Frameworks" "${APP}/Contents/Resources"
  install -m 0755 "$MAIN_BIN" "${APP}/Contents/MacOS/zhuye-browser-host"
  write_helper_plist "${APP}/Contents/Info.plist" "zhuye-browser-host" "com.asketisch.zhuyedesktop.browserhost" "true"

  if command -v ditto >/dev/null 2>&1; then
    ditto "${CEF_SRC_DIR}/Chromium Embedded Framework.framework" \
      "${APP}/Contents/Frameworks/Chromium Embedded Framework.framework"
  else
    cp -a "${CEF_SRC_DIR}/Chromium Embedded Framework.framework" \
      "${APP}/Contents/Frameworks/Chromium Embedded Framework.framework"
  fi

  for suffix in "Helper" "Helper (GPU)" "Helper (Renderer)" "Helper (Plugin)" "Helper (Alerts)"; do
    hname="ZhuyeBrowserHost ${suffix}"
    happ="${APP}/Contents/Frameworks/${hname}.app"
    mkdir -p "${happ}/Contents/MacOS"
    install -m 0755 "$HELPER_BIN" "${happ}/Contents/MacOS/${hname}"
    slug="$(echo "$suffix" | tr ' ()' '---' | tr '[:upper:]' '[:lower:]' | tr -s '-' | sed 's/-$//')"
    write_helper_plist "${happ}/Contents/Info.plist" "$hname" "com.asketisch.zhuyedesktop.browser-${slug}" "true"
  done

  if command -v codesign >/dev/null 2>&1; then
    codesign --force --sign "$SIGNING_IDENTITY" "${APP}/Contents/Frameworks/Chromium Embedded Framework.framework"
    for suffix in "Helper" "Helper (GPU)" "Helper (Renderer)" "Helper (Plugin)" "Helper (Alerts)"; do
      codesign --force --sign "$SIGNING_IDENTITY" "${APP}/Contents/Frameworks/ZhuyeBrowserHost ${suffix}.app"
    done
    codesign --force --deep --sign "$SIGNING_IDENTITY" "$APP"
    codesign --verify --deep --strict "$APP"
  fi

  SIDECAR_REL="ZhuyeBrowserHost.app/Contents/MacOS/zhuye-browser-host"
  CEF_REL="ZhuyeBrowserHost.app/Contents/Frameworks"
elif [[ "$PLATFORM" == windows* ]]; then
  MAIN_BIN="${BINARY_DIR}/zhuye-browser-host.exe"
  [ -f "$MAIN_BIN" ] || { echo "ERROR: 缺少 Sidecar 二进制: ${MAIN_BIN}" >&2; exit 1; }
  install -m 0755 "$MAIN_BIN" "${BUNDLE_ROOT}/zhuye-browser-host.exe"
  for item in libcef.dll chrome_elf.dll d3dcompiler_47.dll dxcompiler.dll dxil.dll \
      libEGL.dll libGLESv2.dll vk_swiftshader.dll vk_swiftshader_icd.json vulkan-1.dll \
      icudtl.dat snapshot_blob.bin v8_context_snapshot.bin \
      resources.pak chrome_100_percent.pak chrome_200_percent.pak; do
    [ -e "${CEF_SRC_DIR}/${item}" ] && cp -a "${CEF_SRC_DIR}/${item}" "${BUNDLE_ROOT}/"
  done
  if [ -d "${CEF_SRC_DIR}/locales" ]; then
    cp -a "${CEF_SRC_DIR}/locales" "${BUNDLE_ROOT}/locales"
    trim_locales_dir "${BUNDLE_ROOT}/locales"
  fi
  SIDECAR_REL="zhuye-browser-host.exe"
  CEF_REL="."
else
  MAIN_BIN="${BINARY_DIR}/zhuye-browser-host"
  [ -f "$MAIN_BIN" ] || { echo "ERROR: 缺少 Sidecar 二进制: ${MAIN_BIN}" >&2; exit 1; }
  install -m 0755 "$MAIN_BIN" "${BUNDLE_ROOT}/zhuye-browser-host"
  for item in libcef.so libEGL.so libGLESv2.so libvk_swiftshader.so vk_swiftshader_icd.json \
      libvulkan.so.1 icudtl.dat snapshot_blob.bin v8_context_snapshot.bin \
      resources.pak chrome_100_percent.pak chrome_200_percent.pak chrome-sandbox; do
    [ -e "${CEF_SRC_DIR}/${item}" ] && cp -a "${CEF_SRC_DIR}/${item}" "${BUNDLE_ROOT}/"
  done
  if [ -d "${CEF_SRC_DIR}/locales" ]; then
    cp -a "${CEF_SRC_DIR}/locales" "${BUNDLE_ROOT}/locales"
    trim_locales_dir "${BUNDLE_ROOT}/locales"
  fi
  SIDECAR_REL="zhuye-browser-host"
  CEF_REL="."
fi

# 写出随包附带的 runtime-meta.json。
python3 - "$BUNDLE_ROOT" "$RELEASE_VERSION" "$CEF_VERSION" "$IPC_PROTOCOL_VERSION" \
  "$PLATFORM" "$SIDECAR_REL" "$CEF_REL" "$ENABLE_CEF_OSR" <<'PY'
import json, pathlib, sys
root = pathlib.Path(sys.argv[1])
meta = {
    "releaseVersion": sys.argv[2],
    "cefVersion": sys.argv[3],
    "ipcProtocolVersion": int(sys.argv[4]),
    "platform": sys.argv[5],
    "source": "github-release",
    "sidecarRelPath": sys.argv[6],
    "cefRelPath": sys.argv[7],
    "cefOsr": sys.argv[8].lower() == "true",
}
(root / "runtime-meta.json").write_text(json.dumps(meta, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
PY

if $RUN_SELF_CHECK; then
  echo "▶ 执行打包自检 (--self-check)..."
  if [[ "$PLATFORM" == linux* ]]; then
    LD_LIBRARY_PATH="${BUNDLE_ROOT}/${CEF_REL}${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
      "${BUNDLE_ROOT}/${SIDECAR_REL}" --cef-dir "${BUNDLE_ROOT}/${CEF_REL}" --self-check
  else
    "${BUNDLE_ROOT}/${SIDECAR_REL}" --cef-dir "${BUNDLE_ROOT}/${CEF_REL}" --self-check
  fi
fi

ARCHIVE_NAME="zhuye-browser-cef-${RELEASE_VERSION}-${PLATFORM}.tar.xz"
ARCHIVE_PATH="${OUT_DIR}/${ARCHIVE_NAME}"
rm -f "$ARCHIVE_PATH"

echo "▶ 压缩归档 ${ARCHIVE_PATH}..."
if command -v xz >/dev/null 2>&1; then
  if [[ "$PLATFORM" == macos* ]]; then
    COPYFILE_DISABLE=1 tar -cJf "$ARCHIVE_PATH" -C "$STAGE" "$(basename "$BUNDLE_ROOT")"
  else
    tar -cJf "$ARCHIVE_PATH" -C "$STAGE" "$(basename "$BUNDLE_ROOT")"
  fi
else
  python3 - "$ARCHIVE_PATH" "$STAGE" "$(basename "$BUNDLE_ROOT")" <<'PY'
import pathlib, sys, tarfile
out_path = pathlib.Path(sys.argv[1])
stage = pathlib.Path(sys.argv[2])
folder = sys.argv[3]
with tarfile.open(out_path, "w:xz", preset=6) as tf:
    tf.add(stage / folder, arcname=folder)
PY
fi

python3 - "$ARCHIVE_PATH" "$RELEASE_VERSION" "$CEF_VERSION" "$IPC_PROTOCOL_VERSION" \
  "$PLATFORM" "$SIDECAR_REL" "$CEF_REL" "$ENABLE_CEF_OSR" <<'PY'
import hashlib, json, pathlib, sys
arc = pathlib.Path(sys.argv[1])
h = hashlib.sha256()
with arc.open("rb") as fh:
    for chunk in iter(lambda: fh.read(1024 * 1024), b""):
        h.update(chunk)
meta = {
    "platform": sys.argv[5],
    "filename": arc.name,
    "sha256": h.hexdigest(),
    "sizeBytes": arc.stat().st_size,
    "releaseVersion": sys.argv[2],
    "cefVersion": sys.argv[3],
    "ipcProtocolVersion": int(sys.argv[4]),
    "sidecarRelPath": sys.argv[6],
    "cefRelPath": sys.argv[7],
    "cefOsr": sys.argv[8].lower() == "true",
}
(arc.parent / f"{arc.name}.meta.json").write_text(
    json.dumps(meta, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
)
print(f"OK: {arc} ({meta['sizeBytes']} bytes, sha256={meta['sha256'][:12]}...)")
PY
