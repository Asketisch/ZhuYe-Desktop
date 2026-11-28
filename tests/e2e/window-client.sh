#!/usr/bin/env bash
# 在隔离环境中连接由门禁启动的本机驱动。
set -u
if [ "$#" -ne 3 ]; then
    echo '用法: window-client.sh <应用二进制> <结果目录> <工作区>' >&2
    exit 2
fi
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
export TAURI_APP_BIN="$1" E2E_SCREENSHOT_DIR="$2" E2E_WORKSPACE_DIR="$3"
# Git Bash 的 POSIX 路径必须转换后才能经环境变量传给 Windows 原生进程。
case "$(uname -s)" in
    MINGW*|MSYS*|CYGWIN*)
        command -v cygpath >/dev/null 2>&1 || { echo '缺少 cygpath' >&2; exit 1; }
        TAURI_APP_BIN="$(cygpath -w "$TAURI_APP_BIN")" || exit 1
        E2E_SCREENSHOT_DIR="$(cygpath -w "$E2E_SCREENSHOT_DIR")" || exit 1
        E2E_WORKSPACE_DIR="$(cygpath -w "$E2E_WORKSPACE_DIR")" || exit 1
        export TAURI_APP_BIN E2E_SCREENSHOT_DIR E2E_WORKSPACE_DIR
        ;;
esac
export TAURI_DRIVER_URL='http://127.0.0.1:4444'
cd "$ROOT" || exit 1
REPORT="$E2E_SCREENSHOT_DIR/e2e-window-results.json"
SPEC="tests/e2e/window.smoke.test.ts"
if [ -n "${E2E_SCENARIO:-}" ]; then
    SPEC="tests/e2e/window.scenario.test.ts"
fi
# Linux 的显示服务由驱动进程组负责；仅发送 HTTP 的测试客户端无需另开 Xvfb。
exec node "$ROOT/node_modules/vitest/vitest.mjs" run --config tests/e2e/vitest.config.ts "$SPEC" --reporter=default --reporter=json --outputFile.json="$REPORT"
