#!/usr/bin/env bash
# 缺依赖时，入口必须生成可信的跳过报告；严格门禁要求非零退出。
set -u

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "$HERE/../lib.sh"

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/tests/e2e" || exit 1
cp "$ROOT/tests/lib.sh" "$ROOT/tests/run_all.sh" "$TMP/tests" || exit 1
cp "$ROOT/tests/e2e/run.sh" "$ROOT/tests/e2e/scenario-runner.sh" \
    "$ROOT/tests/e2e/window-env.sh" "$ROOT/tests/e2e/windows-env.sh" \
    "$TMP/tests/e2e" || exit 1
printf '%s\n' chat > "$TMP/tests/e2e/scenario-names.txt"

check_gate_status() {
    local strict="$1" required="$2" outcome="$3" expected_rc="$4"
    local result="$TMP/result-$strict-$required" rc=0
    RESULT_DIR="$result" GATE_STRICT="$strict" E2E_REQUIRED="$required" \
        bash "$TMP/tests/run_all.sh" e2e > "$TMP/stdout.log" 2>&1 || rc=$?
    if [ "$rc" != "$expected_rc" ] ||
       ! grep -Fxq "status=$outcome" "$result/e2e.status" ||
       ! grep -q $'^\(SKIP\|FAIL\)\t窗口场景: chat\t缺少 .*node_modules' "$result/e2e.cases" ||
       [ ! -s "$result/release-review.md" ] ||
       [ -e "$result/.release-gate.lock" ]; then
        cat "$TMP/stdout.log" >&2
        return 1
    fi
}

RESULT_DIR="$TMP/self-test"
suite_begin "e2e-deps"
tcase "L5 缺依赖时默认跳过" check_gate_status 0 0 skip 0
tcase "L5 缺依赖时严格门禁拒绝跳过" check_gate_status 1 0 skip 1
tcase "L5 缺依赖时强制依赖模式记录失败" check_gate_status 0 1 fail 1

check_prebuilt() {
    local path="$1" expected="$2" rc=0 result="$TMP/prebuilt"
    RESULT_DIR="$result" E2E_SCENARIO=chat E2E_APP_BIN="$path" E2E_REQUIRED=0 \
        bash "$TMP/tests/e2e/run.sh" > "$TMP/prebuilt.log" 2>&1 || rc=$?
    if [ "$expected" = valid ]; then
        [ "$rc" -eq 0 ] && grep -q $'^SKIP\t窗口场景: chat\t缺少 .*node_modules' "$result/e2e.cases"
    else
        [ "$rc" -ne 0 ] && grep -q $'^FAIL\t窗口场景: chat\tE2E_APP_BIN' "$result/e2e.cases"
    fi
}
cp "$BASH" "$TMP/测试 产物.exe" || exit 1
tcase "预构建窗口二进制支持带空格的绝对路径" check_prebuilt "$TMP/测试 产物.exe" valid
tcase "预构建窗口二进制拒绝相对路径" check_prebuilt tests/e2e/run.sh invalid
tcase "预构建窗口二进制拒绝目录" check_prebuilt "$TMP" invalid
tcase "预构建窗口二进制拒绝缺失文件" check_prebuilt "$TMP/missing" invalid
tfinish
