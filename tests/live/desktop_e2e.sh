#!/usr/bin/env bash
# tests/live/desktop_e2e.sh —— 桌面端无头全链路端到端演练套件（双轨，无 GUI）。
#
# ## 定位
#
# 参考上游 `zhuye-agent/tests/live/cli_e2e.sh` 的双轨真实 Wire 架构：
#   1) 离线网关轨道（`ZHUYE_E2E_GATEWAY=1`）：
#      经无头 `desktop_ipc_bridge` 驱动纯 Rust 宿主机生产服务（`zhuye_desktop_host::services`）
#      与 AgentThread，对端接上游共享假网关（`ScriptedGateway`），走真实 reqwest
#      HTTP/SSE + 前后台事件通道，零 token、零外网、100% 确定性（纳入 `e2e-gateway`）。
#   2) 真模型轨道（`ZHUYE_LIVE=1`）：
#      对接 `tests/live/desktop_e2e.toml`（或 `cli_e2e.toml`）配置的真实模型端点，
#      本地验证真实推理、工具决策、流式切片与多会话后台行为。
#
# 每个场景一个独立进程：崩溃 / 超时互不牵连；每个检查项折成标准门禁用例（PASS/FAIL/SKIP）。
# 每个场景的墙钟耗时打印到套件输出，并写入 $RESULT_DIR/desktop-e2e-timing.log。
# 真机 GUI 窗口测试由 `tests/e2e/` 与 `tests/live/window_e2e.sh` 负责，不纳入本套件。
#
# ## 跑法
#
#   # 1) 离线网关模式（零 token、零外网、跑全部 15 组 66 场景）
#   ZHUYE_E2E_GATEWAY=1 bash tests/live/desktop_e2e.sh
#
#   # 2) 真模型模式（需要配置的模型端点可达）
#   ZHUYE_LIVE=1 bash tests/live/desktop_e2e.sh
#
#   # 3) 定向筛选场景（空格或逗号分隔）
#   ZHUYE_E2E_GATEWAY=1 ZHUYE_E2E_SCENARIOS="plan_dev_commit background_session_switch" bash tests/live/desktop_e2e.sh
#
# 常用环境变量：
#   ZHUYE_E2E_GATEWAY         —— 设 1 启用离线网关轨道
#   ZHUYE_LIVE                —— 设 1 启用真模型轨道
#   ZHUYE_E2E_TOML            —— 显式指定配置 TOML 路径
#   ZHUYE_DESKTOP_IPC_BIN     —— 指定预构建的 desktop_ipc_bridge 可执行文件
#   ZHUYE_E2E_SCENARIOS       —— 只跑指定场景（空格或逗号分隔）
#   ZHUYE_E2E_TIMEOUT         —— 单场景超时秒数（网关默认 150，真模型默认 900）
#   ZHUYE_E2E_KEEP=1          —— 保留隔离临时目录与日志供排查
#   ZHUYE_E2E_AUTO_BUILD      —— 缺桥接二进制时是否自动 cargo build（默认 1）
#   ZHUYE_E2E_VERIFY_MATERIAL —— 是否校验桌面物料清单（默认 1；置 0 关闭并自行负责）
#   ZHUYE_E2E_JOBS            —— 场景并发数（默认 1；离线网关可在 CI 设为 4）
#   ZHUYE_E2E_SEED            —— 场景随机种子（默认继承调度器 RUNNER_SEED，未设置时为 42）

set -u
export PYTHONDONTWRITEBYTECODE=1

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "$HERE/../lib.sh"

SUITE_ALIAS="${DESKTOP_E2E_SUITE_NAME:-live-desktop-e2e}"
suite_begin "$SUITE_ALIAS"

# ── 1. 模式门控（先判定是否跳过，避免默认空跑时误触发构建）──────────────────
GATEWAY="${ZHUYE_E2E_GATEWAY:-0}"
LIVE="${ZHUYE_LIVE:-0}"
if [ "$GATEWAY" != "1" ] && [ "$LIVE" != "1" ]; then
    tskip "桌面无头全链路端到端" "未设 ZHUYE_LIVE=1(真模型)或 ZHUYE_E2E_GATEWAY=1(离线网关)，默认不发网络请求"
    tfinish
    exit 0
fi

if ! require_cmd python3; then
    tskip "桌面无头全链路端到端" "未安装 python3"
    tfinish
    exit 0
fi

# ── 2. 桥接二进制定位与按需构建 ────────────────────────────────────────────
EXE_SUFFIX=""
case "$(uname -s)" in
    MINGW*|MSYS*|CYGWIN*) EXE_SUFFIX=".exe" ;;
esac

DEFAULT_BRIDGE="$ROOT/target/debug/examples/desktop_ipc_bridge${EXE_SUFFIX}"
BRIDGE_BIN="${ZHUYE_DESKTOP_IPC_BIN:-$DEFAULT_BRIDGE}"
if [ "$GATEWAY" = "1" ]; then
    TIMEOUT="${ZHUYE_E2E_TIMEOUT:-150}"
else
    TIMEOUT="${ZHUYE_E2E_TIMEOUT:-900}"
fi

AUTO_BUILD="${ZHUYE_E2E_AUTO_BUILD:-1}"

# ── 2.1 物料校验（源码身份与二进制摘要必须与清单一致）──────────────────────
# 缺失或过期的物料一律拒绝：校验只读清单，不重建产物。重建入口固定为
# `python3 tests/verification/desktop_build.py gateway`（构建并登记）。
VERIFY_MATERIAL="${ZHUYE_E2E_VERIFY_MATERIAL:-1}"
if [ "$VERIFY_MATERIAL" != "0" ] && [ -f "$ROOT/tests/verification/desktop_build.py" ]; then
    MATERIAL_DIR="${ZHUYE_DESKTOP_MANIFEST_DIR:-$ROOT/target/desktop-verification}"
    mkdir -p "$RESULT_DIR"
    MATERIAL_LOG="$RESULT_DIR/desktop-material-verify.log"
    if [ ! -f "$MATERIAL_DIR/gateway.json" ]; then
        if [ "$AUTO_BUILD" = "1" ] && require_cmd cargo && require_cmd python3; then
            echo "  未找到物料清单，构建并登记 desktop_ipc_bridge 与 zhuye-remote-host …"
            if ! python3 -B "$ROOT/tests/verification/desktop_build.py" gateway > "$MATERIAL_LOG" 2>&1; then
                tail -20 "$MATERIAL_LOG" | sed 's/^/         │ /'
                tcase "桌面物料构建与登记成功" false
                tfinish
                exit 1
            fi
        else
            tcase "桌面物料清单存在（$MATERIAL_DIR/gateway.json）" false
            echo "         │ 缺少物料清单且已禁用自动构建：请先执行 python3 -B tests/verification/desktop_build.py gateway 登记物料"
            tfinish
            exit 1
        fi
    fi
    if ! MATERIAL_JSON="$(PYTHONDONTWRITEBYTECODE=1 python3 -B "$ROOT/tests/verification/desktop_build.py" gateway --no-build 2>"$MATERIAL_LOG")"; then
        tcase "桌面物料校验通过（源码身份与二进制摘要一致）" false
        tfinish
        exit 1
    fi
    BRIDGE_BIN="$(printf '%s' "$MATERIAL_JSON" | PYTHONDONTWRITEBYTECODE=1 python3 -B -c 'import json,sys; print(json.load(sys.stdin).get("ZHUYE_DESKTOP_IPC_BIN",""))')"
    if [ ! -x "$BRIDGE_BIN" ]; then
        tcase "清单登记的桥接二进制可执行" false
        tfinish
        exit 1
    fi
fi

if [ ! -x "$BRIDGE_BIN" ]; then
    if [ "$AUTO_BUILD" = "1" ] && require_cmd cargo; then
        echo "  未找到 ${BRIDGE_BIN}，执行 cargo build --example desktop_ipc_bridge …"
        mkdir -p "$RESULT_DIR"
        BUILD_LOG="$RESULT_DIR/desktop-ipc-bridge-build.log"
        if ! cargo build --manifest-path "$ROOT/crates/desktop-host/Cargo.toml" --example desktop_ipc_bridge > "$BUILD_LOG" 2>&1; then
            tail -30 "$BUILD_LOG" | sed 's/^/         │ /'
            tcase "构建无头 IPC 桥接器 desktop_ipc_bridge" false
            tfinish
            exit 1
        fi
    else
        tcase "无头 IPC 桥接器存在且可执行($BRIDGE_BIN)" false
        tfinish
        exit 1
    fi
fi
[ -x "$BRIDGE_BIN" ] || { tcase "无头 IPC 桥接器可执行" false; tfinish; exit 1; }

# ── 3. 配置加载 ────────────────────────────────────────────────────────────
TOML="${ZHUYE_E2E_TOML:-}"
if [ "$GATEWAY" = "1" ] && [ -z "$TOML" ]; then
    TOML="$HERE/desktop_e2e.example.toml"
elif [ -z "$TOML" ]; then
    for candidate in \
        "$HERE/desktop_e2e.toml" \
        "$ROOT/../ZhuYe/tests/live/cli_e2e.toml" \
        "$ROOT/zhuye-agent/tests/live/cli_e2e.toml"
    do
        if [ -f "$candidate" ]; then
            TOML="$candidate"
            break
        fi
    done
fi

if [ -z "$TOML" ] || [ ! -f "$TOML" ]; then
    if [ "$GATEWAY" = "1" ]; then
        tcase "网关模式模板配置存在" false
        tfinish
        exit 1
    fi
    tskip "桌面无头全链路端到端" "找不到配置 desktop_e2e.toml / cli_e2e.toml（可用 ZHUYE_E2E_TOML 指定）"
    tfinish
    exit 0
fi

# ── 4. 场景清单读取与筛选 ──────────────────────────────────────────────────
SCENARIOS=$(python3 - "$HERE" <<'PYEOF'
import sys
sys.path.insert(0, sys.argv[1])
from desktop_e2e_scenarios import SCENARIOS
print(" ".join(SCENARIOS.keys()))
PYEOF
)
if [ -z "$SCENARIOS" ]; then
    tcase "桌面全链路场景注册表可读" false
    tfinish
    exit 1
fi

SELECTED=""
if [ -n "${ZHUYE_E2E_SCENARIOS:-}" ]; then
    SELECTED="$(printf '%s' "$ZHUYE_E2E_SCENARIOS" | tr ',' ' ')"
    if ! python3 - "$SCENARIOS" "$SELECTED" <<'PYEOF'
import sys
known, chosen = (s.split() for s in sys.argv[1:])
if not chosen or len(chosen) != len(set(chosen)) or set(chosen) - set(known):
    raise SystemExit('场景筛选为空、重复或包含未知名称')
PYEOF
    then
        tcase "场景筛选有效" false
        tfinish
        exit 1
    fi
fi

is_selected() {
    local target="$1"
    [ -z "$SELECTED" ] && return 0
    for item in $SELECTED; do
        [ "$item" = "$target" ] && return 0
    done
    return 1
}

if [ "$GATEWAY" = "1" ]; then
    echo "  模式: 离线网关（真实桌面 IPC + AgentThread + ScriptedGateway HTTP/SSE，零 token）"
else
    echo "  模式: 真模型（配置: ${TOML}）"
fi

# ── 5. 逐场景独立执行（隔离根放仓库 .test-results 下，避开系统 /tmp 放行）───
mkdir -p "$RESULT_DIR"
SUITE_WORK="$(mktemp -d "$RESULT_DIR/desktop-e2e-work.XXXXXXXX")" || exit 1
RUN_ID="${SUITE_WORK##*/}"
RECEIPTS="$RESULT_DIR/receipts-$RUN_ID"
mkdir "$RECEIPTS" || exit 1
export ZHUYE_E2E_RUN_ID="$RUN_ID"
# 种子口径:调度器 RUNNER_SEED → 场景 ZHUYE_E2E_SEED(默认 42),保证复跑可复现。
export ZHUYE_E2E_SEED="${ZHUYE_E2E_SEED:-${RUNNER_SEED:-42}}"
mkdir -p "$SUITE_WORK"
TIMING_LOG="$RESULT_DIR/desktop-e2e-timing.log"
: > "$TIMING_LOG"

# 场景墙钟耗时（秒，三位小数）。超时与崩溃也要落盘，便于对照卡点。
now_s() {
    python3 -c 'import time; print(f"{time.time():.6f}")'
}

record_elapsed() {
    local started="$1"
    local dest="$2"
    local ended
    ended="$(now_s)"
    python3 - "$started" "$ended" "$dest" <<'PY'
import sys
start, end, path = float(sys.argv[1]), float(sys.argv[2]), sys.argv[3]
open(path, "w", encoding="utf-8").write(f"{max(0.0, end - start):.3f}\n")
PY
}
KEEP="${ZHUYE_E2E_KEEP:-0}"
cleanup() {
    if [ "$KEEP" = "1" ] && [ "$GATEWAY" = "1" ]; then
        echo "  [keep] 临时目录保留: $SUITE_WORK"
    else
        rm -rf "$SUITE_WORK"
    fi
}
trap cleanup EXIT

JOBS="${ZHUYE_E2E_JOBS:-1}"
if ! [[ "$JOBS" =~ ^[1-9][0-9]*$ ]]; then
    echo "警告: ZHUYE_E2E_JOBS=$JOBS 无效，回退为 1" >&2
    JOBS=1
fi

run_scenario_worker() {
    local scenario="$1"
    local sc_dir="$SUITE_WORK/$scenario"
    local result="$sc_dir/result.json"
    local absorb_file="$sc_dir/absorb.tsv"
    local flag_file="$sc_dir/status.flag"
    mkdir -p "$sc_dir"

    local args=(--scenario "$scenario" --bin "$BRIDGE_BIN" --work "$sc_dir/ws-root"
                --toml "$TOML" --result "$result")
    [ "$GATEWAY" = "1" ] && args+=(--gateway)

    local rc=0
    local started
    started="$(now_s)"
    run_with_timeout "$TIMEOUT" python3 "$HERE/desktop_e2e_run.py" "${args[@]}" \
        </dev/null > "$sc_dir/run.out" 2> "$sc_dir/run.err" || rc=$?
    record_elapsed "$started" "$sc_dir/elapsed_s"

    if [ "$rc" = "124" ]; then
        echo "timeout" > "$flag_file"
        return 0
    fi
    if [ "$rc" != "0" ] && [ ! -s "$result" ]; then
        echo "crash" > "$flag_file"
        return 0
    fi

    # 回执门禁拒绝时保留具体原因（缺必需断言 / 批次或版本不符 / 状态与退出码不一致），
    # 供 collect_scenario_result 写入用例诊断，避免只报“结果 JSON 解析”。
    if ! python3 "$HERE/desktop_results.py" "$result" "$scenario" "$rc" "$RUN_ID" \
        "$RECEIPTS/$scenario.json" > "$absorb_file" 2> "$sc_dir/gate.err"; then
        echo "parse_fail" > "$flag_file"
        return 0
    fi

    if [ ! -s "$absorb_file" ]; then
        echo "empty" > "$flag_file"
        return 0
    fi
    echo "ok" > "$flag_file"
}

collect_scenario_result() {
    local scenario="$1"
    local sc_dir="$SUITE_WORK/$scenario"
    local flag_file="$sc_dir/status.flag"
    local status
    status="$(cat "$flag_file" 2>/dev/null || echo "missing")"

    local elapsed
    elapsed="$(cat "$sc_dir/elapsed_s" 2>/dev/null || echo "?")"
    echo
    echo "  ── 场景: $scenario ──"
    echo "  场景 $scenario 耗时 ${elapsed}s"
    printf '%s\t%s\t%s\n' "$scenario" "$status" "$elapsed" >> "$TIMING_LOG"
    case "$status" in
        timeout)
            tcase "$scenario · 场景执行未超时(${TIMEOUT}s)" bash -c \
                'printf "超时 %ss: 查 bridge-*.stderr.log 与 events-*.jsonl 定位卡点\n" "$1"; exit 1' _ "$TIMEOUT"
            tail -10 "$sc_dir/run.err" 2>/dev/null | sed 's/^/         │ /'
            ;;
        crash|missing)
            tcase "$scenario · 场景执行器正常产出结果" false
            tail -25 "$sc_dir/run.err" 2>/dev/null | sed 's/^/         │ /'
            ;;
        parse_fail)
            # 门禁拒绝原因写入用例名，.cases 文件与汇总都能直接看到根因。
            local gate_reason
            gate_reason="$(tail -1 "$sc_dir/gate.err" 2>/dev/null | sed 's/^[A-Za-z]*Error: //')"
            tcase "$scenario · 回执门禁拒绝: ${gate_reason:-结果 JSON 无法解析}" false
            ;;
        empty)
            tcase "$scenario · 至少产出一项检查" false
            ;;
        ok)
            suite_absorb "$sc_dir/absorb.tsv"
            ;;
        *) tcase "$scenario · 场景状态异常" false ;;
    esac
}

declare -a SCENARIO_PIDS=()
declare -a SELECTED_SCENARIOS=()

for scenario in $SCENARIOS; do
    if ! is_selected "$scenario"; then
        tskip "$scenario" "未被 ZHUYE_E2E_SCENARIOS 选中"
        continue
    fi
    SELECTED_SCENARIOS+=("$scenario")
    if [ "$JOBS" -eq 1 ]; then
        run_scenario_worker "$scenario"
        collect_scenario_result "$scenario"
    else
        run_scenario_worker "$scenario" &
        SCENARIO_PIDS+=("$!")
        if [ "${#SCENARIO_PIDS[@]}" -ge "$JOBS" ]; then
            wait "${SCENARIO_PIDS[0]}" 2>/dev/null || true
            SCENARIO_PIDS=("${SCENARIO_PIDS[@]:1}")
        fi
    fi
done

if [ "$JOBS" -gt 1 ]; then
    for pid in ${SCENARIO_PIDS[@]+"${SCENARIO_PIDS[@]}"}; do
        wait "$pid" 2>/dev/null || true
    done
    for scenario in ${SELECTED_SCENARIOS[@]+"${SELECTED_SCENARIOS[@]}"}; do
        collect_scenario_result "$scenario"
    done
fi

tfinish
