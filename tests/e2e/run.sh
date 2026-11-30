#!/usr/bin/env bash
# tests/e2e/run.sh —— L5 真窗口场景与视觉截图。
# Linux/Windows 用 WebDriver 驱动真实窗口；每个独立场景运行在独立
# HOME、工作区和进程中。macOS 使用系统窗口探针及辅助功能驱动；
# 无权限或尚未适配的场景逐项记为 SKIP。
# 视觉层使用真实前端与 fakeBackend；像素比较当前关闭，仅生成截图。
# E2E_REQUIRED=1 要求依赖齐备；GATE_STRICT=1 拒绝所有跳过。
# E2E_SKIP_WINDOW / E2E_SKIP_VISUAL 可选择子层；E2E_SCENARIOS 选择
# 空格分隔的窗口场景；E2E_SCENARIO_TIMEOUT 指定单场景秒数。
# E2E_APP_BIN 指定同一份源码预先构建的调试二进制（Bash 绝对路径）。
# VISUAL_UPDATE=1 显式更新基线；E2E_KEEP=1 保留隔离现场。

set -u

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "$HERE/../lib.sh"
source "$HERE/window-env.sh"

cd "$ROOT"

suite_begin "e2e"
RESULT_DIR="$(cd "$RESULT_DIR" && pwd)"
# 每轮都清除旧窗口输出，启动失败时不能上传上次截图或显示旧日志。
rm -f "$RESULT_DIR/e2e-window.log" "$RESULT_DIR/e2e-window.png" "$RESULT_DIR/e2e-window-results.json" "$RESULT_DIR/e2e-window-cases.raw" "$RESULT_DIR/e2e-macos-accessibility.log" "$RESULT_DIR/e2e-macos-scenarios.raw" "$RESULT_DIR/e2e-window-macos.png" "$RESULT_DIR/macos-chat-tree.json" "$RESULT_DIR/macos-chat-driver.log"
rm -f "$RESULT_DIR"/window-*.png

PLATFORM="$(uname -s)"
ISO_HOME=""
ISO_CWD=""
CLIENT_PID=""
DRIVER_PID=""
MOCK_PID=""
VITE_PID=""
WINDOWS_WEBDRIVER=0
case "$PLATFORM" in
    MINGW*|MSYS*|CYGWIN*)
        WINDOWS_WEBDRIVER=1
        source "$HERE/windows-env.sh"
        ;;
esac

stop_e2e_process() {
    local pid="$1" group="${2:-0}" target="$1" attempt
    if [ "$WINDOWS_WEBDRIVER" = 1 ]; then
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
    if [ -n "${CLIENT_PID:-}" ]; then
        stop_e2e_process "$CLIENT_PID"
        CLIENT_PID=""
    fi
    if [ -n "${DRIVER_PID:-}" ]; then
        stop_e2e_process "$DRIVER_PID" 1
        DRIVER_PID=""
    fi
    if [ -n "${MOCK_PID:-}" ]; then
        stop_e2e_process "$MOCK_PID"
        MOCK_PID=""
    fi
    if [ -n "${VITE_PID:-}" ]; then
        stop_e2e_process "$VITE_PID" 1
        VITE_PID=""
    fi
    cd "$ROOT" || return 1
    if [ "${E2E_KEEP:-0}" = 1 ] && [ -n "${ISO_HOME:-}" ]; then
        echo "  保留隔离现场: HOME=$ISO_HOME 工作区=$ISO_CWD（HOME 可能包含凭据）"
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

# ── A. 视觉回归(全平台可跑,Chromium headless)───────────────────────────
run_visual() {
    # 1) 构建浏览器态前端(fakeBackend shim 注入)。
    if ! tcase_log "视觉层前端构建(vite build --config vite.config.visual.ts)" \
        "$RESULT_DIR/e2e-visual-build.log" \
        pnpm exec vite build --config vite.config.visual.ts; then
        return 1
    fi
    if [ ! -s "$ROOT/dist-visual/index.html" ]; then
        tcase "视觉层前端构建产物(dist-visual/index.html)" false
        echo "         │ dist-visual/ 未产出,视觉回归无法继续"
        return 1
    fi
    # 2) 基线策略:VISUAL_UPDATE=1 → 清空当前平台基线目录(重生成);否则比对。
    #    基线在视觉 spec 旁的 tests/visual/__baselines__/<platform>/(不是本目录)。
    case "$PLATFORM" in
        Darwin) VISUAL_PLATFORM="macos" ;;
        MINGW*|MSYS*|CYGWIN*) VISUAL_PLATFORM="windows" ;;
        *) VISUAL_PLATFORM="linux" ;;
    esac
    export VISUAL_BASELINES_DIR="$ROOT/tests/visual/__baselines__/$VISUAL_PLATFORM"
    if [ "${VISUAL_UPDATE:-0}" = "1" ]; then
        rm -rf "$VISUAL_BASELINES_DIR"
        echo "  ↳ VISUAL_UPDATE=1 —— 基线将全部重生成(人工审查后入库)"
    fi
    # 3) Playwright(仅下载 Chromium;core 包免 postinstall 浏览器全家桶)。
    #    依赖缺失必须**记录成用例**(tskip / 失败),不能只 echo —— 否则
    #    E2E_REQUIRED=1 的发布流水线里"该跑没跑"与"跑了"无法区分。
    if ! node -e "require.resolve('playwright-core/package.json')" >/dev/null 2>&1; then
        if [ "${E2E_REQUIRED:-0}" = "1" ]; then
            tcase "视觉回归(playwright 依赖齐备)" false
            echo "         │ E2E_REQUIRED=1:playwright-core 未安装,判失败(先: pnpm exec playwright-core install chromium)"
            return 1
        fi
        tskip "视觉回归" "playwright-core 未安装(先: pnpm install --with-playwright 或 pnpm dlx playwright install chromium)"
        return 0
    fi
    # 4) 用 vitest 跑视觉 spec(复用仓库的 vitest 基建;--config 指向
    #    视觉专用 vitest 配置,与常规测试隔离)。
    if ! tcase_log "视觉回归(全路由 × dark/light 基线比对)" \
        "$RESULT_DIR/e2e-visual.log" \
        pnpm exec vitest run --config tests/visual/vitest.config.ts tests/visual; then
        return 1
    fi
    if [ "${VISUAL_UPDATE:-0}" = "1" ] || grep -qF '[visual] 首跑:写入 ' "$RESULT_DIR/e2e-visual.log"; then
        tskip "视觉基线比对" "本次生成了基线，须审查后重新运行比对"
    fi
}

if [ -z "${E2E_SCENARIO:-}" ]; then
    if [ "${E2E_SKIP_VISUAL:-0}" = 1 ]; then
        if [ "${E2E_REQUIRED:-0}" = 1 ]; then
            tcase "视觉回归不能跳过(E2E_REQUIRED=1)" false
        else
            tskip "视觉回归" "E2E_SKIP_VISUAL=1"
        fi
    elif ! require_cmd pnpm || ! require_node_deps; then
        if [ "${E2E_REQUIRED:-0}" = 1 ]; then
            tcase "视觉层依赖齐备" false
        else
            tskip "视觉回归" "缺 pnpm / node_modules"
        fi
    else
        run_visual
    fi
    if [ "${E2E_SKIP_WINDOW:-0}" != 1 ]; then
        if require_cmd node && require_node_deps; then
            tcase_log "窗口本地模型替身协议" "$RESULT_DIR/e2e-mock-provider-test.log" node --test "$HERE/mock-provider.test.mjs"
        fi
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
deps=(node curl)
raw="$RESULT_DIR/e2e-window-cases.raw"
missing=()
case "$PLATFORM" in
    Linux) deps+=(tauri-driver WebKitWebDriver xvfb-run setsid) ;;
    Darwin) deps+=(swift swiftc screencapture python3); raw="$RESULT_DIR/e2e-macos-scenarios.raw" ;;
    MINGW*|MSYS*|CYGWIN*) deps+=(tauri-driver msedgedriver cygpath taskkill.exe sh.exe) ;;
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
[ "${E2E_LIVE_MODE:-0}" != 1 ] || deps+=(python3)
for dep in "${deps[@]}"; do require_cmd "$dep" || missing+=("$dep"); done
require_node_deps || missing+=(node_modules)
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
    [ "$WINDOWS_WEBDRIVER" != 1 ] || APP_BIN="$APP_BIN.exe"
    if ! tcase_log "构建调试二进制(cargo build -p zhuye-desktop)" "$RESULT_DIR/e2e-window-build.log" cargo build -p zhuye-desktop; then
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
if [ "$WINDOWS_WEBDRIVER" = 1 ] && ! configure_windows_isolation; then
    tcase "Windows 窗口原生路径隔离" false
    tfinish
    exit 1
fi

if [ "$PLATFORM" = Darwin ]; then
    tcase_log "macOS 原生窗口与辅助功能" "$RESULT_DIR/e2e-macos-smoke.log" \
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

start_dev_server() {
    # 不复用已经占用 devUrl 的未知服务。
    if (exec 3<>/dev/tcp/127.0.0.1/5173) 2>/dev/null; then
        echo "端口 5173 已被占用" > "$RESULT_DIR/e2e-vite.log"
        return 1
    fi
    if [ "$PLATFORM" = "Linux" ]; then
        (cd "$ROOT" && exec setsid node "$ROOT/node_modules/vite/bin/vite.js" --strictPort) > "$RESULT_DIR/e2e-vite.log" 2>&1 &
    else
        (cd "$ROOT" && exec node "$ROOT/node_modules/vite/bin/vite.js" --strictPort) > "$RESULT_DIR/e2e-vite.log" 2>&1 &
    fi
    VITE_PID=$!
    local i
    for i in $(seq 1 60); do
        kill -0 "$VITE_PID" 2>/dev/null || return 1
        curl --noproxy '*' -fsS http://localhost:5173/ >/dev/null 2>&1 && return 0
        sleep 0.5
    done
    return 1
}

prepare_window_model() {
    if [ "${E2E_LIVE_MODE:-0}" = 1 ]; then
        python3 "$ROOT/tests/live/prepare_window_config.py" "$E2E_LIVE_CONFIG" "$HOME/.zhuye/config.toml"
        return $?
    fi
    local port_file="$RESULT_DIR/e2e-mock-port" mock_port
    rm -f "$port_file"
    node "$HERE/mock-provider.mjs" "$port_file" > "$RESULT_DIR/e2e-mock-provider.log" 2>&1 &
    MOCK_PID=$!
    for _ in $(seq 1 60); do
        [ ! -s "$port_file" ] || break
        kill -0 "$MOCK_PID" 2>/dev/null || return 1
        sleep 0.5
    done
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
    if [ "$WINDOWS_WEBDRIVER" = 1 ]; then
        # Windows 无 OS 沙箱，只对本地确定性模型开放审批后执行。
        printf '\n[sandbox]\nos_level = false\n' >> "$HOME/.zhuye/config.toml" || return 1
        export ZHUYE_UNTRUSTED_ALLOW_BARE=1
    fi
}

start_driver() {
    local log="$RESULT_DIR/e2e-tauri-driver.log"
    if (exec 3<>/dev/tcp/127.0.0.1/4444) 2>/dev/null; then
        echo "端口 4444 已被占用" > "$log"
        return 1
    fi
    if [ "$PLATFORM" = Linux ]; then
        # 将真实窗口及其显示服务器放入可回收的独立进程组。
        setsid env WEBKIT_DISABLE_COMPOSITING_MODE=1 xvfb-run -a tauri-driver > "$log" 2>&1 &
    else
        HOME="$USERPROFILE" tauri-driver > "$log" 2>&1 &
    fi
    DRIVER_PID=$!
    for _ in $(seq 1 60); do
        kill -0 "$DRIVER_PID" 2>/dev/null || return 1
        (exec 3<>/dev/tcp/127.0.0.1/4444) 2>/dev/null && return 0
        sleep 0.5
    done
    return 1
}

if [ "${E2E_PREBUILT:-0}" = 1 ]; then
    # 预构建二进制(release / .app)内嵌前端资产,无需 Vite dev server ——
    # UTM 来宾环境不必装 node 工具链之外的构建依赖。见 tests/README.md。
    echo "E2E_PREBUILT=1 —— 跳过 vite dev server(前端内嵌于二进制)" >> "$RESULT_DIR/e2e-vite.log" 2>/dev/null || true
    if ! prepare_window_model; then
        tcase "为隔离工作区准备模型配置" false
        tfinish
        exit 1
    fi
elif ! start_dev_server; then
    tcase "vite dev server 就绪(30s)" false
elif ! prepare_window_model; then
    tcase "为隔离工作区准备模型配置" false
elif ! start_driver; then
    tcase "tauri-driver 就绪(30s)" false
else
    rc=0
    bash "$HERE/window-client.sh" "$APP_BIN" "$RESULT_DIR" "$ISO_CWD" > "$RESULT_DIR/e2e-window.log" 2>&1 &
    CLIENT_PID=$!
    wait "$CLIENT_PID" || rc=$?
    CLIENT_PID=""
    if [ -s "$RESULT_DIR/e2e-window-results.json" ] &&
        node "$HERE/fold-window-results.mjs" "$RESULT_DIR/e2e-window-results.json" > "$raw"; then
        suite_absorb "$raw"
    else
        tcase "窗口场景结果可读" false
    fi
    if [ "$rc" -ne 0 ] && ! grep -q '^FAIL' "$raw" 2>/dev/null; then
        tcase "窗口测试进程正常退出" false
    fi
fi
cleanup_e2e || tcase "窗口场景隔离目录清理" false
tfinish
