#!/usr/bin/env bash
# desktop-material.test.sh —— 桌面物料清单门禁自测。
#
# 验证：
#   1. 物料清单缺失或过期（源码身份变化、二进制摘要不符）时一律拒绝；
#   2. --no-build 只跳过构建，完整性校验照常执行；
#   3. 无头端到端脚本接入物料校验后，过期物料会让门禁直接失败（不静默继续）。
set -u

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

fail() { echo "FAIL: $*" >&2; exit 1; }

MANIFEST_DIR="$TMP/manifest"
mkdir -p "$MANIFEST_DIR"
export ZHUYE_DESKTOP_MANIFEST_DIR="$MANIFEST_DIR"
export PYTHONDONTWRITEBYTECODE=1

VERIFY="$ROOT/tests/verification/desktop_build.py"

# ── 1. 过期物料被拒绝：源码身份变化 ──────────────────────────────────────────
if ! python3 -B - "$VERIFY" "$MANIFEST_DIR/gateway.json" <<'PYEOF'
import importlib.util
import json
import sys

spec = importlib.util.spec_from_file_location("desktop_build", sys.argv[1])
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
identity = module.identity("gateway")
manifest = {
    "identity": dict(identity, revision="0" * 40),
    "binaries": {name: {"path": str(module.TARGET / name), "sha256": "0" * 64}
                 for name in module.SPECS["gateway"]},
    "engine_features": {},
}
with open(sys.argv[2], "w", encoding="utf-8") as out:
    json.dump(manifest, out, sort_keys=True)
PYEOF
then
    fail "构造过期物料清单失败"
fi

if python3 -B "$VERIFY" gateway --no-build > "$TMP/identity.log" 2>&1; then
    fail "源码身份变化的物料必须被拒绝"
fi
grep -q "身份已变化" "$TMP/identity.log" || fail "拒绝原因应说明构建身份已变化: $(cat "$TMP/identity.log")"

# ── 2. 过期物料被拒绝：二进制摘要不符（且不重建产物）────────────────────────
BRIDGE="$ROOT/target/debug/examples/desktop_ipc_bridge"
BEFORE_MTIME=""
[ -f "$BRIDGE" ] && BEFORE_MTIME="$(stat -f %m "$BRIDGE" 2>/dev/null || stat -c %Y "$BRIDGE" 2>/dev/null || true)"

if ! python3 -B - "$VERIFY" "$MANIFEST_DIR/gateway.json" <<'PYEOF'
import importlib.util
import json
import pathlib
import sys

spec = importlib.util.spec_from_file_location("desktop_build", sys.argv[1])
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
identity = module.identity("gateway")
bins = {}
for name in module.SPECS["gateway"]:
    rel = pathlib.Path("examples") / name if name == "desktop_ipc_bridge" else pathlib.Path(name)
    path = module.ROOT / "target" / "debug" / rel
    bins[name] = {"path": str(path), "sha256": "0" * 64}
manifest = {"identity": identity, "binaries": bins, "engine_features": {}}
with open(sys.argv[2], "w", encoding="utf-8") as out:
    json.dump(manifest, out, sort_keys=True)
PYEOF
then
    fail "构造摘要不符的物料清单失败"
fi

if python3 -B "$VERIFY" gateway --no-build > "$TMP/digest.log" 2>&1; then
    fail "二进制摘要不符的物料必须被拒绝"
fi
grep -q "摘要不一致" "$TMP/digest.log" || fail "拒绝原因应说明摘要不一致: $(cat "$TMP/digest.log")"

if [ -n "$BEFORE_MTIME" ]; then
    AFTER_MTIME="$(stat -f %m "$BRIDGE" 2>/dev/null || stat -c %Y "$BRIDGE" 2>/dev/null || true)"
    [ "$BEFORE_MTIME" = "$AFTER_MTIME" ] || fail "--no-build 不得触发重新构建"
fi

# ── 3. 端到端脚本接入物料校验：过期物料必须让门禁失败 ───────────────────────
RESULT_DIR="$TMP/results" \
ZHUYE_E2E_GATEWAY=1 \
ZHUYE_E2E_VERIFY_MATERIAL=1 \
bash "$ROOT/tests/live/desktop_e2e.sh" > "$TMP/e2e.log" 2>&1
RC=$?
[ "$RC" != "0" ] || fail "过期物料下端到端门禁必须失败"
grep -q "物料" "$TMP/e2e.log" || fail "端到端门禁应报告物料校验失败: $(tail -5 "$TMP/e2e.log")"

# ── 4. 缺失物料且禁止自动构建：门禁必须失败并给出登记指引 ────────────────────
FRESH_DIR="$TMP/manifest-missing"
mkdir -p "$FRESH_DIR"
RESULT_DIR="$TMP/results-missing" \
ZHUYE_DESKTOP_MANIFEST_DIR="$FRESH_DIR" \
ZHUYE_E2E_GATEWAY=1 \
ZHUYE_E2E_VERIFY_MATERIAL=1 \
ZHUYE_E2E_AUTO_BUILD=0 \
bash "$ROOT/tests/live/desktop_e2e.sh" > "$TMP/e2e-missing.log" 2>&1
RC=$?
[ "$RC" != "0" ] || fail "缺失物料且禁止自动构建时端到端门禁必须失败"
grep -q "desktop_build.py gateway" "$TMP/e2e-missing.log" || fail "应提示物料登记命令: $(tail -5 "$TMP/e2e-missing.log")"

echo "desktop-material.test.sh self-test: ok"
