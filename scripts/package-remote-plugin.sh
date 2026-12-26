#!/usr/bin/env bash
# package-remote-plugin.sh —— 将独立远程连接扩展（remote-connect + zhuye-remote-host）打包为 Release 插件资产。
#
# 用法：
#   bash scripts/package-remote-plugin.sh [target-triple] [out-dir]
#   bash scripts/package-remote-plugin.sh --target=x86_64-pc-windows-msvc --out-dir=artifacts --locked
#
# 输出：
#   <out-dir>/zhuye-plugin-remote-connect-<ver>-<triple>.tar.gz  （macOS / Linux）
#   <out-dir>/zhuye-plugin-remote-connect-<ver>-<triple>.zip     （Windows）
#   以及对应的 `<archive>.sha256` 校验文件。

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$REPO_ROOT"

PROFILE_FLAG="--release"
PROFILE_DIR="release"
LOCKED=false
OFFLINE=false
DRY_RUN=false
SKIP_BUILD=false
EXPLICIT_TARGET=false
TARGET_TRIPLE=""
OUT_DIR=""

for arg in "$@"; do
  case "$arg" in
    --fast)         PROFILE_FLAG="--profile"; PROFILE_DIR="release-fast" ;;
    --locked)       LOCKED=true ;;
    --offline)      OFFLINE=true ;;
    --dry-run)      DRY_RUN=true ;;
    --skip-build)   SKIP_BUILD=true ;;
    --target=*)     TARGET_TRIPLE="${arg#--target=}"; EXPLICIT_TARGET=true ;;
    --out-dir=*)    OUT_DIR="${arg#--out-dir=}" ;;
    -h|--help)
      sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    -*)
      echo "ERROR: 未知参数: $arg" >&2
      exit 2
      ;;
    *)
      if [ -z "$TARGET_TRIPLE" ]; then
        TARGET_TRIPLE="$arg"
        EXPLICIT_TARGET=true
      elif [ -z "$OUT_DIR" ]; then
        OUT_DIR="$arg"
      else
        echo "ERROR: 多余位置参数: $arg" >&2
        exit 2
      fi
      ;;
  esac
done

if [ -z "$TARGET_TRIPLE" ]; then
  TARGET_TRIPLE="$(rustc -vV | sed -n 's/^host: //p')"
fi
[ -n "$TARGET_TRIPLE" ] || { echo "ERROR: 无法识别 Rust target triple" >&2; exit 1; }
OUT_DIR="${OUT_DIR:-${REPO_ROOT}/dist/remote-connect}"

CARGO_VER="$(awk '/^\[workspace\.package\]/{f=1;next} /^\[/{f=0} f && /^version = /{print; exit}' "$REPO_ROOT/Cargo.toml" | cut -d'"' -f2)"
PLUGIN_VER="$(awk '/^version = /{print; exit}' "$REPO_ROOT/plugins/remote-connect/plugin.toml" | cut -d'"' -f2)"
if [ -z "$CARGO_VER" ] || [ "$CARGO_VER" != "$PLUGIN_VER" ]; then
  echo "ERROR: Cargo.toml 版本 ($CARGO_VER) 与 plugins/remote-connect/plugin.toml 版本 ($PLUGIN_VER) 不一致" >&2
  exit 1
fi

BUILD_ARGS=(
  build
  --manifest-path "$REPO_ROOT/Cargo.toml"
  -p remote-host
  --bin zhuye-remote-host
)
if [ "$PROFILE_FLAG" = "--profile" ]; then
  BUILD_ARGS+=(--profile "$PROFILE_DIR")
else
  BUILD_ARGS+=("$PROFILE_FLAG")
fi
if [ -n "$TARGET_TRIPLE" ]; then
  BUILD_ARGS+=(--target "$TARGET_TRIPLE")
fi
$LOCKED && BUILD_ARGS+=(--locked)
$OFFLINE && BUILD_ARGS+=(--offline)

BIN_SUFFIX=""
ARCHIVE_EXT="tar.gz"
if [[ "$TARGET_TRIPLE" == *"windows"* ]]; then
  BIN_SUFFIX=".exe"
  ARCHIVE_EXT="zip"
fi

HOST_BIN_PATH="$REPO_ROOT/target/${PROFILE_DIR}/zhuye-remote-host${BIN_SUFFIX}"
TARGET_BIN_PATH="$REPO_ROOT/target/${TARGET_TRIPLE}/${PROFILE_DIR}/zhuye-remote-host${BIN_SUFFIX}"
if $SKIP_BUILD && ! $EXPLICIT_TARGET; then
  # 修复原因：build.sh 在未传 --target 时不追加目标三元组子目录，产物位于 target/<profile>/。
  # 优先取宿主目录，仅在缺失且目标子目录存在时回退，防止误用过期产物导致打包失配。
  if [ -f "$HOST_BIN_PATH" ] || [ ! -f "$TARGET_BIN_PATH" ]; then
    BIN_PATH="$HOST_BIN_PATH"
  else
    BIN_PATH="$TARGET_BIN_PATH"
  fi
else
  BIN_PATH="$TARGET_BIN_PATH"
fi
ARCHIVE_NAME="zhuye-plugin-remote-connect-${CARGO_VER}-${TARGET_TRIPLE}.${ARCHIVE_EXT}"
ARCHIVE_PATH="${OUT_DIR}/${ARCHIVE_NAME}"

echo "── Package remote-connect extension ──────────────────────"
echo "version:  ${CARGO_VER}"
echo "target:   ${TARGET_TRIPLE}"
echo "profile:  ${PROFILE_DIR}"
echo "out:      ${ARCHIVE_PATH}"
echo "──────────────────────────────────────────────────────────"

if $DRY_RUN; then
  if $SKIP_BUILD; then
    echo "[dry-run] skip cargo build (reuse ${BIN_PATH})"
  else
    echo "[dry-run] cargo ${BUILD_ARGS[*]}"
  fi
  echo "[dry-run] stage ${ARCHIVE_PATH}"
  exit 0
fi

if ! $SKIP_BUILD; then
  cargo "${BUILD_ARGS[@]}"
fi
[ -f "$BIN_PATH" ] || { echo "ERROR: 编译产物缺失: $BIN_PATH" >&2; exit 1; }

STAGE_TMP="$(mktemp -d "${TMPDIR:-/tmp}/zhuye-rc-pkg.XXXXXX")"
trap 'rm -rf "$STAGE_TMP"' EXIT
PKG_ROOT="${STAGE_TMP}/remote-connect"
mkdir -p "${PKG_ROOT}/bin/${TARGET_TRIPLE}"
cp "$REPO_ROOT/plugins/remote-connect/plugin.toml" "$PKG_ROOT/"
cp "$REPO_ROOT/plugins/remote-connect/.mcp.json" "$PKG_ROOT/"
cp -R "$REPO_ROOT/plugins/remote-connect/commands" "$PKG_ROOT/"
cp -R "$REPO_ROOT/plugins/remote-connect/skills" "$PKG_ROOT/"
cp "$BIN_PATH" "${PKG_ROOT}/bin/${TARGET_TRIPLE}/zhuye-remote-host${BIN_SUFFIX}"
if [ -z "$BIN_SUFFIX" ]; then
  chmod +x "${PKG_ROOT}/bin/${TARGET_TRIPLE}/zhuye-remote-host"
fi

mkdir -p "$OUT_DIR"
rm -f "$ARCHIVE_PATH" "${ARCHIVE_PATH}.sha256"
if [ "$ARCHIVE_EXT" = "zip" ]; then
  python3 - "$PKG_ROOT" "$ARCHIVE_PATH" <<'PY'
import os
import pathlib
import sys
import zipfile

pkg_root = pathlib.Path(sys.argv[1])
out_zip = pathlib.Path(sys.argv[2])
parent = pkg_root.parent
with zipfile.ZipFile(out_zip, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
    for p in sorted(pkg_root.rglob("*")):
        if p.is_file():
            zf.write(p, arcname=p.relative_to(parent).as_posix())
PY
else
  tar -C "$STAGE_TMP" -czf "$ARCHIVE_PATH" remote-connect
fi

python3 - "$ARCHIVE_PATH" "${ARCHIVE_PATH}.sha256" <<'PY'
import hashlib
import pathlib
import sys

arch = pathlib.Path(sys.argv[1])
sha_file = pathlib.Path(sys.argv[2])
digest = hashlib.sha256(arch.read_bytes()).hexdigest()
sha_file.write_text(f"{digest}  {arch.name}\n", encoding="utf-8")
PY

echo "✅ 扩展包构建完成: $ARCHIVE_PATH"
cat "${ARCHIVE_PATH}.sha256"
