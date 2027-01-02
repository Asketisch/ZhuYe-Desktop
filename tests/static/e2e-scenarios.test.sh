#!/usr/bin/env bash
# 校验场景选择、跳过、异常退出和结果缺失的门禁口径。
set -u
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
source "$ROOT/tests/lib.sh"
source "$ROOT/tests/e2e/scenario-runner.sh"
unset E2E_SCENARIOS E2E_SCENARIO E2E_SCENARIO_TIMEOUT CASE_MODE E2E_LIVE_MODE E2E_LIVE_CONFIG ZHUYE_LIVE E2E_SKIP_WINDOW E2E_ISOLATED_GUI E2E_KEEP
mkdir -p "$ROOT/target" || exit 1
TMP="$(mktemp -d "$ROOT/target/e2e-scenarios.XXXXXX")" || exit 1
export TMPDIR="$TMP" PYTHONDONTWRITEBYTECODE=1
trap 'rm -rf "$TMP"' EXIT
HERE="$TMP"
RESULT_DIR="$TMP/results"
mkdir -p "$RESULT_DIR"
printf 'chat\napproval\n' > "$HERE/scenario-names.txt"
execute_window_scenario() {
    local name="$1" dir="$2"
    local raw="$dir/e2e-window-cases.raw"
    if [ "${PLATFORM:-}" = Darwin ]; then raw="$dir/e2e-macos-scenarios.raw"; fi
    case "${CASE_MODE:-pass}" in
        pass) printf 'PASS\t窗口场景: %s\n' "$name" > "$raw" ;;
        skip) printf 'SKIP\t窗口场景: %s\t未执行\n' "$name" > "$raw" ;;
        failure) printf 'FAIL\t窗口场景: %s\n' "$name" > "$raw"; return 1 ;;
        missing) return 124 ;;
        teardown) printf 'PASS\t窗口场景: %s\n' "$name" > "$raw"; return 1 ;;
        wrong) printf 'PASS\t窗口场景: wrong\n' > "$raw" ;;
    esac
}
fail() { echo "FAIL: $*" >&2; exit 1; }
suite_begin pass
E2E_SCENARIOS=chat run_window_scenarios || fail '选择场景应可运行'
[ "$PASS_COUNT" -eq 1 ] && [ "$SKIP_COUNT" -eq 1 ] && [ "$FAIL_COUNT" -eq 0 ] || fail '未选场景应记录跳过'
suite_begin macos
PLATFORM=Darwin E2E_SCENARIOS=chat run_window_scenarios || fail 'macOS 场景应可运行'
[ "$PASS_COUNT" -eq 1 ] && [ "$SKIP_COUNT" -eq 1 ] || fail 'macOS 应折叠平台结果'
suite_begin skip
CASE_MODE=skip E2E_SCENARIOS=chat run_window_scenarios || fail '跳过应有记录'
[ "$SKIP_COUNT" -eq 2 ] && [ "$FAIL_COUNT" -eq 0 ] || fail '执行器跳过不能记为通过或失败'
suite_begin failure
CASE_MODE=failure E2E_SCENARIOS=chat run_window_scenarios || fail '失败应由结果计数'
[ "$FAIL_COUNT" -eq 1 ] || fail '场景失败应计数'
for mode in missing wrong teardown; do
    suite_begin "$mode"
    CASE_MODE="$mode" E2E_SCENARIOS=chat run_window_scenarios || fail '应记录无效结果'
    [ "$FAIL_COUNT" -gt 0 ] && [ "$PASS_COUNT" -eq 0 ] || fail "$mode 不得通过"
done
suite_begin unknown
if E2E_SCENARIOS=unknown run_window_scenarios; then fail '未知场景必须拒绝'; fi
[ "$FAIL_COUNT" -eq 1 ] || fail '未知场景必须写入失败'
suite_begin invalid
if E2E_SCENARIO_TIMEOUT=0 run_window_scenarios; then fail '非法超时必须拒绝'; fi
[ "$FAIL_COUNT" -eq 1 ] || fail '非法超时必须写入失败'
# 构造可以存活的空应用。旧入口在 Linux 会给任意单场景写 PASS。
mkdir -p "$TMP/bin" || exit 1
printf '#!/bin/sh\necho Linux\n' > "$TMP/bin/uname"
printf '#!/bin/sh\nexec "$@"\n' > "$TMP/bin/setsid"
printf '#!/bin/sh\nshift\nexec "$@"\n' > "$TMP/bin/xvfb-run"
printf '#!/bin/sh\nexec sleep 10\n' > "$TMP/bin/empty-app"
chmod +x "$TMP/bin/"* || exit 1
if PATH="$TMP/bin:$PATH" E2E_KEEP=1 E2E_APP_BIN="$TMP/bin/empty-app" E2E_SCENARIO=window-chat RESULT_DIR="$TMP/direct" \
    bash "$ROOT/tests/e2e/run.sh" > "$TMP/direct.log" 2>&1; then
    fail '仅存活的应用不得通过发送与追问场景'
fi
grep -q $'^FAIL\t窗口场景: window-chat\t' "$TMP/direct/e2e.cases" || { cat "$TMP/direct.log" >&2; fail '不支持的交互必须明确失败'; }

# 用真实场景目录核对默认门禁与单独选择的交互，模拟只回报启动成功、跳过的执行器。
HERE="$ROOT/tests/e2e"
suite_begin default-launch
run_window_scenarios || fail '默认启动不可缺失'
[ "$PASS_COUNT" -eq 1 ] && [ "$SKIP_COUNT" -eq 0 ] && [ "$FAIL_COUNT" -eq 0 ] &&
    grep -qx $'PASS\t窗口场景: window-launch' "$RESULT_DIR/default-launch.cases" || fail '交互不得计入严格启动'
for scenario in window-chat window-stop-resend window-approval window-session; do
    for mode in pass skip; do
        suite_begin "unsupported-$scenario-$mode"
        CASE_MODE="$mode" E2E_SCENARIOS="$scenario" run_window_scenarios || fail "交互场景未注册 $scenario"
        [ "$FAIL_COUNT" -eq 1 ] && [ "$PASS_COUNT" -eq 0 ] &&
            grep -q "^FAIL.*窗口场景: $scenario" "$RESULT_DIR/$SUITE_NAME.cases" || fail "无交互证据不得通过 $scenario/$mode"
    done
done
# 原生交互驱动尚未实现：显式点名的交互场景必须明确失败，而不是回退到仅启动逻辑或凭空通过。
for scenario in window-chat window-stop-resend window-approval window-session; do
    suite_begin "unimplemented-$scenario"
    E2E_SCENARIOS="$scenario" run_window_scenarios || fail "未实现的交互场景应可运行 $scenario"
    [ "$FAIL_COUNT" -eq 1 ] && [ "$PASS_COUNT" -eq 0 ] || fail "未实现的交互场景必须计为失败 $scenario"
    # 失败原因经 tcase 的缩进诊断输出落在本自测日志里；.cases 的 FAIL 行只含场景名。
    diag="$(grep -c "原生交互驱动未实现" "$RESULT_DIR/$SUITE_NAME.cases" "$RESULT_DIR/e2e-scenarios/$scenario"/*.raw 2>/dev/null | awk -F: "{s+=\$2} END{print s+0}")"
    [ "$diag" -ge 1 ] || fail "未实现交互缺少明确失败原因 $scenario"
done
echo 'e2e-scenarios.test.sh: ok'
