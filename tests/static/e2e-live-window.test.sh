#!/usr/bin/env bash
# 默认关闭真实模型，显式启用也不能使用不存在的配置。
set -u
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
source "$ROOT/tests/lib.sh"
mkdir -p "$ROOT/target" || exit 1
TMP="$(mktemp -d "$ROOT/target/e2e-live-window.XXXXXX")" || exit 1
trap 'rm -rf "$TMP"' EXIT
export TMPDIR="$TMP" PYTHONDONTWRITEBYTECODE=1
unset ZHUYE_LIVE E2E_LIVE_CONFIG E2E_LIVE_SCENARIOS E2E_LIVE_MODE E2E_SCENARIO E2E_ISOLATED_GUI E2E_SKIP_WINDOW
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
for scenario in live-chat live-session; do
    selector="$scenario"
    [ "$scenario" != live-chat ] || selector=''
    # 旧执行器空报 PASS，模拟无请求、无 UI、无历史证据的仅启动路径。
    if PATH="$TMP/bin:$PATH" ZHUYE_LIVE=1 E2E_LIVE_SCENARIOS="$selector" E2E_LIVE_CONFIG="$TMP/config.toml" RESULT_DIR="$TMP/$scenario" \
        /bin/bash "$ROOT/tests/live/window_e2e.sh" >"$TMP/$scenario.log" 2>&1; then
        echo "只有启动结果的 $scenario 不得通过" >&2
        exit 1
    fi
    grep -q "^FAIL.*窗口场景: $scenario" "$TMP/$scenario/live-window.cases" || exit 1
    if grep -q '^PASS' "$TMP/$scenario/live-window.cases"; then exit 1; fi
done
grep -q $'^SKIP\t窗口场景: live-session' "$TMP/live-chat/live-window.cases" || exit 1
# 显式 live 选择也不能混入离线启动。
if ZHUYE_LIVE=1 E2E_LIVE_SCENARIOS=window-launch E2E_LIVE_CONFIG="$TMP/config.toml" RESULT_DIR="$TMP/mixed" \
    bash "$ROOT/tests/live/window_e2e.sh" >"$TMP/mixed.log" 2>&1; then exit 1; fi
grep -q '^FAIL' "$TMP/mixed/live-window.cases" || exit 1
echo 'e2e-live-window.test.sh: ok'
