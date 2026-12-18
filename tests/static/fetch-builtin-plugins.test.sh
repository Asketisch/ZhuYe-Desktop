#!/usr/bin/env bash
# 自测：构建期内置插件下载脚本（plugins/builtin-plugins.toml / fetch-builtin-plugins.sh /
# emit_tree_wix_fragments / build.sh --dry-run）离线与防篡改 Fail-Closed 契约。
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
FETCH_SH="${ROOT}/scripts/fetch-builtin-plugins.sh"
MANIFEST="${ROOT}/plugins/builtin-plugins.toml"
STAGE_SH="${ROOT}/scripts/stage-cef-bundle.sh"
BUILD_SH="${ROOT}/scripts/build.sh"

command -v python3 >/dev/null 2>&1 || {
  echo "SKIP: fetch-builtin-plugins test requires python3"
  exit 0
}

[ -f "$MANIFEST" ] || { echo "FAIL: missing $MANIFEST" >&2; exit 1; }
[ -x "$FETCH_SH" ] || { echo "FAIL: $FETCH_SH not executable" >&2; exit 1; }

TMP="$(mktemp -d)"
SERVER_PID=""
cleanup() {
  if [ -n "$SERVER_PID" ]; then
    kill "$SERVER_PID" 2>/dev/null || true
    wait "$SERVER_PID" 2>/dev/null || true
  fi
  rm -rf "$TMP"
}
trap cleanup EXIT

# ── 用例 1：空 manifest 在 --offline 模式下零网络直接通过 ──
EMPTY_OUT="${TMP}/empty_out"
bash "$FETCH_SH" --offline --manifest "$MANIFEST" --out-dir "$EMPTY_OUT" >/dev/null
[ -d "$EMPTY_OUT" ]

# ── 用例 2：--dry-run 与 build.sh --dry-run 传参透传 ──
DRY_OUT="$(bash "$FETCH_SH" --target aarch64-apple-darwin --plugins kms,shell --dry-run)"
printf '%s\n' "$DRY_OUT" | grep -F "plugins=kms,shell" >/dev/null
BUILD_DRY_OUT="$(bash "$BUILD_SH" --dry-run --builtin-plugins=kms,shell 2>/dev/null)"
printf '%s\n' "$BUILD_DRY_OUT" | grep -F "plugins=kms,shell" >/dev/null

# ── 用例 3：本地 mock Release HTTP 服务器：校验 SHA-256、解包布局、ZIP 与防篡改 Fail-Closed ──
SRV_DIR="${TMP}/srv"
mkdir -p "${SRV_DIR}/catalog" "${SRV_DIR}/kms-v0.1.0" "${SRV_DIR}/win-v0.2.0"

python3 - "$SRV_DIR" <<'PY'
import hashlib, json, pathlib, tarfile, zipfile

srv = pathlib.Path(__import__("sys").argv[1])

def sha256(p: pathlib.Path) -> str:
    return hashlib.sha256(p.read_bytes()).hexdigest().lower()

# 构造 tar.gz（darwin）
kms_src = srv / "_src_kms"
(kms_src / "kms" / "bin" / "aarch64-apple-darwin").mkdir(parents=True)
(kms_src / "kms" / "plugin.toml").write_text('name = "kms"\nversion = "0.1.0"\n', encoding="utf-8")
(kms_src / "kms" / "bin" / "aarch64-apple-darwin" / "zhuye-kms-server").write_bytes(b"#!/bin/sh\nexit 0\n")
tgz = srv / "kms-v0.1.0" / "zhuye-plugin-kms-0.1.0-aarch64-apple-darwin.tar.gz"
with tarfile.open(tgz, "w:gz") as tf:
    tf.add(kms_src / "kms", arcname="kms")
(srv / "kms-v0.1.0" / "SHA256SUMS.txt").write_text(f"{sha256(tgz)}  {tgz.name}\n", encoding="utf-8")

# 构造 zip（windows）
zpath = srv / "win-v0.2.0" / "zhuye-plugin-win-0.2.0-x86_64-pc-windows-msvc.zip"
with zipfile.ZipFile(zpath, "w") as zf:
    zf.writestr("win/plugin.toml", 'name = "win"\nversion = "0.2.0"\n')
(srv / "win-v0.2.0" / "SHA256SUMS.txt").write_text(f"{sha256(zpath)}  {zpath.name}\n", encoding="utf-8")

index = {
    "schema_version": 1,
    "repo": "Asketisch/ZhuYe-Plugins",
    "catalog_release_tag": "catalog",
    "plugins": [
        {
            "dir": "kms",
            "name": "kms",
            "version": "0.1.0",
            "kind": "binary-release",
            "hosts": ["cli", "desktop"],
            "release_tag": "kms-v0.1.0",
            "targets": ["aarch64-apple-darwin"],
            "has_zip": True,
        },
        {
            "dir": "win",
            "name": "win",
            "version": "0.2.0",
            "kind": "binary-release",
            "hosts": ["desktop"],
            "release_tag": "win-v0.2.0",
            "targets": ["x86_64-pc-windows-msvc"],
            "has_zip": True,
        },
    ],
}
idx_path = srv / "catalog" / "plugins-index.json"
idx_path.write_text(json.dumps(index), encoding="utf-8")
(srv / "catalog" / "SHA256SUMS.txt").write_text(
    f"{sha256(idx_path)}  plugins-index.json\n", encoding="utf-8"
)
PY

PORT_FILE="${TMP}/port.txt"
python3 - "$SRV_DIR" "$PORT_FILE" >"${TMP}/srv.log" 2>&1 <<'PY' &
import functools, http.server, pathlib, socketserver, sys
handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=sys.argv[1])
with socketserver.TCPServer(("127.0.0.1", 0), handler) as httpd:
    pathlib.Path(sys.argv[2]).write_text(str(httpd.server_address[1]), encoding="utf-8")
    httpd.serve_forever()
PY
SERVER_PID=$!
for _ in $(seq 1 50); do
  [ -s "$PORT_FILE" ] && break
  sleep 0.05
done
PORT="$(cat "$PORT_FILE")"
BASE_URL="http://127.0.0.1:${PORT}"

# 正常 tar.gz 解包
DARWIN_OUT="${TMP}/out_darwin"
bash "$FETCH_SH" --target aarch64-apple-darwin --plugins kms --base-url "$BASE_URL" --out-dir "$DARWIN_OUT" >/dev/null
[ -f "${DARWIN_OUT}/kms/plugin.toml" ]
[ -x "${DARWIN_OUT}/kms/bin/aarch64-apple-darwin/zhuye-kms-server" ]
[ -f "${DARWIN_OUT}/kms/.zhuye-builtin-meta.json" ]

# 正常 Windows zip 解包
WIN_OUT="${TMP}/out_win"
bash "$FETCH_SH" --target x86_64-pc-windows-msvc --plugins win --base-url "$BASE_URL" --out-dir "$WIN_OUT" >/dev/null
[ -f "${WIN_OUT}/win/plugin.toml" ]

# 通用 WiX XML 片段生成校验（BuiltinPluginsComponents / PLUGINSDIR）
# shellcheck source=scripts/stage-cef-bundle.sh
source "$STAGE_SH"
emit_tree_wix_fragments "${WIN_OUT}" "C:\\stage\\plugins" v4 "PLUGINSDIR" "plugins" "BuiltinPluginsComponents" "Plugin" \
  "${TMP}/plugins_dirs.xml" "${TMP}/plugins_group.xml"
grep -Fq '<Directory Id="PLUGINSDIR" Name="plugins">' "${TMP}/plugins_dirs.xml"
grep -Fq '<ComponentGroup Id="BuiltinPluginsComponents">' "${TMP}/plugins_group.xml"

# 篡改 SHA256SUMS.txt 必须 Fail-Closed
printf '0000000000000000000000000000000000000000000000000000000000000000  zhuye-plugin-kms-0.1.0-aarch64-apple-darwin.tar.gz\n' \
  > "${SRV_DIR}/kms-v0.1.0/SHA256SUMS.txt"
BAD_OUT="${TMP}/out_bad"
if bash "$FETCH_SH" --target aarch64-apple-darwin --plugins kms --base-url "$BASE_URL" --out-dir "$BAD_OUT" >/dev/null 2>&1; then
  echo "FAIL: tampered archive checksum should be rejected" >&2
  exit 1
fi
[ ! -f "${BAD_OUT}/kms/plugin.toml" ]

echo "PASS: builtin plugins fetch, SHA-256 verification, WiX fragments, and Fail-Closed guard verified"
