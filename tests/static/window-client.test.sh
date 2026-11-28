#!/usr/bin/env bash
# 窗口客户端不能继承外部 WebDriver 地址，且需传递隔离路径。
set -u
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
source "$ROOT/tests/lib.sh"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
fail() { echo "FAIL: $*" >&2; exit 1; }
mkdir -p "$TMP/bin"
cat > "$TMP/bin/node" <<'SH'
#!/usr/bin/env bash
printf '%s\n%s\n%s\n%s\n%s\n' "$TAURI_DRIVER_URL" "$TAURI_APP_BIN" "$E2E_SCREENSHOT_DIR" "$E2E_WORKSPACE_DIR" "$*" > "$WINDOW_CLIENT_CAPTURE"
SH
cat > "$TMP/bin/uname" <<'SH'
#!/bin/sh
printf 'Linux\n'
SH
chmod +x "$TMP/bin/node" "$TMP/bin/uname"
export PATH="$TMP/bin:$PATH" WINDOW_CLIENT_CAPTURE="$TMP/capture"
TAURI_DRIVER_URL='http://unrelated.invalid:9999' bash "$ROOT/tests/e2e/window-client.sh" '/app path/app' '/results path' '/workspace path' || fail "窗口客户端调用失败"
[ "$(sed -n '1p' "$TMP/capture")" = 'http://127.0.0.1:4444' ] || fail "未覆盖外部驱动地址"
[ "$(sed -n '2p' "$TMP/capture")" = '/app path/app' ] || fail "应用路径未正确传递"
[ "$(sed -n '3p' "$TMP/capture")" = '/results path' ] || fail "结果路径未正确传递"
[ "$(sed -n '4p' "$TMP/capture")" = '/workspace path' ] || fail "工作区路径未正确传递"
grep -q 'tests/e2e/window.smoke.test.ts' "$TMP/capture" || fail "未执行窗口测试"
grep -q '/node_modules/vitest/vitest.mjs' "$TMP/capture" || fail "未直接调用已安装的 Vitest"
E2E_SCENARIO=chat bash "$ROOT/tests/e2e/window-client.sh" '/app path/app' '/results path' '/workspace path' || fail "独立场景调用失败"
grep -q 'tests/e2e/window.scenario.test.ts' "$TMP/capture" || fail "未执行独立场景"
cat > "$TMP/bin/uname" <<'SH'
#!/bin/sh
printf 'MINGW64_NT\n'
SH
cat > "$TMP/bin/cygpath" <<'SH'
#!/bin/sh
[ "$1" = -w ] || exit 1
printf 'W:%s\n' "$2"
SH
chmod +x "$TMP/bin/uname" "$TMP/bin/cygpath"
E2E_SCENARIO=chat bash "$ROOT/tests/e2e/window-client.sh" '/app path/app' '/results path' '/workspace path' || fail "Windows 路径调用失败"
[ "$(sed -n '2p' "$TMP/capture")" = 'W:/app path/app' ] || fail "Windows 应用路径未转换"
[ "$(sed -n '3p' "$TMP/capture")" = 'W:/results path' ] || fail "Windows 结果路径未转换"
[ "$(sed -n '4p' "$TMP/capture")" = 'W:/workspace path' ] || fail "Windows 工作区路径未转换"
echo 'window-client.test.sh self-test: ok'
