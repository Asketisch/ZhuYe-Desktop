#!/usr/bin/env bash
# tests/e2e/run.sh —— L5 纯 Rust GPUI 原生真窗口冒烟层。
# 每个独立场景运行在独立 HOME、工作区和进程中：
#   - macOS 使用 CGWindow 探针及 screencapture 验证 Metal 主窗口渲染与存活；
#   - Linux 使用 xvfb-run 下原生窗口进程冒烟；
#   - Windows 使用隔离 USERPROFILE 原生窗口进程冒烟。
# E2E_REQUIRED=1 要求依赖齐备；GATE_STRICT=1 拒绝所有跳过。
# E2E_SKIP_WINDOW=1 可跳过窗口冒烟；E2E_SCENARIOS 选择场景；
# E2E_APP_BIN 指定预先构建的可执行文件绝对路径；E2E_KEEP=1 保留隔离现场。

set -u

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "$HERE/../lib.sh"
source "$HERE/window-env.sh"

cd "$ROOT"

suite_begin "e2e"
RESULT_DIR="$(cd "$RESULT_DIR" && pwd)"
# 每轮都清除旧窗口输出，启动失败时不能上传上次截图或显示旧日志。
rm -f "$RESULT_DIR/e2e-window.log" "$RESULT_DIR/e2e-window.png" \
    "$RESULT_DIR/e2e-window-cases.raw" "$RESULT_DIR/e2e-macos-scenarios.raw" \
    "$RESULT_DIR/e2e-window-macos.png" "$RESULT_DIR/e2e-macos-window.log"
rm -f "$RESULT_DIR"/window-*.png

PLATFORM="$(uname -s)"
ISO_HOME=""
ISO_CWD=""
APP_PID=""
MOCK_PID=""
WINDOWS_NATIVE=0
case "$PLATFORM" in
    MINGW*|MSYS*|CYGWIN*)
        WINDOWS_NATIVE=1
        source "$HERE/windows-env.sh"
        ;;
esac

stop_e2e_process() {
    local pid="$1" group="${2:-0}" target="$1" attempt
    if [ "$WINDOWS_NATIVE" = 1 ]; then
        stop_windows_process_tree "$pid" || true
    else
        [ "$group" = 0 ] || target="-$pid"
        kill -TERM -- "$target" 2>/dev/null || kill -TERM "$pid" 2>/dev/null || true
        for attempt in 1 2 3 4 5; do
            if ! kill -0 -- "$target" 2>/dev/null && ! kill -0 "$pid" 2>/dev/null; then break; fi
            sleep 0.1
        done
        kill -KILL -- "$target" 2>/dev/null || kill -KILL "$pid" 2>/dev/null || true
    fi
    wait "$pid" 2>/dev/null || true
}

cleanup_e2e() {
    if [ -n "${APP_PID:-}" ]; then
        stop_e2e_process "$APP_PID" 1
        APP_PID=""
    fi
    if [ -n "${MOCK_PID:-}" ]; then
        stop_e2e_process "$MOCK_PID"
        MOCK_PID=""
    fi
    cd "$ROOT" || return 1
    if [ "${E2E_KEEP:-0}" = 1 ] && [ -n "${ISO_HOME:-}" ]; then
        echo "  保留隔离现场: HOME=$ISO_HOME 工作区=${ISO_CWD}（HOME 可能包含凭据）"
        ISO_HOME=""
        ISO_CWD=""
    else
        local attempt
        for attempt in 1 2 3; do
            cleanup_isolated_env && return 0
            [ "$attempt" = 3 ] || sleep 0.5
        done
        echo "隔离目录清理失败: HOME=$ISO_HOME 工作区=$ISO_CWD" >&2
        return 1
    fi
}
trap cleanup_e2e EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# 真模型模式只接受显式授权与绝对配置路径，默认绝不联网。
if [ "${E2E_LIVE_MODE:-0}" = 1 ]; then
    if [ "${ZHUYE_LIVE:-0}" != 1 ] || [[ "${E2E_SCENARIO:-}" != live-chat && "${E2E_SCENARIO:-}" != live-session ]] ||
       [[ "${E2E_LIVE_CONFIG:-}" != /* ]] || [ ! -f "${E2E_LIVE_CONFIG:-}" ]; then
        tcase "实模型窗口配置有效" false
        tfinish
        exit 1
    fi
fi

if [ -z "${E2E_SCENARIO:-}" ]; then
    if [ "${E2E_SKIP_WINDOW:-0}" != 1 ]; then
        source "$HERE/scenario-runner.sh"
        run_window_scenarios
    elif [ "${E2E_REQUIRED:-0}" = 1 ]; then
        tcase "窗口冒烟不能跳过(E2E_REQUIRED=1)" false
    else
        tskip "窗口冒烟" "E2E_SKIP_WINDOW=1"
    fi
    tfinish
    exit $?
fi

# 每个选中的场景独立报告缺失的前置条件，严格门禁可据此拒绝跳过。
deps=(python3)
raw="$RESULT_DIR/e2e-window-cases.raw"
missing=()
case "$PLATFORM" in
    Linux) deps+=(xvfb-run setsid) ;;
    Darwin) deps+=(swift swiftc screencapture); raw="$RESULT_DIR/e2e-macos-scenarios.raw" ;;
    MINGW*|MSYS*|CYGWIN*) deps+=(cygpath taskkill.exe) ;;
    *) missing+=("平台 $PLATFORM") ;;
esac
APP_BIN="${E2E_APP_BIN:-}"
if [ -z "$APP_BIN" ]; then
    deps+=(cargo)
elif [[ "$APP_BIN" != /* ]] || [ ! -f "$APP_BIN" ] || [ ! -x "$APP_BIN" ]; then
    printf 'FAIL\t窗口场景: %s\tE2E_APP_BIN 需要可执行文件的 Bash 绝对路径\n' "$E2E_SCENARIO" > "$raw"
    suite_absorb "$raw"
    tfinish
    exit 1
fi
for dep in "${deps[@]}"; do require_cmd "$dep" || missing+=("$dep"); done
if [ "${#missing[@]}" -gt 0 ]; then
    status=SKIP
    [ "${E2E_REQUIRED:-0}" != 1 ] || status=FAIL
    printf '%s\t窗口场景: %s\t缺少 %s\n' "$status" "$E2E_SCENARIO" "${missing[*]}" > "$raw"
    suite_absorb "$raw"
    tfinish
    exit $?
fi

# Cargo 在原环境中检查当前源码；窗口和模型只在隔离目录建立之后启动。
if [ -z "$APP_BIN" ]; then
    APP_BIN="$ROOT/target/debug/zhuye-desktop"
    [ "$WINDOWS_NATIVE" != 1 ] || APP_BIN="$APP_BIN.exe"
    if ! tcase_log "构建 GPUI 调试二进制(cargo build -p zhuye-gpui)" "$RESULT_DIR/e2e-window-build.log" \
        cargo build --manifest-path "$ROOT/Cargo.toml" -p zhuye-gpui --bin zhuye-desktop; then
        tfinish
        exit 1
    fi
else
    printf '本场景使用预构建的调试二进制 %s\n' "$APP_BIN" > "$RESULT_DIR/e2e-window-build.log"
fi
if [ ! -x "$APP_BIN" ] || ! make_isolated_env || ! configure_window_environment "$PLATFORM"; then
    tcase "创建窗口场景隔离环境" false
    tfinish
    exit 1
fi
if [ "$WINDOWS_NATIVE" = 1 ] && ! configure_windows_isolation; then
    tcase "Windows 窗口原生路径隔离" false
    tfinish
    exit 1
fi

if [ "$PLATFORM" = Darwin ]; then
    tcase_log "macOS 原生 GPUI 窗口冒烟" "$RESULT_DIR/e2e-macos-smoke.log" \
        bash "$HERE/macos_window_smoke.sh" "$APP_BIN" "$RESULT_DIR" "$ISO_CWD"
    if [ -s "$raw" ]; then
        suite_absorb "$raw"
    else
        tcase "macOS 场景结果可读" false
    fi
    cleanup_e2e || tcase "窗口场景隔离目录清理" false
    tfinish
    exit $?
fi

prepare_window_model() {
    if [ "${E2E_LIVE_MODE:-0}" = 1 ]; then
        local live_script="$ROOT/tests/live/prepare_window_config.py"
        local live_cfg="$E2E_LIVE_CONFIG"
        local live_out="$HOME/.zhuye/config.toml"
        if [ "$WINDOWS_NATIVE" = 1 ]; then
            live_script=$(cygpath -am "$live_script") || return 1
            live_cfg=$(cygpath -am "$live_cfg") || return 1
            live_out=$(cygpath -am "$live_out") || return 1
        fi
        python3 -u "$live_script" "$live_cfg" "$live_out"
        return $?
    fi
    local port_file="$RESULT_DIR/e2e-mock-port" mock_log="$RESULT_DIR/e2e-mock-provider.log" mock_port
    local mock_script="$HERE/mock_provider.py" py_port_file="$port_file"
    if [ "$WINDOWS_NATIVE" = 1 ]; then
        mock_script=$(cygpath -am "$mock_script") || return 1
        py_port_file=$(cygpath -am "$port_file") || return 1
    fi
    rm -f "$port_file"
    # 与 macOS 冒烟对齐启用 -u 无缓冲，并预留 60s 轮询窗口覆盖 Windows 冷启动 Python 与 Defender 扫描耗时。
    python3 -u "$mock_script" "$py_port_file" > "$mock_log" 2>&1 &
    MOCK_PID=$!
    for _ in $(seq 1 300); do
        [ ! -s "$port_file" ] || break
        kill -0 "$MOCK_PID" 2>/dev/null || break
        sleep 0.2
    done
    if [ ! -s "$port_file" ]; then
        echo '本地模型替身未就绪' >&2
        [ -s "$mock_log" ] && cat "$mock_log" >&2 || true
        return 1
    fi
    mock_port=$(cat "$port_file") || return 1
    [[ "$mock_port" =~ ^[1-9][0-9]*$ ]] || return 1
    cat > "$HOME/.zhuye/config.toml" <<EOF || return 1
[active]
provider = "anthropic"
[anthropic]
api_key = "test-key"
base_url = "http://127.0.0.1:$mock_port"
model = "mock-model"
[hooks]
enabled = []
EOF
}

if ! prepare_window_model; then
    tcase "为隔离工作区准备模型配置" false
    cleanup_e2e || true
    tfinish
    exit 1
fi

if [ "$PLATFORM" = Linux ]; then
    (cd "$ISO_CWD" && exec setsid env LIBGL_ALWAYS_SOFTWARE=1 xvfb-run -a "$APP_BIN") >"$RESULT_DIR/e2e-window.log" 2>&1 &
else
    (cd "$ISO_CWD" && exec "$APP_BIN") >"$RESULT_DIR/e2e-window.log" 2>&1 &
fi
APP_PID=$!
sleep 3
if kill -0 "$APP_PID" 2>/dev/null; then
    printf 'PASS\t窗口场景: %s\n' "$E2E_SCENARIO" > "$raw"
else
    printf 'FAIL\t窗口场景: %s\t原生 GPUI 窗口 3s 内退出\n' "$E2E_SCENARIO" > "$raw"
fi
stop_e2e_process "$APP_PID" 1
APP_PID=""
suite_absorb "$raw"
cleanup_e2e || tcase "窗口场景隔离目录清理" false
tfinish
