#!/usr/bin/env bash
# 默认关闭真实模型，显式启用也不能使用不存在的配置。
set -u
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
source "$ROOT/tests/lib.sh"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
unset ZHUYE_LIVE E2E_LIVE_CONFIG
RESULT_DIR="$TMP/default" bash "$ROOT/tests/live/window_e2e.sh" >"$TMP/default.log" 2>&1 || exit 1
grep -q $'^SKIP\t实模型窗口场景' "$TMP/default/live-window.cases" || exit 1
if ZHUYE_LIVE=1 E2E_LIVE_CONFIG="$TMP/missing.toml" RESULT_DIR="$TMP/missing" bash "$ROOT/tests/live/window_e2e.sh" >"$TMP/missing.log" 2>&1; then
    echo '缺失配置不得通过' >&2
    exit 1
fi
grep -q $'^FAIL\t实模型配置文件存在' "$TMP/missing/live-window.cases" || exit 1
mkdir -p "$TMP/bin"
cat > "$TMP/bin/uname" <<'UNAME'
#!/bin/sh
printf 'Linux\n'
UNAME
cat > "$TMP/bin/bash" <<'FAKE'
#!/bin/sh
[ "$E2E_LIVE_MODE" = 1 ] && [ "$ZHUYE_LIVE" = 1 ] && [ -f "$E2E_LIVE_CONFIG" ] || exit 9
printf 'PASS\t窗口场景: %s\n' "$E2E_SCENARIO" > "$RESULT_DIR/e2e-window-cases.raw"
FAKE
chmod +x "$TMP/bin/uname" "$TMP/bin/bash"
printf '[hooks]\nenabled = []\n' > "$TMP/config.toml"
PATH="$TMP/bin:$PATH" ZHUYE_LIVE=1 E2E_LIVE_CONFIG="$TMP/config.toml" RESULT_DIR="$TMP/enabled" \
    /bin/bash "$ROOT/tests/live/window_e2e.sh" >"$TMP/enabled.log" 2>&1 || { cat "$TMP/enabled.log" >&2; exit 1; }
grep -q $'^PASS\t窗口场景: live-chat' "$TMP/enabled/live-window.cases" || exit 1
grep -q $'^SKIP\t窗口场景: live-session' "$TMP/enabled/live-window.cases" || exit 1
PATH="$TMP/bin:$PATH" ZHUYE_LIVE=1 E2E_LIVE_SCENARIOS=live-session E2E_LIVE_CONFIG="$TMP/config.toml" RESULT_DIR="$TMP/session" \
    /bin/bash "$ROOT/tests/live/window_e2e.sh" >"$TMP/session.log" 2>&1 || { cat "$TMP/session.log" >&2; exit 1; }
grep -q $'^PASS\t窗口场景: live-session' "$TMP/session/live-window.cases" || exit 1
echo 'e2e-live-window.test.sh: ok'
