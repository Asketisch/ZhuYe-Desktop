#!/usr/bin/env bash
# 校验场景选择、跳过、异常退出和结果缺失的门禁口径。
set -u
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
source "$ROOT/tests/lib.sh"
source "$ROOT/tests/e2e/scenario-runner.sh"
unset E2E_SCENARIOS E2E_SCENARIO_TIMEOUT CASE_MODE
TMP="$(mktemp -d)"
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
echo 'e2e-scenarios.test.sh: ok'
