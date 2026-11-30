#!/usr/bin/env bash
# macOS 真窗口冒烟:macOS 无 Tauri WebDriver 桥,改用系统窗口层验证真实窗口。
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

VITE_PID=""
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
    if [ -n "$VITE_PID" ]; then
        kill "$VITE_PID" 2>/dev/null || true
        wait "$VITE_PID" 2>/dev/null || true
    fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

if [ "${E2E_PREBUILT:-0}" = 1 ]; then
    # 预构建二进制内嵌前端资产,无需 Vite dev server(UTM 来宾免装构建链)。
    echo "E2E_PREBUILT=1 —— 跳过 vite dev server" > "$RESULT_DIR/e2e-macos-vite.log"
else
if (exec 3<>/dev/tcp/127.0.0.1/5173) 2>/dev/null; then
    echo "端口 5173 已被占用" >&2
    exit 2
fi
node "$ROOT/node_modules/vite/bin/vite.js" --strictPort >"$RESULT_DIR/e2e-macos-vite.log" 2>&1 &
VITE_PID=$!
ready=0
for _ in $(seq 1 60); do
    kill -0 "$VITE_PID" 2>/dev/null || break
    if curl --noproxy '*' -fsS http://localhost:5173/ >/dev/null 2>&1; then
        ready=1
        break
    fi
    sleep 0.5
done
if [ "$ready" -ne 1 ]; then
    echo "Vite dev server 30s 未就绪" >&2
    tail -20 "$RESULT_DIR/e2e-macos-vite.log" >&2 || true
    exit 2
fi
fi

if [ "${E2E_LIVE_MODE:-0}" = 1 ]; then
    python3 "$ROOT/tests/live/prepare_window_config.py" "$E2E_LIVE_CONFIG" "$HOME/.zhuye/config.toml"
else
# 所有模型流量只发往隔离的本地替身。
port_file="$RESULT_DIR/e2e-macos-mock-port"
rm -f "$port_file"
node "$HERE/mock-provider.mjs" "$port_file" >"$RESULT_DIR/e2e-macos-mock-provider.log" 2>&1 &
MOCK_PID=$!
for _ in $(seq 1 60); do
    [ -s "$port_file" ] && break
    kill -0 "$MOCK_PID" 2>/dev/null || break
    sleep 0.5
done
[ -s "$port_file" ] || { echo '本地模型替身未就绪' >&2; exit 1; }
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

# Vite 必须在仓库根启动；应用本身必须在隔离工作区启动。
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
    echo "真实窗口 30s 未出现在系统窗口层" >&2
    cat "$probe_log" >&2 || true
    tail -30 "$RESULT_DIR/e2e-macos-window.log" >&2 || true
    exit 1
fi

window_id="$(sed -n 's/.*window=\([0-9][0-9]*\).*/\1/p' "$probe_log" | head -1)"
shot="$RESULT_DIR/e2e-window-macos.png"
screencapture -x -o -l "$window_id" "$shot" >/dev/null 2>&1 || true
# 允许驱动的场景真跑；辅助功能权限或控件不可用时如实登记未覆盖。
raw="$RESULT_DIR/e2e-macos-scenarios.raw"
: > "$raw"
# 固定驱动路径，便于系统辅助功能授权在不同场景和运行间保持有效。
ax_driver="$ROOT/.test-results/macos-ax-driver"
ax_ready=0
if [ ! -x "$ax_driver" ] || [ "$HERE/macos_ax_driver.swift" -nt "$ax_driver" ]; then
    mkdir -p "$(dirname "$ax_driver")"
    tmp_driver="${ax_driver}.$$"
    if ! swiftc "$HERE/macos_ax_driver.swift" -o "$tmp_driver" >"$RESULT_DIR/e2e-macos-ax-build.log" 2>&1; then
        rm -f "$tmp_driver"
        echo '辅助功能驱动构建失败' >&2
        tail -20 "$RESULT_DIR/e2e-macos-ax-build.log" >&2
        exit 1
    fi
    mv -f "$tmp_driver" "$ax_driver"
fi
# WebKit 的 AXWebArea 晚于系统窗口建立，等待它与输入框都可见。
# 60s 上限:Vite 冷启动的首屏(chunk 全量 transform)可能远超 20s。
# 关键:每轮先经 System Events「戳」一下被测进程 —— WKWebView 的辅助
# 功能树需要 AX 客户端首次连接才构建;AX 驱动的 snapshot 连接触发不了
# 它(实测树只有系统级 6 元素),System Events 连接后树才完整(92 元素)。
# 这也是此前偶发「AX 树未就绪」SKIP 与组合键断言不稳的共同根因。
for _ in $(seq 1 60); do
    osascript -e "tell application \"System Events\" to count windows of (first application process whose unix id is $APP_PID)" >/dev/null 2>&1 || true
    rc=0
    "$ax_driver" "$APP_PID" snapshot >"$RESULT_DIR/e2e-macos-ax-tree.json" 2>"$RESULT_DIR/e2e-macos-ax-error.log" || rc=$?
    [ "$rc" != 3 ] || break
    if [ "$rc" = 0 ] && grep -qF AXWebArea "$RESULT_DIR/e2e-macos-ax-tree.json" &&
        grep -qF AXTextArea "$RESULT_DIR/e2e-macos-ax-tree.json"; then
        ax_ready=1
        break
    fi
    sleep 1
done
scenario_timeout="${E2E_SCENARIO_TIMEOUT:-900}"
[[ "$scenario_timeout" =~ ^[1-9][0-9]*$ ]] || { echo '无效的场景超时' >&2; exit 1; }
if [ "$ax_ready" != 1 ]; then
    reason="$(cat "$RESULT_DIR/e2e-macos-ax-error.log")"
    printf 'SKIP\t窗口场景: %s\t%s\n' "$scenario" "${reason:-无法从系统辅助功能树访问 WebView 输入框}" > "$raw"
else
    rc=0
    run_with_timeout "$scenario_timeout" bash "$HERE/macos_agent_scenario.sh" "$ax_driver" "$APP_PID" "$RESULT_DIR" "$APP_CWD" "$scenario" || rc=$?
    case "$rc" in
        0) printf 'PASS\t窗口场景: %s\n' "$scenario" > "$raw" ;;
        4) printf 'SKIP\t窗口场景: %s\t%s\n' "$scenario" "$(tail -1 "$RESULT_DIR/macos-agent-driver.log")" > "$raw" ;;
        *) reason="$(tail -1 "$RESULT_DIR/macos-agent-driver.log")"; printf 'FAIL\t窗口场景: %s\t驱动退出码 %s %s\n' "$scenario" "$rc" "$reason" > "$raw" ;;
    esac
fi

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

shot="$RESULT_DIR/e2e-window-macos.png"
if ! screencapture -x -o -l "$window_id" "$shot" >/dev/null 2>&1 || [ ! -s "$shot" ]; then
    echo "macOS 截图失败或产物为空:$shot" >&2
    exit 3
fi

echo "macOS native window verified: $(cat "$probe_log")"
