#!/usr/bin/env bash
# build.sh —— 烛夜（ZhuYe）纯 Rust GPUI 跨平台原生构建入口。
#
# 检测当前操作系统，调用 Cargo 构建 `gpui`（可执行名 `zhuye-desktop`），
# 并按平台输出可分发原生产物：
#   macOS   → ZhuYe.app + codesign(Entitlements) + .dmg
#   Linux   → .deb（以及可选 .AppImage，需 appimagetool）
#   Windows → 图形安装向导（setup，Inno Setup 6）、.msi 安装包（WiX Toolset）与可选便携 .exe
#
# 用法：
#   bash scripts/build.sh                                # 当前系统默认打包
#   bash scripts/build.sh --fast                         # release-fast（无 LTO）
#   bash scripts/build.sh --offline --locked             # 离线锁定构建
#   bash scripts/build.sh --universal                    # macOS arm64 + x86_64
#   bash scripts/build.sh --bundles=app,dmg              # 覆盖打包目标清单（Windows 支持 setup,msi,exe）
#   bash scripts/build.sh --target=x86_64-apple-darwin   # 指定 rustc 目标三元组
#   bash scripts/build.sh --builtin-plugins=kms,shell    # 构建期下载并随包内置指定插件（none 表示清空）
#   bash scripts/build.sh --builtin-plugins-dir=DIR      # 直接复用已预准备的内置插件目录
#   bash scripts/build.sh --sync-app                     # macOS 快速替换 .app 主程序（保留内置 CEF 若已就绪）并重签
#   bash scripts/build.sh --dry-run                      # 仅打印命令不执行
#   bash scripts/build.sh --help
#
# 环境变量覆盖：
#   SIGNING_IDENTITY   macOS 代码签名身份（默认：'-' ad-hoc 签名）
#   CARGO_BUILD_ARGS   额外追加到 cargo build 的参数（空格分隔）
#   ZHUYE_CEF_DIR / CEF_PATH   指定已预解压 CEF SDK 目录（默认自动复用用户级共享缓存目录，避免跨 profile 重复下载解压）
#   CPLUS_INCLUDE_PATH 额外 C++ 标准库头搜索路径（macOS 工具链自愈会自动注入 SDK 内 libc++ 目录，通常无需手动设置）

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$REPO_ROOT"
# shellcheck source=scripts/stage-cef-bundle.sh
source "${REPO_ROOT}/scripts/stage-cef-bundle.sh"

DRY_RUN=false
FAST=false
OFFLINE=false
LOCKED=false
UNIVERSAL=false
SYNC_APP=false
WITH_CEF=true
WITH_REMOTE_HOST=false
BUNDLES_OVERRIDE=""
TARGET_OVERRIDE=""
SIGNING_IDENTITY="${SIGNING_IDENTITY:--}"
STAGE_DIRS=()
COMPARE_COMPRESSION=false
BUILTIN_PLUGINS_OVERRIDE="${ZHUYE_BUILTIN_PLUGINS:-}"
BUILTIN_PLUGINS_DIR="${ZHUYE_BUILTIN_PLUGINS_DIR:-}"
BUILTIN_PLUGINS_STAGE=""
BUILTIN_PLUGINS_STAGE_READY=false

usage() {
  cat <<EOF
Usage: bash scripts/build.sh [options]

Options:
  --fast               Use release-fast profile (no LTO, ~2x faster)
  --offline            Require cached Cargo dependencies and a local matching CEF SDK
  --compare-compression  Build matching reference packages for the artifact gate
  --locked             Pass --locked to cargo build
  --universal          macOS only: build universal arm64+x86_64 binary
  --with-remote-host   Also build remote-host (zhuye-remote-host) in the same cargo invocation
  --bundles=LIST             Override bundle list (macOS: app,dmg | Linux: deb,appimage | Windows: setup,msi,exe)
  --target=TRIPLE            Pass explicit rustc target triple to cargo build
  --builtin-plugins=LIST     Bundle comma-separated plugins from ZhuYe-Plugins ('none' to skip)
  --builtin-plugins-dir=DIR  Stage pre-downloaded plugins from DIR instead of fetching
  --sync-app                 macOS only: rebuild binary into existing ZhuYe.app & re-sign
  --dry-run            Print commands without executing
  -h, --help           Show this help

Env:
  SIGNING_IDENTITY          macOS codesign identity (default: '-' ad-hoc)
  CARGO_BUILD_ARGS          Extra whitespace-separated flags appended to cargo build
  ZHUYE_BUILTIN_PLUGINS     Comma-separated built-in plugins override (mirrors --builtin-plugins)
  ZHUYE_BUILTIN_PLUGINS_DIR Pre-fetched built-in plugins dir override (mirrors --builtin-plugins-dir)
  CPLUS_INCLUDE_PATH        Extra C++ stdlib include path (auto-injected on macOS when the toolchain's libc++ headers are broken)

Per-OS defaults:
  macOS   → app,dmg
  Linux   → deb       (optional: deb,appimage)
  Windows → setup     (optional: setup,msi,exe)
EOF
}

while [ $# -gt 0 ]; do
  arg="$1"
  case "$arg" in
    --fast)        FAST=true ;;
    --offline)     OFFLINE=true ;;
    --compare-compression) COMPARE_COMPRESSION=true ;;
    --locked)      LOCKED=true ;;
    --universal)   UNIVERSAL=true ;;
    --sync-app)    SYNC_APP=true ;;
    --with-cef)    WITH_CEF=true ;; # 默认已内置，保留兼容无报错
    --with-remote-host) WITH_REMOTE_HOST=true ;;
    --dry-run)     DRY_RUN=true ;;
    --no-frontend) echo "NOTE: --no-frontend 已无需使用（纯 Rust GPUI 随 Cargo 编译）" >&2 ;;
    --bundles)     BUNDLES_OVERRIDE="${2:?--bundles requires a value}"; shift ;;
    --bundles=*)   BUNDLES_OVERRIDE="${arg#--bundles=}" ;;
    --target)              TARGET_OVERRIDE="${2:?--target requires a value}"; shift ;;
    --target=*)            TARGET_OVERRIDE="${arg#--target=}" ;;
    --builtin-plugins)     BUILTIN_PLUGINS_OVERRIDE="${2:?--builtin-plugins requires a value}"; shift ;;
    --builtin-plugins=*)   BUILTIN_PLUGINS_OVERRIDE="${arg#--builtin-plugins=}" ;;
    --builtin-plugins-dir) BUILTIN_PLUGINS_DIR="${2:?--builtin-plugins-dir requires a value}"; shift ;;
    --builtin-plugins-dir=*) BUILTIN_PLUGINS_DIR="${arg#--builtin-plugins-dir=}" ;;
    -h|--help)             usage; exit 0 ;;
    *)
      echo "unknown arg: $arg (use --help)" >&2
      exit 1
      ;;
  esac
  shift
done

run_cmd() {
  printf '+ '
  printf '%q ' "$@"
  printf '\n'
  if ! $DRY_RUN; then
    "$@"
  fi
}

human_size() {
  local path="$1"
  if command -v du >/dev/null 2>&1; then
    du -sh "$path" 2>/dev/null | cut -f1
  else
    echo "?"
  fi
}

workspace_version() {
  awk '
    /^\[workspace\.package\]/ { in_sec=1; next }
    /^\[/ { in_sec=0 }
    in_sec && /^version[[:space:]]*=/ {
      sub(/^[^"]*"/, "")
      sub(/".*$/, "")
      print
      exit
    }
  ' "$REPO_ROOT/Cargo.toml"
}

cleanup() {
  local code=$?
  local d
  for d in "${STAGE_DIRS[@]+"${STAGE_DIRS[@]}"}"; do
    [ -n "$d" ] && rm -rf "$d" 2>/dev/null || true
  done
  if [ "$code" -ne 0 ]; then
    echo "build aborted (exit ${code})" >&2
  fi
  exit "$code"
}
trap cleanup EXIT INT TERM

need_cmd() {
  command -v "$1" >/dev/null 2>&1 || {
    echo "missing required tool: ${1}" >&2
    exit 1
  }
}

make_stage_dir() {
  local d
  d="$(mktemp -d "${TMPDIR:-/tmp}/zhuye-build.XXXXXX")"
  STAGE_DIRS+=("$d")
  # 在当前 shell 写回变量，避免命令替换子进程吞掉清理列表。
  printf -v "$1" '%s' "$d"
}

# ── macOS C++ 工具链自愈（AppleClang libc++ 标准头缺失） ──────────────────
# 背景：AppleClang 在 Darwin 上只把「开发者目录」下的 usr/include/c++/v1 当作
# C++ 标准库头搜索路径，并不会回退到 SDK 内的副本。历史 Command Line Tools
# 反复升级/安装可能把该目录覆盖成只含个位数残片的空壳 —— 目录仍在，clang 便
# 认为已定位标准库而不回退，于是任何 C++ 目标都会报 "'atomic' file not found"
# （编译 CEF wrapper 时首当其冲，与 CEF SDK 本身无关）。
# 策略：探测编译器能否解析标准库头；不可解析时定位 SDK 内完整的 libc++ 头目录
# 并经 CPLUS_INCLUDE_PATH 注入 —— clang 直接读取该环境变量，与构建系统无关，
# 覆盖 cargo → cmake → ninja → c++ 全链路，因此无需安装完整 Xcode。
macos_cxx_stdlib_probe() {
  local include_dir="${1:-}" probe_dir probe_src cxx_bin rc=0
  cxx_bin="${CXX:-}"
  if [ -z "$cxx_bin" ]; then
    cxx_bin="c++"
    [ -x /usr/bin/c++ ] && cxx_bin="/usr/bin/c++"
  fi
  make_stage_dir probe_dir
  probe_src="$probe_dir/probe.cc"
  printf '#include <atomic>\n#include <map>\n#include <cassert>\n#include <type_traits>\nint main(){std::atomic<int> c{0};std::map<int,int> m;m[c.load()]=1;return (int)m.size();}\n' > "$probe_src"
  if [ -n "$include_dir" ]; then
    CPLUS_INCLUDE_PATH="$include_dir" "$cxx_bin" -std=c++17 -x c++ -fsyntax-only "$probe_src" >/dev/null 2>&1 || rc=$?
  else
    "$cxx_bin" -std=c++17 -x c++ -fsyntax-only "$probe_src" >/dev/null 2>&1 || rc=$?
  fi
  rm -rf "$probe_dir"
  return "$rc"
}

# 自愈入口：仅 macOS 生效；其它平台直接返回，不做任何探测。
repair_macos_cxx_stdlib() {
  [ "$PLATFORM" = "macos" ] || return 0
  command -v c++ >/dev/null 2>&1 || return 0
  if macos_cxx_stdlib_probe; then
    return 0
  fi
  local dev sdk candidate
  dev="$(xcode-select -p 2>/dev/null || true)"
  sdk="$(xcrun --show-sdk-path 2>/dev/null || true)"
  for candidate in "${dev:+$dev/usr/include/c++/v1}" "${sdk:+$sdk/usr/include/c++/v1}"; do
    [ -n "$candidate" ] || continue
    [ -f "$candidate/atomic" ] || continue
    [ -f "$candidate/map" ] || continue
    # 以候选目录复探一次，避免注入无效路径造成假绿。
    macos_cxx_stdlib_probe "$candidate" || continue
    echo "WARN: C++ 标准库头不可用（开发者目录 usr/include/c++/v1 残缺），已切换到 SDK 内 libc++：${candidate}" >&2
    export CPLUS_INCLUDE_PATH="${candidate}${CPLUS_INCLUDE_PATH:+:${CPLUS_INCLUDE_PATH}}"
    return 0
  done
  echo "ERROR: C++ 标准库头不可用且无法从 SDK 恢复（<atomic> 等标准头缺失）" >&2
  echo "       处理方式：重装 Command Line Tools，或手动设置 CPLUS_INCLUDE_PATH=<SDK>/usr/include/c++/v1" >&2
  exit 1
}

OS_NAME="$(uname -s)"
HOST_ARCH="$(uname -m)"
case "$OS_NAME" in
  Darwin)
    PLATFORM="macos"
    DEFAULT_BUNDLES="app,dmg"
    ;;
  Linux)
    PLATFORM="linux"
    DEFAULT_BUNDLES="deb"
    ;;
  MINGW*|MSYS*|CYGWIN*)
    PLATFORM="windows"
    DEFAULT_BUNDLES="setup"
    ;;
  *)
    echo "unsupported OS: ${OS_NAME}" >&2
    exit 1
    ;;
esac

# macOS：探测并修复被 Command Line Tools 升级残留破坏的 C++ 标准库头，
# 使 CEF wrapper 等 C++ 目标无需完整 Xcode 也能编译。
repair_macos_cxx_stdlib

if $UNIVERSAL && [ "$PLATFORM" != "macos" ]; then
  echo "WARN: --universal is macOS-only; ignoring on ${PLATFORM}" >&2
  UNIVERSAL=false
fi
if $UNIVERSAL && [ -n "$TARGET_OVERRIDE" ]; then
  echo "ERROR: --universal 与 --target 不能同时指定" >&2
  exit 1
fi
if $SYNC_APP && [ "$PLATFORM" != "macos" ]; then
  echo "ERROR: --sync-app 仅支持 macOS" >&2
  exit 1
fi
if $SYNC_APP && [ -n "$BUNDLES_OVERRIDE" ]; then
  echo "WARN: --sync-app 直接更新已有 ZhuYe.app；忽略 --bundles=${BUNDLES_OVERRIDE}" >&2
fi

BUNDLES="${BUNDLES_OVERRIDE:-$DEFAULT_BUNDLES}"

windows_target_arch() {
  local raw="$TARGET_OVERRIDE"
  if [ -z "$raw" ] && command -v rustc >/dev/null 2>&1; then
    raw="$(rustc -vV 2>/dev/null | sed -n 's/^host: //p' | head -n1)"
  fi
  if [ -z "$raw" ] && [ -n "${RUNNER_ARCH:-}" ]; then
    raw="${RUNNER_ARCH}"
  fi
  if [ -z "$raw" ] && command -v powershell.exe >/dev/null 2>&1; then
    raw="$(powershell.exe -NoProfile -NonInteractive -Command '[System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture' 2>/dev/null | tr -d '\r' || true)"
  fi
  if [ -z "$raw" ]; then
    raw="${PROCESSOR_ARCHITEW6432:-${PROCESSOR_ARCHITECTURE:-$HOST_ARCH}}"
  fi
  raw="${raw%%-*}"
  raw="$(printf '%s' "$raw" | tr '[:upper:]' '[:lower:]')"
  case "$raw" in
    aarch64|arm64) echo "arm64" ;;
    i686|i586|x86)
      echo "ERROR: 已停止支持 32 位 Windows（${raw}），请改用 x86_64-pc-windows-msvc 或 aarch64-pc-windows-msvc" >&2
      return 1
      ;;
    *)             echo "x64" ;;
  esac
}

# Windows 提前校验目标架构（fail-fast，拒绝 32 位）；bash 函数须先定义后调用，故置于定义之后
if [ "$PLATFORM" = "windows" ]; then
  windows_target_arch >/dev/null
fi

INNO_CC_BIN=""
# 解析 Inno Setup 6 编译器 ISCC.exe：优先 PATH，其次 Windows 默认安装目录。
resolve_inno_compiler() {
  INNO_CC_BIN=""
  local cmd
  for cmd in ISCC.exe iscc.exe iscc; do
    if command -v "$cmd" >/dev/null 2>&1; then
      INNO_CC_BIN="$(command -v "$cmd")"
      return 0
    fi
  done
  local pf_dir
  for pf_dir in "/c/Program Files (x86)" "/c/Program Files"; do
    if [ -x "${pf_dir}/Inno Setup 6/ISCC.exe" ]; then
      INNO_CC_BIN="${pf_dir}/Inno Setup 6/ISCC.exe"
      return 0
    fi
  done
  # winget 按用户级安装到 %LOCALAPPDATA%\Programs\Inno Setup 6（不入 PATH），需显式探测
  if [ -n "${LOCALAPPDATA:-}" ]; then
    local la_dir
    if command -v cygpath >/dev/null 2>&1; then
      la_dir="$(cygpath -au "${LOCALAPPDATA}")/Programs/Inno Setup 6"
    else
      la_dir="${LOCALAPPDATA}/Programs/Inno Setup 6"
    fi
    if [ -x "${la_dir}/ISCC.exe" ]; then
      INNO_CC_BIN="${la_dir}/ISCC.exe"
      return 0
    fi
  fi
  return 1
}

to_win_path() {
  if command -v cygpath >/dev/null 2>&1; then
    cygpath -aw "$1"
  else
    echo "$1"
  fi
}

WIX_BIN_DIR=""
# 解析可用的 WiX Toolset：优先 PATH，其次 Windows 默认安装目录中的 WiX v3 / v4。
resolve_wix_mode() {
  WIX_BIN_DIR=""
  if command -v candle.exe >/dev/null 2>&1 && command -v light.exe >/dev/null 2>&1; then
    echo "v3"
    return 0
  fi
  if command -v candle >/dev/null 2>&1 && command -v light >/dev/null 2>&1; then
    echo "v3"
    return 0
  fi
  local cand_dir=""
  if [ -n "${WIX:-}" ]; then
    if command -v cygpath >/dev/null 2>&1; then
      cand_dir="$(cygpath -au "${WIX}")"
    else
      cand_dir="${WIX}"
    fi
    cand_dir="${cand_dir%/}/bin"
    if [ -x "${cand_dir}/candle.exe" ] && [ -x "${cand_dir}/light.exe" ]; then
      WIX_BIN_DIR="$cand_dir"
      echo "v3"
      return 0
    fi
  fi
  local pf_dir
  for pf_dir in "/c/Program Files (x86)" "/c/Program Files"; do
    [ -d "$pf_dir" ] || continue
    for cand_dir in "${pf_dir}"/WiX\ Toolset*/bin; do
      if [ -x "${cand_dir}/candle.exe" ] && [ -x "${cand_dir}/light.exe" ]; then
        WIX_BIN_DIR="$cand_dir"
        echo "v3"
        return 0
      fi
    done
  done
  if command -v wix >/dev/null 2>&1 || command -v wix.exe >/dev/null 2>&1; then
    echo "v4"
    return 0
  fi
  return 1
}

validate_bundles() {
  case "$BUNDLES" in
    ''|,*|*,|*,,*)
      echo "ERROR: 无效的 --bundles 清单: '${BUNDLES}'" >&2
      exit 1
      ;;
  esac
  local item seen=","
  local IFS=','
  for item in $BUNDLES; do
    case "$seen" in
      *,"${item}",*)
        echo "ERROR: 重复打包目标 '${item}'" >&2
        exit 1
        ;;
    esac
    seen="${seen}${item},"
    case "${PLATFORM}:${item}" in
      macos:app|macos:dmg) ;;
      linux:deb) ;;
      linux:appimage)
        $DRY_RUN || need_cmd appimagetool
        ;;
      windows:setup)
        if ! $DRY_RUN && ! resolve_inno_compiler; then
          echo "ERROR: 生成 Windows 安装包（setup）需要 Inno Setup 6（ISCC.exe），未检测到安装路径" >&2
          exit 1
        fi
        ;;
      windows:exe) ;;
      windows:msi)
        if ! $DRY_RUN && ! resolve_wix_mode >/dev/null 2>&1; then
          echo "ERROR: 生成 .msi 需要 WiX Toolset（candle/light 或 wix CLI），未检测到安装路径" >&2
          exit 1
        fi
        ;;
      *)
        echo "ERROR: 平台 ${PLATFORM} 不支持打包目标 '${item}'" >&2
        exit 1
        ;;
    esac
  done
}

$SYNC_APP || validate_bundles

PROFILE_DIR="release"
CARGO_FLAGS=(
  build
  --manifest-path "$REPO_ROOT/Cargo.toml"
  -p gpui
  --bin zhuye-desktop
)
if $FAST; then
  PROFILE_DIR="release-fast"
  CARGO_FLAGS+=(--profile release-fast)
else
  CARGO_FLAGS+=(--release)
fi
$OFFLINE && CARGO_FLAGS+=(--offline)
$LOCKED && CARGO_FLAGS+=(--locked)
if [ -n "${CARGO_BUILD_ARGS:-}" ]; then
  read -r -a EXTRA_CARGO_ARGS <<< "$CARGO_BUILD_ARGS"
  CARGO_FLAGS+=("${EXTRA_CARGO_ARGS[@]}")
fi

TARGET_SUBDIR=""
if $UNIVERSAL; then
  TARGET_SUBDIR="universal-apple-darwin/"
elif [ -n "$TARGET_OVERRIDE" ]; then
  TARGET_SUBDIR="${TARGET_OVERRIDE}/"
fi

APP_VERSION="$(workspace_version)"
[ -n "$APP_VERSION" ] || {
  echo "ERROR: 无法从 Cargo.toml 读取 [workspace.package].version" >&2
  exit 1
}

BIN_SUFFIX=""
[ "$PLATFORM" = "windows" ] && BIN_SUFFIX=".exe"
BIN_PATH="$REPO_ROOT/target/${TARGET_SUBDIR}${PROFILE_DIR}/zhuye-desktop${BIN_SUFFIX}"
SIDECAR_BIN_PATH="$REPO_ROOT/target/${TARGET_SUBDIR}${PROFILE_DIR}/zhuye-browser-host${BIN_SUFFIX}"
HELPER_BIN_PATH="$REPO_ROOT/target/${TARGET_SUBDIR}${PROFILE_DIR}/zhuye-browser-helper"
TARGET_BUILD_DIR="$REPO_ROOT/target/${TARGET_SUBDIR}${PROFILE_DIR}/build"
BUNDLE_ROOT="$REPO_ROOT/target/${TARGET_SUBDIR}${PROFILE_DIR}/bundle"

echo "── ZhuYe build (Pure Rust GPUI) ───────────────────────────"
echo "version:       ${APP_VERSION}"
echo "mode:          $([ "$SYNC_APP" = true ] && echo sync-app || echo full)"
echo "platform:      ${PLATFORM} (${OS_NAME}/${HOST_ARCH})"
echo "bundles:       $([ "$SYNC_APP" = true ] && echo '(sync-app)' || echo "${BUNDLES}")"
echo "profile:       ${PROFILE_DIR}"
echo "universal:     ${UNIVERSAL}"
echo "target:        ${TARGET_OVERRIDE:-<host>}"
echo "offline/lock:  ${OFFLINE}/${LOCKED}"
echo "plugins:       ${BUILTIN_PLUGINS_DIR:-${BUILTIN_PLUGINS_OVERRIDE:-<manifest>}}"
echo "dry-run:       ${DRY_RUN}"
echo "───────────────────────────────────────────────────────────"

need_cmd cargo
need_cmd rustc

if ! bash "$REPO_ROOT/scripts/gen-icons.sh" --check >/dev/null 2>&1; then
  echo "WARN: assets/icons/ 与 zhuye-agent/res/logo.png 不一致 —— 可运行 bash scripts/gen-icons.sh 同步" >&2
fi

default_cef_cache_dir() {
  local arch_key="${1:-$HOST_ARCH}"
  local base=""
  case "$PLATFORM" in
    macos)
      base="${HOME}/Library/Caches/zhuye-cef"
      ;;
    windows)
      if [ -n "${LOCALAPPDATA:-}" ] && command -v cygpath >/dev/null 2>&1; then
        base="$(cygpath -au "${LOCALAPPDATA}")/zhuye-cef"
      else
        base="${XDG_CACHE_HOME:-${HOME}/.cache}/zhuye-cef"
      fi
      ;;
    *)
      base="${XDG_CACHE_HOME:-${HOME}/.cache}/zhuye-cef"
      ;;
  esac
  printf '%s/%s-%s' "$base" "$PLATFORM" "$arch_key"
}

resolved_target_arch_key() {
  local raw="${1:-$TARGET_OVERRIDE}"
  if [ -z "$raw" ]; then
    raw="$HOST_ARCH"
  fi
  case "$raw" in
    aarch64-*|arm64*) printf 'arm64' ;;
    x86_64-*|amd64*)  printf 'x86_64' ;;
    *)                printf '%s' "${raw%%-*}" ;;
  esac
}

build_sidecar_args() {
  SIDECAR_FLAGS=(
    build
    --manifest-path "$REPO_ROOT/Cargo.toml"
    -p browser-host
    --bin zhuye-browser-host
    --features cef-osr
  )
  if [ "$PLATFORM" = "macos" ]; then
    SIDECAR_FLAGS+=(--bin zhuye-browser-helper)
  fi
  if $FAST; then SIDECAR_FLAGS+=(--profile release-fast); else SIDECAR_FLAGS+=(--release); fi
  $OFFLINE && SIDECAR_FLAGS+=(--offline)
  $LOCKED && SIDECAR_FLAGS+=(--locked)
  if [ -n "${ZHUYE_CEF_DIR:-}" ] && [ -z "${CEF_PATH:-}" ]; then
    export CEF_PATH="${ZHUYE_CEF_DIR}"
  elif [ -z "${CEF_PATH:-}" ] && [ -z "${ZHUYE_CEF_DIR:-}" ] && ! $UNIVERSAL; then
    export CEF_PATH="$(default_cef_cache_dir "$(resolved_target_arch_key)")"
  fi
}

# Cargo 的 --offline 不约束 cef-dll-sys 的构建脚本，先锁定已解压 SDK。
require_offline_cef() {
  local target="$1" configured="$2" os arch slug candidate
  case "$target" in
    aarch64-apple-darwin) os=macos; arch=aarch64; slug=macosarm64 ;;
    x86_64-apple-darwin) os=macos; arch=x86_64; slug=macosx64 ;;
    x86_64-unknown-linux-gnu) os=linux; arch=x86_64; slug=linux64 ;;
    aarch64-unknown-linux-gnu) os=linux; arch=aarch64; slug=linuxarm64 ;;
    x86_64-pc-windows-msvc) os=windows; arch=x86_64; slug=windows64 ;;
    aarch64-pc-windows-msvc) os=windows; arch=aarch64; slug=windowsarm64 ;;
    *) echo "ERROR: 不支持离线 CEF 目标 $target" >&2; return 1 ;;
  esac
  candidate="$configured/158.0.7/cef_${os}_${arch}"
  [ -f "$candidate/archive.json" ] || candidate="$configured"
  local python_candidate="$candidate"
  if [ "$PLATFORM" = windows ] && command -v cygpath >/dev/null 2>&1; then
    candidate="$(cygpath -m "$candidate")"
    python_candidate="$candidate"
  fi
  python3 - "$python_candidate" "$slug" "$PINNED_CEF_VERSION_DEFAULT" <<'PYCHECK' || return 1
import json, pathlib, sys

# Windows 控制台默认 cp1252/cp936，失败分支的中文 SystemExit 消息会触发
# UnicodeEncodeError 掩盖真实报错；重配为 UTF-8（成功路径无输出不受影响）。
try:
    sys.stderr.reconfigure(encoding="utf-8")
except (AttributeError, ValueError):
    pass
root, slug, version = pathlib.Path(sys.argv[1]), sys.argv[2], sys.argv[3]
try:
    manifest = json.loads((root / "archive.json").read_text())
    expected = f"cef_binary_{version}_{slug}_minimal.tar.bz2"
    if manifest.get("type") != "minimal" or manifest.get("name") != expected:
        raise ValueError("CEF 版本或架构不匹配")
    required = {"macos": "Chromium Embedded Framework.framework/Chromium Embedded Framework",
                "linux": "libcef.so", "windows": "libcef.dll"}
    kind = next(k for k in required if slug.startswith(k))
    for name in (required[kind], "CMakeLists.txt", "include", "libcef_dll"):
        if not (root / name).exists():
            raise ValueError(f"缺少 {name}")
except (OSError, ValueError, KeyError) as exc:
    raise SystemExit(f"ERROR: 离线 CEF SDK 不完整或版本不匹配 {root}: {exc}")
PYCHECK
  printf '%s\n' "$candidate"
}

build_binary() {
  if $OFFLINE && ! $DRY_RUN; then
    if $UNIVERSAL; then
      ZHUYE_CEF_DIR_ARM64="$(require_offline_cef aarch64-apple-darwin "${ZHUYE_CEF_DIR_ARM64:-$(default_cef_cache_dir arm64)}")"
      ZHUYE_CEF_DIR_X64="$(require_offline_cef x86_64-apple-darwin "${ZHUYE_CEF_DIR_X64:-$(default_cef_cache_dir x86_64)}")"
    else
      local offline_target="${TARGET_OVERRIDE:-$(rustc -vV | sed -n 's/^host: //p')}"
      local offline_cache="${CEF_PATH:-${ZHUYE_CEF_DIR:-$(default_cef_cache_dir "$(resolved_target_arch_key)")}}"
      CEF_PATH="$(require_offline_cef "$offline_target" "$offline_cache")" || return 1
      export CEF_PATH
    fi
  fi
  if $UNIVERSAL; then
    if $WITH_REMOTE_HOST; then
      echo "ERROR: --with-remote-host 暂不支持与 --universal 联用" >&2
      exit 2
    fi
    $DRY_RUN || need_cmd lipo
    local t
    for t in aarch64-apple-darwin x86_64-apple-darwin; do
      if command -v rustup >/dev/null 2>&1 && ! rustup target list --installed 2>/dev/null | grep -qx "$t"; then
        run_cmd rustup target add "$t"
      fi
      run_cmd cargo "${CARGO_FLAGS[@]}" --target "$t"
    done
    local arm_bin="$REPO_ROOT/target/aarch64-apple-darwin/${PROFILE_DIR}/zhuye-desktop"
    local x64_bin="$REPO_ROOT/target/x86_64-apple-darwin/${PROFILE_DIR}/zhuye-desktop"
    run_cmd mkdir -p "$(dirname "$BIN_PATH")"
    run_cmd lipo -create "$arm_bin" "$x64_bin" -output "$BIN_PATH"
    if $WITH_CEF; then
      build_sidecar_args
      local arch_cef
      for t in aarch64-apple-darwin x86_64-apple-darwin; do
        if [ "$t" = "aarch64-apple-darwin" ] && [ -n "${ZHUYE_CEF_DIR_ARM64:-}" ]; then
          CEF_PATH="$ZHUYE_CEF_DIR_ARM64" run_cmd cargo "${SIDECAR_FLAGS[@]}" --target "$t"
        elif [ "$t" = "x86_64-apple-darwin" ] && [ -n "${ZHUYE_CEF_DIR_X64:-}" ]; then
          CEF_PATH="$ZHUYE_CEF_DIR_X64" run_cmd cargo "${SIDECAR_FLAGS[@]}" --target "$t"
        else
          unset ZHUYE_CEF_DIR 2>/dev/null || true
          CEF_PATH="$(default_cef_cache_dir "$(resolved_target_arch_key "$t")")" \
            run_cmd cargo "${SIDECAR_FLAGS[@]}" --target "$t"
        fi
      done
      local arm_sc="$REPO_ROOT/target/aarch64-apple-darwin/${PROFILE_DIR}/zhuye-browser-host"
      local x64_sc="$REPO_ROOT/target/x86_64-apple-darwin/${PROFILE_DIR}/zhuye-browser-host"
      local arm_hp="$REPO_ROOT/target/aarch64-apple-darwin/${PROFILE_DIR}/zhuye-browser-helper"
      local x64_hp="$REPO_ROOT/target/x86_64-apple-darwin/${PROFILE_DIR}/zhuye-browser-helper"
      run_cmd lipo -create "$arm_sc" "$x64_sc" -output "$SIDECAR_BIN_PATH"
      run_cmd lipo -create "$arm_hp" "$x64_hp" -output "$HELPER_BIN_PATH"
      unset arch_cef
    fi
  else
    # 修复原因：将主程序、内置 CEF Sidecar 与可选 remote-host 合并为单条 cargo build，
    # 避免 2–3 次独立的依赖图解析与串行链接等待；使用包前缀特征避免污染其它 crate。
    local combined_flags=("${CARGO_FLAGS[@]}")
    if $WITH_CEF; then
      build_sidecar_args
      combined_flags+=(-p browser-host --bin zhuye-browser-host)
      if [ "$PLATFORM" = "macos" ]; then
        combined_flags+=(--bin zhuye-browser-helper)
      fi
      combined_flags+=(--features browser-host/cef-osr)
    fi
    if $WITH_REMOTE_HOST; then
      combined_flags+=(-p remote-host --bin zhuye-remote-host)
    fi
    if [ -n "$TARGET_OVERRIDE" ]; then
      combined_flags+=(--target "$TARGET_OVERRIDE")
    fi
    run_cmd cargo "${combined_flags[@]}"
  fi
}

CEF_STAGED_SRC=""
resolve_cef_src_dir() {
  [ -n "$CEF_STAGED_SRC" ] && return 0
  if $DRY_RUN; then
    CEF_STAGED_SRC="<cef-runtime-dir>"
    return 0
  fi
  if $UNIVERSAL; then
    local arm_dir x64_dir uni_stage arm_cache x64_cache
    arm_cache="$(default_cef_cache_dir "arm64")"
    x64_cache="$(default_cef_cache_dir "x86_64")"
    arm_dir="$(find_target_cef_dir "macos" "$REPO_ROOT/target/aarch64-apple-darwin/${PROFILE_DIR}/build" "$REPO_ROOT/target/aarch64-apple-darwin/${PROFILE_DIR}" "${ZHUYE_CEF_DIR_ARM64:-$arm_cache}")" || true
    x64_dir="$(find_target_cef_dir "macos" "$REPO_ROOT/target/x86_64-apple-darwin/${PROFILE_DIR}/build" "$REPO_ROOT/target/x86_64-apple-darwin/${PROFILE_DIR}" "${ZHUYE_CEF_DIR_X64:-$x64_cache}")" || true
    if [ -z "$arm_dir" ] || [ -z "$x64_dir" ]; then
      echo "ERROR: Universal 打包内置 CEF 需要同时存在 arm64 与 x86_64 CEF 框架（请设 ZHUYE_CEF_DIR_ARM64/X64 或改用单架构 --target）" >&2
      exit 1
    fi
    make_stage_dir uni_stage
    merge_universal_macos_cef "$arm_dir" "$x64_dir" "$uni_stage"
    CEF_STAGED_SRC="$uni_stage"
    return 0
  fi
  CEF_STAGED_SRC="$(find_target_cef_dir "$PLATFORM" "$TARGET_BUILD_DIR" "$(dirname "$SIDECAR_BIN_PATH")" "${ZHUYE_CEF_DIR:-}")" || true
  if [ -z "$CEF_STAGED_SRC" ] || [ ! -d "$CEF_STAGED_SRC" ]; then
    echo "ERROR: 未找到目标平台 (${PLATFORM}) 的内置 CEF 运行时目录（请设置 ZHUYE_CEF_DIR / CEF_PATH 或确保 browser-host --features cef-osr 已下载 SDK）" >&2
    exit 1
  fi
}

resolve_rust_target_triple() {
  if [ -n "$TARGET_OVERRIDE" ]; then
    echo "$TARGET_OVERRIDE"
    return 0
  fi
  case "$PLATFORM" in
    macos)
      case "$HOST_ARCH" in
        arm64|aarch64) echo "aarch64-apple-darwin" ;;
        *)             echo "x86_64-apple-darwin" ;;
      esac
      ;;
    linux)
      case "$HOST_ARCH" in
        arm64|aarch64) echo "aarch64-unknown-linux-gnu" ;;
        *)             echo "x86_64-unknown-linux-gnu" ;;
      esac
      ;;
    windows)
      if [ "$(windows_target_arch)" = "arm64" ]; then
        echo "aarch64-pc-windows-msvc"
      else
        echo "x86_64-pc-windows-msvc"
      fi
      ;;
  esac
}

stage_has_plugins() {
  local dir="$1"
  [ -n "$dir" ] && [ -d "$dir" ] || return 1
  local p
  for p in "$dir"/*; do
    if [ -d "$p" ] && [ -f "${p}/plugin.toml" ]; then
      return 0
    fi
  done
  return 1
}

merge_universal_plugins() {
  local arm_dir="$1" x64_dir="$2" out_dir="$3"
  stage_has_plugins "$arm_dir" || return 0
  mkdir -p "$out_dir"
  local arm_p name x64_p
  for arm_p in "$arm_dir"/*; do
    [ -d "$arm_p" ] && [ -f "${arm_p}/plugin.toml" ] || continue
    name="$(basename "$arm_p")"
    cp -a "$arm_p" "${out_dir}/${name}"
    x64_p="${x64_dir}/${name}"
    if [ -d "${x64_p}/bin/x86_64-apple-darwin" ]; then
      mkdir -p "${out_dir}/${name}/bin"
      rm -rf "${out_dir}/${name}/bin/x86_64-apple-darwin"
      cp -a "${x64_p}/bin/x86_64-apple-darwin" "${out_dir}/${name}/bin/x86_64-apple-darwin"
    elif [ -d "${x64_p}/bin" ]; then
      # 兼容仅含扁平 bin/<exe> 的插件：尝试 lipo 合成为通用 Mach-O
      local f rel other
      for f in "${out_dir}/${name}/bin/"*; do
        [ -f "$f" ] || continue
        rel="$(basename "$f")"
        other="${x64_p}/bin/${rel}"
        if [ -f "$other" ] && file -b "$f" 2>/dev/null | grep -q "Mach-O" && file -b "$other" 2>/dev/null | grep -q "Mach-O"; then
          lipo -create "$f" "$other" -output "${f}.uni" && mv -f "${f}.uni" "$f"
        fi
      done
    fi
  done
}

prepare_builtin_plugins_stage() {
  $BUILTIN_PLUGINS_STAGE_READY && return 0
  BUILTIN_PLUGINS_STAGE_READY=true

  if [ -n "$BUILTIN_PLUGINS_DIR" ]; then
    if ! $DRY_RUN && [ ! -d "$BUILTIN_PLUGINS_DIR" ]; then
      echo "ERROR: --builtin-plugins-dir 指向的目录不存在: ${BUILTIN_PLUGINS_DIR}" >&2
      exit 1
    fi
    if $DRY_RUN; then
      echo "+ reuse builtin plugins dir -> ${BUILTIN_PLUGINS_DIR}"
      BUILTIN_PLUGINS_STAGE="$BUILTIN_PLUGINS_DIR"
      return 0
    fi
    local staged_dir p
    make_stage_dir staged_dir
    for p in "$BUILTIN_PLUGINS_DIR"/*; do
      if [ -d "$p" ] && [ -f "${p}/plugin.toml" ]; then
        cp -a "$p" "${staged_dir}/$(basename "$p")"
      fi
    done
    if stage_has_plugins "$staged_dir"; then
      BUILTIN_PLUGINS_STAGE="$staged_dir"
    fi
    return 0
  fi

  local fetch_script="${REPO_ROOT}/scripts/fetch-builtin-plugins.sh"
  [ -f "$fetch_script" ] || return 0
  local common_flags=()
  [ -n "$BUILTIN_PLUGINS_OVERRIDE" ] && common_flags+=(--plugins "$BUILTIN_PLUGINS_OVERRIDE")
  $OFFLINE && common_flags+=(--offline)
  $DRY_RUN && common_flags+=(--dry-run)

  if $UNIVERSAL; then
    if $DRY_RUN; then
      bash "$fetch_script" --target "aarch64-apple-darwin" "${common_flags[@]+"${common_flags[@]}"}"
      bash "$fetch_script" --target "x86_64-apple-darwin" "${common_flags[@]+"${common_flags[@]}"}"
      return 0
    fi
    local arm_stage x64_stage uni_plugins
    make_stage_dir arm_stage
    make_stage_dir x64_stage
    make_stage_dir uni_plugins
    bash "$fetch_script" --target "aarch64-apple-darwin" --out-dir "$arm_stage" "${common_flags[@]+"${common_flags[@]}"}"
    bash "$fetch_script" --target "x86_64-apple-darwin" --out-dir "$x64_stage" "${common_flags[@]+"${common_flags[@]}"}"
    merge_universal_plugins "$arm_stage" "$x64_stage" "$uni_plugins"
    if stage_has_plugins "$uni_plugins"; then
      BUILTIN_PLUGINS_STAGE="$uni_plugins"
    fi
    return 0
  fi

  local target_triple
  target_triple="$(resolve_rust_target_triple)"
  if $DRY_RUN; then
    bash "$fetch_script" --target "$target_triple" "${common_flags[@]+"${common_flags[@]}"}"
    return 0
  fi
  local single_stage
  make_stage_dir single_stage
  bash "$fetch_script" --target "$target_triple" --out-dir "$single_stage" "${common_flags[@]+"${common_flags[@]}"}"
  if stage_has_plugins "$single_stage"; then
    BUILTIN_PLUGINS_STAGE="$single_stage"
  fi
}

copy_builtin_plugins_tree() {
  local dest_dir="$1"
  if stage_has_plugins "$BUILTIN_PLUGINS_STAGE"; then
    rm -rf "$dest_dir"
    mkdir -p "$dest_dir"
    local p
    for p in "$BUILTIN_PLUGINS_STAGE"/*; do
      [ -d "$p" ] && [ -f "${p}/plugin.toml" ] || continue
      cp -a "$p" "${dest_dir}/$(basename "$p")"
    done
  elif $DRY_RUN && { [ -n "$BUILTIN_PLUGINS_DIR" ] || [ -n "$BUILTIN_PLUGINS_OVERRIDE" ]; }; then
    echo "+ stage builtin plugins -> ${dest_dir}"
  fi
}

codesign_app_bundle() {
  local app="$1"
  command -v codesign >/dev/null 2>&1 || return 0
  if ! $DRY_RUN && [ -d "${app}/Contents/Resources/plugins" ]; then
    local bin_file
    while IFS= read -r -d '' bin_file; do
      if file -b "$bin_file" 2>/dev/null | grep -q "Mach-O"; then
        codesign --force --sign "$SIGNING_IDENTITY" "$bin_file"
      fi
    done < <(find "${app}/Contents/Resources/plugins" -type f -print0)
  fi
  local sign_args=(--force --deep --sign "$SIGNING_IDENTITY")
  if [ -f "$REPO_ROOT/assets/macos/Entitlements.plist" ]; then
    sign_args+=(--entitlements "$REPO_ROOT/assets/macos/Entitlements.plist")
  fi
  run_cmd codesign "${sign_args[@]}" "$app"
  if ! $DRY_RUN; then
    codesign --verify --deep --strict "$app"
    if [ -d "${app}/Contents/Frameworks/ZhuyeBrowserHost.app" ]; then
      codesign --verify --deep --strict "${app}/Contents/Frameworks/ZhuyeBrowserHost.app"
    fi
  fi
}

if $SYNC_APP; then
  APP_BUNDLE="${BUNDLE_ROOT}/macos/ZhuYe.app"
  prepare_builtin_plugins_stage
  build_binary
  if ! $DRY_RUN && [ ! -d "$APP_BUNDLE" ]; then
    echo "ERROR: 未找到 ${APP_BUNDLE} —— 请先执行完整构建：bash scripts/build.sh" >&2
    exit 1
  fi
  run_cmd install -m 0755 "$BIN_PATH" "${APP_BUNDLE}/Contents/MacOS/zhuye-desktop"
  if ! $DRY_RUN && [ ! -x "${APP_BUNDLE}/Contents/Frameworks/ZhuyeBrowserHost.app/Contents/MacOS/zhuye-browser-host" ]; then
    resolve_cef_src_dir
    local_arch="macosarm64"
    [ "$HOST_ARCH" = "x86_64" ] && local_arch="macosx64"
    stage_cef_macos_bundle "$SIDECAR_BIN_PATH" "$HELPER_BIN_PATH" "$CEF_STAGED_SRC" \
      "${APP_BUNDLE}/Contents/Frameworks" "$APP_VERSION" "$local_arch" "$SIGNING_IDENTITY"
  fi
  copy_builtin_plugins_tree "${APP_BUNDLE}/Contents/Resources/plugins"
  codesign_app_bundle "$APP_BUNDLE"
  echo "sync-app 完成：${APP_BUNDLE}"
  exit 0
fi

prepare_builtin_plugins_stage
build_binary

has_bundle() {
  case ",${BUNDLES}," in *,"${1}",*) return 0 ;; *) return 1 ;; esac
}

assemble_macos_app() {
  local app="${BUNDLE_ROOT}/macos/ZhuYe.app"
  local plist="${app}/Contents/Info.plist"
  local arch_slug="macosarm64"
  if $UNIVERSAL; then
    arch_slug="macosuniversal"
  elif [ "${TARGET_OVERRIDE:-}" = "x86_64-apple-darwin" ] || { [ -z "${TARGET_OVERRIDE:-}" ] && [ "$HOST_ARCH" = "x86_64" ]; }; then
    arch_slug="macosx64"
  fi
  run_cmd rm -rf "$app"
  run_cmd mkdir -p "${app}/Contents/MacOS" "${app}/Contents/Resources" "${app}/Contents/Frameworks"
  run_cmd install -m 0755 "$BIN_PATH" "${app}/Contents/MacOS/zhuye-desktop"
  if $DRY_RUN; then
    echo "+ stage_cef_macos_bundle ${SIDECAR_BIN_PATH} -> ${app}/Contents/Frameworks/ZhuyeBrowserHost.app"
  else
    resolve_cef_src_dir
    stage_cef_macos_bundle "$SIDECAR_BIN_PATH" "$HELPER_BIN_PATH" "$CEF_STAGED_SRC" \
      "${app}/Contents/Frameworks" "$APP_VERSION" "$arch_slug" "$SIGNING_IDENTITY"
  fi
  if [ -f "$REPO_ROOT/assets/icons/icon.icns" ]; then
    run_cmd install -m 0644 "$REPO_ROOT/assets/icons/icon.icns" "${app}/Contents/Resources/AppIcon.icns"
  else
    echo "WARN: 缺少 assets/icons/icon.icns" >&2
  fi
  copy_builtin_plugins_tree "${app}/Contents/Resources/plugins"
  if ! $DRY_RUN; then
    cat > "$plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleDisplayName</key><string>烛夜 ZhuYe</string>
  <key>CFBundleExecutable</key><string>zhuye-desktop</string>
  <key>CFBundleIconFile</key><string>AppIcon.icns</string>
  <key>CFBundleIdentifier</key><string>com.asketisch.zhuyedesktop</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>ZhuYe</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${APP_VERSION}</string>
  <key>CFBundleVersion</key><string>${APP_VERSION}</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
</dict>
</plist>
PLIST
  else
    echo "+ write Info.plist (${APP_VERSION}) -> ${plist}"
  fi
  codesign_app_bundle "$app"
}

assemble_macos_dmg() {
  $DRY_RUN || need_cmd hdiutil
  local app="${BUNDLE_ROOT}/macos/ZhuYe.app"
  local arch_tag="$HOST_ARCH"
  if $UNIVERSAL; then
    arch_tag="universal"
  elif [ -n "$TARGET_OVERRIDE" ]; then
    arch_tag="${TARGET_OVERRIDE%%-*}"
  fi
  case "$arch_tag" in
    aarch64|arm64) arch_tag="arm64" ;;
  esac
  local dmg_dir="$1/dmg" format=ULMO
  if [ "$2" = baseline ]; then format=UDZO; fi
  local dmg="${dmg_dir}/ZhuYe_${APP_VERSION}_${arch_tag}.dmg"
  package_path="$dmg"
  run_cmd mkdir -p "$dmg_dir"
  if $DRY_RUN; then
    echo "+ hdiutil create -volname ZhuYe -srcfolder <stage> -ov -format ${format} ${dmg}"
    return 0
  fi
  local stage
  make_stage_dir stage
  cp -R "$app" "${stage}/ZhuYe.app"
  ln -s /Applications "${stage}/Applications"
  rm -f "$dmg"
  # macOS 共享 runner 上 hdiutil 偶发 "Resource busy"（前序卷宗未完全释放 / Spotlight 索引抢占），
  # 有限重试 + 退避，避免瞬时抖动放大为整包构建失败。
  local attempt
  for attempt in 1 2 3; do
    if hdiutil create -volname "ZhuYe" -srcfolder "$stage" -ov -format "$format" "$dmg" >/dev/null; then
      break
    fi
    if [ "$attempt" = 3 ]; then
      echo "hdiutil create 连续 3 次失败: $dmg" >&2
      return 1
    fi
    echo "hdiutil create 第 ${attempt} 次失败（多为瞬时 Resource busy），10s 后重试…" >&2
    sleep 10
  done
}

linux_target_arch() {
  local raw="${TARGET_OVERRIDE:-$HOST_ARCH}"
  raw="${raw%%-*}"
  case "$raw" in
    aarch64|arm64) echo "arm64" ;;
    armv7*)        echo "armhf" ;;
    *)             echo "amd64" ;;
  esac
}

install_linux_icons() {
  local prefix="$1"
  local pairs=("32:32x32.png" "128:128x128.png" "256:256x256.png" "512:icon.png")
  local entry sz src
  for entry in "${pairs[@]}"; do
    sz="${entry%%:*}"
    src="$REPO_ROOT/assets/icons/${entry#*:}"
    if [ -f "$src" ]; then
      mkdir -p "${prefix}/usr/share/icons/hicolor/${sz}x${sz}/apps"
      install -m 0644 "$src" "${prefix}/usr/share/icons/hicolor/${sz}x${sz}/apps/zhuye-desktop.png"
    fi
  done
}

write_linux_desktop_entry() {
  local dest="$1"
  cat > "$dest" <<DSK
[Desktop Entry]
Name=ZhuYe
Comment=ZhuYe AI Agent GUI
Exec=zhuye-desktop
Icon=zhuye-desktop
Terminal=false
Type=Application
Categories=Development;Utility;
StartupWMClass=zhuye-desktop
DSK
}

assemble_linux_deb() {
  $DRY_RUN || need_cmd dpkg-deb
  local deb_dir="$1/deb"
  local flags=()
  if [ "$2" = optimized ]; then flags=(-Zxz -z9); fi
  local dpkg_arch
  dpkg_arch="$(linux_target_arch)"
  local arch_slug="linux64"
  [ "$dpkg_arch" = "arm64" ] && arch_slug="linuxarm64"
  local deb_out="${deb_dir}/zhuye-desktop_${APP_VERSION}_${dpkg_arch}.deb"
  package_path="$deb_out"
  run_cmd mkdir -p "$deb_dir"
  if $DRY_RUN; then
    echo "+ dpkg-deb ${flags[*]+"${flags[*]}"} --build <stage (+ built-in CEF)> ${deb_out}"
    return 0
  fi
  resolve_cef_src_dir
  local stage installed_kb
  make_stage_dir stage
  mkdir -p "${stage}/DEBIAN" "${stage}/usr/bin" "${stage}/usr/share/applications"
  install -m 0755 "$BIN_PATH" "${stage}/usr/bin/zhuye-desktop"
  stage_cef_flat_bundle "linux" "$SIDECAR_BIN_PATH" "$CEF_STAGED_SRC" \
    "${stage}/usr/bin" "${stage}/usr/bin/cef" "$APP_VERSION" "$arch_slug"
  copy_builtin_plugins_tree "${stage}/usr/share/zhuye-desktop/plugins"
  install_linux_icons "$stage"
  write_linux_desktop_entry "${stage}/usr/share/applications/zhuye-desktop.desktop"
  installed_kb="$(du -sk "${stage}/usr" | cut -f1)"
  cat > "${stage}/DEBIAN/control" <<CTL
Package: zhuye-desktop
Version: ${APP_VERSION}
Section: devel
Priority: optional
Architecture: ${dpkg_arch}
Depends: libnss3, libnspr4, libdrm2, libxcomposite1, libxdamage1, libxfixes3, libxrandr2, libgbm1
Installed-Size: ${installed_kb}
Maintainer: ZhuYe Contributors
Description: Pure Rust GPUI desktop GUI for the ZhuYe agent engine (with built-in CEF OSR)
CTL
  dpkg-deb "${flags[@]+"${flags[@]}"}" --build "$stage" "$deb_out" >/dev/null
}

assemble_linux_appimage() {
  local appimg_dir="$1/appimage"
  local flags=()
  # 保留 appimagetool 的 128 KiB 块，避免加重冷启动时的随机读取。
  if [ "$2" = optimized ]; then
    flags=(--comp zstd --mksquashfs-opt=-Xcompression-level --mksquashfs-opt=19)
  fi
  local appimg_arch="${HOST_ARCH}"
  [ -z "$TARGET_OVERRIDE" ] || appimg_arch="${TARGET_OVERRIDE%%-*}"
  local dpkg_arch
  dpkg_arch="$(linux_target_arch)"
  local arch_slug="linux64"
  [ "$dpkg_arch" = "arm64" ] && arch_slug="linuxarm64"
  local appimg_out="${appimg_dir}/ZhuYe_${APP_VERSION}_${appimg_arch}.AppImage"
  package_path="$appimg_out"
  run_cmd mkdir -p "$appimg_dir"
  if $DRY_RUN; then
    echo "+ appimagetool ${flags[*]+${flags[*]}} <AppDir (+ built-in CEF)> ${appimg_out}"
    return 0
  fi
  resolve_cef_src_dir
  local stage appdir
  make_stage_dir stage
  appdir="${stage}/ZhuYe.AppDir"
  mkdir -p "${appdir}/usr/bin"
  install -m 0755 "$BIN_PATH" "${appdir}/usr/bin/zhuye-desktop"
  stage_cef_flat_bundle "linux" "$SIDECAR_BIN_PATH" "$CEF_STAGED_SRC" \
    "${appdir}/usr/bin" "${appdir}/usr/bin/cef" "$APP_VERSION" "$arch_slug"
  copy_builtin_plugins_tree "${appdir}/usr/share/zhuye-desktop/plugins"
  install_linux_icons "$appdir"
  write_linux_desktop_entry "${appdir}/zhuye-desktop.desktop"
  [ -f "$REPO_ROOT/assets/icons/icon.png" ] && {
    install -m 0644 "$REPO_ROOT/assets/icons/icon.png" "${appdir}/zhuye-desktop.png"
    cp "${appdir}/zhuye-desktop.png" "${appdir}/.DirIcon"
  }
  cat > "${appdir}/AppRun" <<'APPRUN'
#!/usr/bin/env sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/zhuye-desktop" "$@"
APPRUN
  chmod 0755 "${appdir}/AppRun"
  APPIMAGE_EXTRACT_AND_RUN=1 ARCH="$appimg_arch" appimagetool "${flags[@]+"${flags[@]}"}" "$appdir" "$appimg_out" >/dev/null
}

assemble_windows_exe() {
  local exe_dir="${BUNDLE_ROOT}/exe"
  local win_arch
  win_arch="$(windows_target_arch)"
  local exe_out="${exe_dir}/ZhuYe_${APP_VERSION}_${win_arch}.exe"
  run_cmd mkdir -p "$exe_dir"
  run_cmd cp "$BIN_PATH" "$exe_out"
}

assemble_windows_setup() {
  if ! $DRY_RUN && [ -z "$INNO_CC_BIN" ]; then
    resolve_inno_compiler || {
      echo "ERROR: 生成 Windows 安装包（setup）需要 Inno Setup 6（ISCC.exe）" >&2
      exit 1
    }
  fi
  local setup_dir="$1/setup" compression=lzma2/ultra64
  if [ "$2" = baseline ]; then compression=lzma2; fi
  local win_arch
  win_arch="$(windows_target_arch)"
  local setup_base="ZhuYe_${APP_VERSION}_${win_arch}-setup"
  local setup_out="${setup_dir}/${setup_base}.exe"
  package_path="$setup_out"
  run_cmd mkdir -p "$setup_dir"
  if $DRY_RUN; then
    echo "+ iscc -arch ${win_arch} Compression=${compression} -> ${setup_out}"
    return 0
  fi

  local stage iss_path bin_win setup_dir_win iss_win
  make_stage_dir stage
  iss_path="${stage}/Product.iss"
  bin_win="$(to_win_path "$BIN_PATH")"
  setup_dir_win="$(to_win_path "$setup_dir")"
  iss_win="$(to_win_path "$iss_path")"

  local arch_allowed="" arch_64_mode=""
  case "$win_arch" in
    arm64)
      arch_allowed="ArchitecturesAllowed=arm64"
      arch_64_mode="ArchitecturesInstallIn64BitMode=arm64"
      ;;
    x86)
      arch_allowed="ArchitecturesAllowed=x86compatible"
      arch_64_mode=""
      ;;
    *)
      arch_allowed="ArchitecturesAllowed=x64compatible"
      arch_64_mode="ArchitecturesInstallIn64BitMode=x64compatible"
      ;;
  esac

  local icon_line=""
  local icon_src="${REPO_ROOT}/assets/icons/icon.ico"
  if [ -f "$icon_src" ]; then
    icon_line="SetupIconFile=$(to_win_path "$icon_src")"
  fi

  local numeric_ver="${APP_VERSION%%-*}"
  local major="${numeric_ver%%.*}"
  local rest="${numeric_ver#*.}"
  local minor="${rest%%.*}"
  local patch="${rest#*.}"
  patch="${patch%%.*}"
  local inno_vi_ver="${major:-0}.${minor:-0}.${patch:-0}.0"

  local inno_dir langs_block
  inno_dir="$(dirname "$INNO_CC_BIN")"
  langs_block='Name: "english"; MessagesFile: "compiler:Default.isl"'
  if [ -f "${inno_dir}/Languages/ChineseSimplified.isl" ]; then
    langs_block="${langs_block}
Name: \"chinesesimplified\"; MessagesFile: \"compiler:Languages\\ChineseSimplified.isl\""
  fi

  local win_slug="windows64"
  [ "$win_arch" = "arm64" ] && win_slug="windowsarm64"
  resolve_cef_src_dir
  local cef_stage="${stage}/cef_app"
  stage_cef_flat_bundle "windows" "$SIDECAR_BIN_PATH" "$CEF_STAGED_SRC" \
    "$cef_stage" "${cef_stage}/cef" "$APP_VERSION" "$win_slug"

  local sidecar_win cef_win
  sidecar_win="$(to_win_path "${cef_stage}/zhuye-browser-host.exe")"
  cef_win="$(to_win_path "${cef_stage}/cef")"
  local extra_files_block="Source: \"${sidecar_win}\"; DestDir: \"{app}\"; DestName: \"zhuye-browser-host.exe\"; Flags: ignoreversion
Source: \"${cef_win}\\*\"; DestDir: \"{app}\\cef\"; Flags: ignoreversion recursesubdirs createallsubdirs"
  if stage_has_plugins "$BUILTIN_PLUGINS_STAGE"; then
    copy_builtin_plugins_tree "${cef_stage}/plugins"
    local plugins_win
    plugins_win="$(to_win_path "${cef_stage}/plugins")"
    extra_files_block="${extra_files_block}
Source: \"${plugins_win}\\*\"; DestDir: \"{app}\\plugins\"; Flags: ignoreversion recursesubdirs createallsubdirs"
  fi

  # 写入 UTF-8 BOM，确保 Inno Setup 6 在含非 ASCII 路径环境下也能正确读取脚本
  printf '\xef\xbb\xbf' > "$iss_path"
  cat >> "$iss_path" <<ISS
[Setup]
AppId={{7B9E4A10-3C52-4F8B-A6D1-9E204B7C8D3B}
AppName=ZhuYe
AppVersion=${APP_VERSION}
AppVerName=ZhuYe ${APP_VERSION}
AppPublisher=ZhuYe Contributors
AppPublisherURL=https://github.com/Asketisch/ZhuYe-Desktop
DefaultDirName={autopf}\\ZhuYe
DefaultGroupName=ZhuYe
AllowNoIcons=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir=${setup_dir_win}
OutputBaseFilename=${setup_base}
Compression=${compression}
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no
VersionInfoVersion=${inno_vi_ver}
VersionInfoProductName=ZhuYe
VersionInfoProductVersion=${APP_VERSION}
UninstallDisplayIcon={app}\\zhuye-desktop.exe
${arch_allowed}
${arch_64_mode}
${icon_line}

[Languages]
${langs_block}

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "${bin_win}"; DestDir: "{app}"; DestName: "zhuye-desktop.exe"; Flags: ignoreversion
${extra_files_block}

[Icons]
Name: "{group}\\ZhuYe"; Filename: "{app}\\zhuye-desktop.exe"
Name: "{autodesktop}\\ZhuYe"; Filename: "{app}\\zhuye-desktop.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\\zhuye-desktop.exe"; Description: "{cm:LaunchProgram,ZhuYe}"; Flags: nowait postinstall skipifsilent
ISS

  rm -f "$setup_out"
  MSYS_NO_PATHCONV=1 "$INNO_CC_BIN" /Q "$iss_win"
}

assemble_windows_msi() {
  local wix_mode
  if $DRY_RUN; then
    wix_mode="dry-run"
  else
    wix_mode="$(resolve_wix_mode)" || {
      echo "ERROR: 生成 .msi 需要 WiX Toolset（candle/light 或 wix CLI）" >&2
      exit 1
    }
  fi
  local msi_dir="$1/msi" compression=' CompressionLevel="high"'
  if [ "$2" = baseline ]; then compression=""; fi
  local win_arch
  win_arch="$(windows_target_arch)"
  local msi_version="${APP_VERSION%%-*}"
  local msi_out="${msi_dir}/ZhuYe_${APP_VERSION}_${win_arch}_en-US.msi"
  package_path="$msi_out"
  run_cmd mkdir -p "$msi_dir"
  if $DRY_RUN; then
    echo "+ wix(${wix_mode}) -arch ${win_arch}${compression} -> ${msi_out}"
    return 0
  fi

  local stage wxs_path wixobj_path bin_win msi_win wxs_win wixobj_win
  make_stage_dir stage
  wxs_path="${stage}/Product.wxs"
  wixobj_path="${stage}/Product.wixobj"
  bin_win="$(to_win_path "$BIN_PATH")"
  msi_win="$(to_win_path "$msi_out")"
  wxs_win="$(to_win_path "$wxs_path")"
  wixobj_win="$(to_win_path "$wixobj_path")"

  local pf_id="ProgramFiles64Folder"
  [ "$win_arch" = "x86" ] && pf_id="ProgramFilesFolder"

  local icon_src="${REPO_ROOT}/assets/icons/icon.ico"
  local icon_block="" shortcut_icon_attr=""
  if [ -f "$icon_src" ]; then
    local icon_win
    icon_win="$(to_win_path "$icon_src")"
    icon_block="    <Icon Id=\"AppIcon\" SourceFile=\"${icon_win}\" />
    <Property Id=\"ARPPRODUCTICON\" Value=\"AppIcon\" />"
    shortcut_icon_attr=" Icon=\"AppIcon\""
  fi
  local win_slug="windows64"
  [ "$win_arch" = "arm64" ] && win_slug="windowsarm64"
  resolve_cef_src_dir
  local cef_stage="${stage}/cef_app"
  stage_cef_flat_bundle "windows" "$SIDECAR_BIN_PATH" "$CEF_STAGED_SRC" \
    "$cef_stage" "${cef_stage}/cef" "$APP_VERSION" "$win_slug"

  local sidecar_win cef_stage_win cef_dirs_xml cef_group_xml
  sidecar_win="$(to_win_path "${cef_stage}/zhuye-browser-host.exe")"
  cef_stage_win="$(to_win_path "${cef_stage}/cef")"
  local sidecar_wix_comp="      <Component Id=\"BrowserHostExecutable\" Directory=\"INSTALLFOLDER\" Guid=\"*\">
        <File Id=\"ZhuyeBrowserHostExe\" Name=\"zhuye-browser-host.exe\" Source=\"${sidecar_win}\" KeyPath=\"yes\" />
      </Component>"
  emit_cef_wix_fragments "${cef_stage}/cef" "$cef_stage_win" "$wix_mode" \
    "${stage}/cef_dirs.xml" "${stage}/cef_group.xml"
  cef_dirs_xml="$(cat "${stage}/cef_dirs.xml")"
  cef_group_xml="$(cat "${stage}/cef_group.xml")"
  local plugins_dirs_xml="" plugins_group_xml="" plugins_group_ref=""
  if stage_has_plugins "$BUILTIN_PLUGINS_STAGE"; then
    copy_builtin_plugins_tree "${cef_stage}/plugins"
    local plugins_stage_win
    plugins_stage_win="$(to_win_path "${cef_stage}/plugins")"
    emit_tree_wix_fragments "${cef_stage}/plugins" "$plugins_stage_win" "$wix_mode" \
      "PLUGINSDIR" "plugins" "BuiltinPluginsComponents" "Plugin" \
      "${stage}/plugins_dirs.xml" "${stage}/plugins_group.xml"
    plugins_dirs_xml=$'\n'"$(cat "${stage}/plugins_dirs.xml")"
    plugins_group_xml=$'\n'"$(cat "${stage}/plugins_group.xml")"
    plugins_group_ref=$'\n      <ComponentGroupRef Id="BuiltinPluginsComponents" />'
  fi

  if [ "$wix_mode" = "v3" ]; then
    local installer_ver="200"
    [ "$win_arch" = "arm64" ] && installer_ver="500"
    cat > "$wxs_path" <<WXS
<?xml version="1.0" encoding="UTF-8"?>
<Wix xmlns="http://schemas.microsoft.com/wix/2006/wi">
  <Product Id="*" Name="ZhuYe" Language="1033" Version="${msi_version}" Manufacturer="ZhuYe Contributors" UpgradeCode="7B9E4A10-3C52-4F8B-A6D1-9E204B7C8D3A">
    <Package InstallerVersion="${installer_ver}" Compressed="yes" InstallScope="perMachine" />
    <MajorUpgrade DowngradeErrorMessage="A newer version of ZhuYe is already installed." />
    <MediaTemplate EmbedCab="yes"${compression} />
${icon_block}
    <Directory Id="TARGETDIR" Name="SourceDir">
      <Directory Id="${pf_id}">
        <Directory Id="INSTALLFOLDER" Name="ZhuYe">
${cef_dirs_xml}${plugins_dirs_xml}
        </Directory>
      </Directory>
      <Directory Id="ProgramMenuFolder">
        <Directory Id="ApplicationProgramsFolder" Name="ZhuYe" />
      </Directory>
    </Directory>
    <ComponentGroup Id="ProductComponents">
      <Component Id="MainExecutable" Directory="INSTALLFOLDER" Guid="*">
        <File Id="ZhuyeExe" Name="zhuye-desktop.exe" Source="${bin_win}" KeyPath="yes" />
      </Component>
${sidecar_wix_comp}
      <Component Id="ApplicationShortcut" Directory="ApplicationProgramsFolder" Guid="*">
        <Shortcut Id="ApplicationStartMenuShortcut"
                  Name="ZhuYe"
                  Description="ZhuYe AI Agent GUI"
                  Target="[INSTALLFOLDER]zhuye-desktop.exe"
                  WorkingDirectory="INSTALLFOLDER"${shortcut_icon_attr} />
        <RemoveFolder Id="CleanUpShortCut" Directory="ApplicationProgramsFolder" On="uninstall" />
        <RegistryValue Root="HKCU" Key="Software\\ZhuYe\\ZhuYeDesktop" Name="installed" Type="integer" Value="1" KeyPath="yes" />
      </Component>
    </ComponentGroup>
${cef_group_xml}${plugins_group_xml}
    <Feature Id="ProductFeature" Title="ZhuYe" Level="1">
      <ComponentGroupRef Id="ProductComponents" />
      <ComponentGroupRef Id="CefComponents" />${plugins_group_ref}
    </Feature>
  </Product>
</Wix>
WXS
    local candle_bin="candle" light_bin="light"
    if [ -n "$WIX_BIN_DIR" ]; then
      candle_bin="${WIX_BIN_DIR}/candle.exe"
      light_bin="${WIX_BIN_DIR}/light.exe"
    elif command -v candle.exe >/dev/null 2>&1; then
      candle_bin="candle.exe"
      light_bin="light.exe"
    fi
    rm -f "$msi_out"
    "$candle_bin" -nologo -arch "$win_arch" -out "$wixobj_win" "$wxs_win" >/dev/null
    "$light_bin" -nologo -sval -out "$msi_win" "$wixobj_win" >/dev/null
  else
    local std_pf="ProgramFiles6432Folder"
    [ "$win_arch" = "x86" ] && std_pf="ProgramFilesFolder"
    cat > "$wxs_path" <<WXS
<Wix xmlns="http://wixtoolset.org/schemas/v4/wxs">
  <Package Name="ZhuYe" Manufacturer="ZhuYe Contributors" Version="${msi_version}" UpgradeCode="7B9E4A10-3C52-4F8B-A6D1-9E204B7C8D3A" Scope="perMachine">
    <MajorUpgrade DowngradeErrorMessage="A newer version of ZhuYe is already installed." />
    <MediaTemplate EmbedCab="yes"${compression} />
${icon_block}
    <StandardDirectory Id="${std_pf}">
      <Directory Id="INSTALLFOLDER" Name="ZhuYe">
${cef_dirs_xml}${plugins_dirs_xml}
      </Directory>
    </StandardDirectory>
    <StandardDirectory Id="ProgramMenuFolder">
      <Directory Id="ApplicationProgramsFolder" Name="ZhuYe" />
    </StandardDirectory>
    <Feature Id="ProductFeature" Title="ZhuYe" Level="1">
      <Component Id="MainExecutable" Directory="INSTALLFOLDER" Guid="*">
        <File Id="ZhuyeExe" Name="zhuye-desktop.exe" Source="${bin_win}" KeyPath="yes" />
      </Component>
${sidecar_wix_comp}
      <Component Id="ApplicationShortcut" Directory="ApplicationProgramsFolder" Guid="*">
        <Shortcut Id="ApplicationStartMenuShortcut"
                  Name="ZhuYe"
                  Description="ZhuYe AI Agent GUI"
                  Target="[INSTALLFOLDER]zhuye-desktop.exe"
                  WorkingDirectory="INSTALLFOLDER"${shortcut_icon_attr} />
        <RemoveFolder Id="CleanUpShortCut" Directory="ApplicationProgramsFolder" On="uninstall" />
        <RegistryValue Root="HKCU" Key="Software\\ZhuYe\\ZhuYeDesktop" Name="installed" Type="integer" Value="1" KeyPath="yes" />
      </Component>
      <ComponentGroupRef Id="CefComponents" />${plugins_group_ref}
    </Feature>
${cef_group_xml}${plugins_group_xml}
  </Package>
</Wix>
WXS
    local wix_bin="wix"
    command -v wix.exe >/dev/null 2>&1 && wix_bin="wix.exe"
    rm -f "$msi_out"
    "$wix_bin" build -nologo -arch "$win_arch" -o "$msi_win" "$wxs_win" >/dev/null
  fi
}

# 仅显式传入 --compare-compression 或 ZHUYE_COMPARE_COMPRESSION=1 时对同一组已编译文件打两种包对照；
# CI 默认按平台最优压缩参数打包一次，避免双倍 dpkg-deb/appimagetool/lzma2 耗时。
if [ "${ZHUYE_COMPARE_COMPRESSION:-0}" = "1" ] && ! $FAST; then COMPARE_COMPRESSION=true; fi
package_with_comparison() {
  local builder="$1" package_path="" baseline="" before after started
  if $COMPARE_COMPRESSION; then
    started=$SECONDS
    "$builder" "$BUNDLE_ROOT/.baseline" baseline
    baseline="$package_path"
    echo "基线打包耗时 $((SECONDS - started)) 秒"
  fi
  started=$SECONDS
  "$builder" "$BUNDLE_ROOT" optimized
  echo "优化打包耗时 $((SECONDS - started)) 秒"
  $DRY_RUN && return 0
  if ! $COMPARE_COMPRESSION; then
    rm -f "$BUNDLE_ROOT/.baseline/${package_path#"$BUNDLE_ROOT"/}"
    return 0
  fi
  [ -s "$baseline" ] && [ -s "$package_path" ] || { echo "ERROR: 对照产物缺失" >&2; return 1; }
  before=$(wc -c < "$baseline")
  after=$(wc -c < "$package_path")
  echo "压缩对照 $(basename "$package_path"): ${before} → ${after} 字节"
  if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
    printf '%s
' "- $(basename "$package_path") 基线 ${before} 字节，优化 ${after} 字节" >> "$GITHUB_STEP_SUMMARY"
  fi
  if [ "$after" -ge "$before" ]; then
    echo "体积未下降，保留原压缩方式"
    cp -p "$baseline" "$package_path"
  fi
}

BUNDLE_DIRS=()
case "$PLATFORM" in
  macos)
    if has_bundle app || has_bundle dmg; then
      assemble_macos_app
      BUNDLE_DIRS+=("${BUNDLE_ROOT}/macos")
    fi
    if has_bundle dmg; then
      package_with_comparison assemble_macos_dmg
      BUNDLE_DIRS+=("${BUNDLE_ROOT}/dmg")
    fi
    ;;
  linux)
    if has_bundle deb; then
      package_with_comparison assemble_linux_deb
      BUNDLE_DIRS+=("${BUNDLE_ROOT}/deb")
    fi
    if has_bundle appimage; then
      package_with_comparison assemble_linux_appimage
      BUNDLE_DIRS+=("${BUNDLE_ROOT}/appimage")
    fi
    ;;
  windows)
    if has_bundle setup; then
      package_with_comparison assemble_windows_setup
      BUNDLE_DIRS+=("${BUNDLE_ROOT}/setup")
    fi
    if has_bundle exe; then
      assemble_windows_exe
      BUNDLE_DIRS+=("${BUNDLE_ROOT}/exe")
    fi
    if has_bundle msi; then
      package_with_comparison assemble_windows_msi
      BUNDLE_DIRS+=("${BUNDLE_ROOT}/msi")
    fi
    ;;
esac

echo ""
echo "── artifacts ──────────────────────────────────────────────"
if $DRY_RUN; then
  echo "(dry-run: skipping artifact scan)"
else
  [ -f "$BIN_PATH" ] && printf "  %8s  %s\n" "$(human_size "$BIN_PATH")" "$BIN_PATH"
  for dir in "${BUNDLE_DIRS[@]+"${BUNDLE_DIRS[@]}"}"; do
    if [ -d "$dir" ]; then
      for entry in "$dir"/*; do
        [ -e "$entry" ] || continue
        printf "  %8s  %s\n" "$(human_size "$entry")" "$entry"
      done
    fi
  done
fi
echo "───────────────────────────────────────────────────────────"
echo "done."
