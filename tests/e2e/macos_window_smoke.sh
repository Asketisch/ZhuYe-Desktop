#!/usr/bin/env bash
# macOS 纯 Rust GPUI 原生窗口冒烟:通过系统窗口层验证金属窗口渲染与存活稳定性。
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
source "$ROOT/tests/lib.sh"
APP_BIN="${1:?缺少调试二进制路径}"
RESULT_DIR="${2:?缺少结果目录}"
APP_CWD="${3:?缺少隔离工作目录}"
scenario="${E2E_SCENARIO:?须通过场景入口指定单个场景}"

if [ "${E2E_LIVE_MODE:-0}" = 1 ] && { [ "${ZHUYE_LIVE:-0}" != 1 ] || [ ! -f "${E2E_LIVE_CONFIG:-}" ]; }; then
    echo '实模型模式需要 ZHUYE_LIVE=1 和有效配置' >&2
    exit 2
fi

cd "$ROOT"
mkdir -p "$RESULT_DIR"

APP_PID=""
MOCK_PID=""
cleanup() {
    if [ -n "$APP_PID" ]; then
        kill "$APP_PID" 2>/dev/null || true
        wait "$APP_PID" 2>/dev/null || true
    fi
    if [ -n "$MOCK_PID" ]; then
        kill "$MOCK_PID" 2>/dev/null || true
        wait "$MOCK_PID" 2>/dev/null || true
    fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

if [ "${E2E_LIVE_MODE:-0}" = 1 ]; then
    python3 "$ROOT/tests/live/prepare_window_config.py" "$E2E_LIVE_CONFIG" "$HOME/.zhuye/config.toml"
else
    # 所有模型流量只发往隔离的本地 Python SSE 替身。
    port_file="$RESULT_DIR/e2e-macos-mock-port"
    mock_log="$RESULT_DIR/e2e-macos-mock-provider.log"
    rm -f "$port_file"
    python3 -u "$HERE/mock_provider.py" "$port_file" >"$mock_log" 2>&1 &
    MOCK_PID=$!
    for _ in $(seq 1 100); do
        [ -s "$port_file" ] && break
        kill -0 "$MOCK_PID" 2>/dev/null || break
        sleep 0.2
    done
    if [ ! -s "$port_file" ]; then
        echo '本地模型替身未就绪' >&2
        [ -s "$mock_log" ] && cat "$mock_log" >&2 || true
        exit 1
    fi
    mock_port=$(cat "$port_file")
    [[ "$mock_port" =~ ^[0-9]+$ ]] || { echo '本地模型端口无效' >&2; exit 1; }
    cat > "$HOME/.zhuye/config.toml" <<CONFIG
[active]
provider = "anthropic"
[anthropic]
api_key = "test-key"
base_url = "http://127.0.0.1:$mock_port"
model = "mock-model"
[hooks]
enabled = []
CONFIG
fi

# 应用进程必须在隔离工作区与隔离 HOME 下启动。
(cd "$APP_CWD" && export CFFIXED_USER_HOME="$HOME" && exec "$APP_BIN") >"$RESULT_DIR/e2e-macos-window.log" 2>&1 &
APP_PID=$!

probe_log="$RESULT_DIR/e2e-macos-window-probe.log"
found=0
for _ in $(seq 1 60); do
    kill -0 "$APP_PID" 2>/dev/null || break
    if swift "$HERE/macos_window_probe.swift" "$APP_PID" >"$probe_log" 2>&1; then
        found=1
        break
    fi
    sleep 0.5
done

if [ "$found" -ne 1 ]; then
    echo "真实 GPUI 窗口 30s 未出现在系统窗口层" >&2
    cat "$probe_log" >&2 || true
    tail -30 "$RESULT_DIR/e2e-macos-window.log" >&2 || true
    exit 1
fi

window_id="$(sed -n 's/.*window=\([0-9][0-9]*\).*/\1/p' "$probe_log" | head -1)"
shot="$RESULT_DIR/e2e-window-macos.png"
screencapture -x -o -l "$window_id" "$shot" >/dev/null 2>&1 || true

# 窗口出现后继续保持 3 秒,捕获启动即崩、首帧退出和窗口闪烁。
sleep 3
if ! kill -0 "$APP_PID" 2>/dev/null; then
    echo "窗口出现后应用进程退出" >&2
    tail -30 "$RESULT_DIR/e2e-macos-window.log" >&2 || true
    exit 1
fi
if ! swift "$HERE/macos_window_probe.swift" "$APP_PID" >"$probe_log" 2>&1; then
    echo "3 秒后窗口不再在屏" >&2
    cat "$probe_log" >&2
    exit 1
fi

if ! screencapture -x -o -l "$window_id" "$shot" >/dev/null 2>&1 || [ ! -s "$shot" ]; then
    echo "macOS 截图失败或产物为空:$shot" >&2
    exit 3
fi

raw="$RESULT_DIR/e2e-macos-scenarios.raw"
if [ "$scenario" = "window-launch" ]; then
    printf 'PASS\t窗口场景: %s\n' "$scenario" > "$raw"
else
    printf 'SKIP\t窗口场景: %s\t交互场景仅支持 window-launch(或由 GPUI L2 无头套件覆盖)\n' "$scenario" > "$raw"
fi

echo "macOS native GPUI window verified: $(cat "$probe_log")"
