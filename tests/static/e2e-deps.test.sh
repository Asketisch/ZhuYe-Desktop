#!/usr/bin/env bash
# 缺依赖时，入口必须生成可信的跳过报告；严格门禁要求非零退出。
set -u

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "$HERE/../lib.sh"

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/tests/e2e" "$TMP/bin" || exit 1
cp "$ROOT/tests/lib.sh" "$ROOT/tests/run_all.sh" "$TMP/tests" || exit 1
cp "$ROOT/tests/e2e/run.sh" "$ROOT/tests/e2e/scenario-runner.sh" \
    "$ROOT/tests/e2e/window-env.sh" "$ROOT/tests/e2e/windows-env.sh" \
    "$TMP/tests/e2e" || exit 1
printf '%s\n' window-launch > "$TMP/tests/e2e/scenario-names.txt"

# 为隔离 PATH 提供最小基础命令，故意不放 cargo/swift/xvfb-run 触发缺失分支。
copy_posix_tools_bin "$TMP/bin" \
    bash env mkdir rmdir rm cp mv cat grep sed awk wc tr head tail find uname sleep mktemp ps kill python3 dirname basename date git chmod sort cut touch seq || exit 1

check_gate_status() {
    local strict="$1" required="$2" outcome="$3" expected_rc="$4"
    local result="$TMP/result-$strict-$required" rc=0
    BASH_ENV="" PATH="$TMP/bin" RESULT_DIR="$result" GATE_STRICT="$strict" E2E_REQUIRED="$required" \
        bash "$TMP/tests/run_all.sh" e2e > "$TMP/stdout.log" 2>&1 || rc=$?
    if [ "$rc" != "$expected_rc" ] ||
       ! grep -Fxq "status=$outcome" "$result/e2e.status" ||
       ! grep -Eq '^(SKIP|FAIL)'$'\t''窗口场景: window-launch'$'\t''缺少 ' "$result/e2e.cases" ||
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
    BASH_ENV="" PATH="$TMP/bin" RESULT_DIR="$result" E2E_SCENARIO=window-launch E2E_APP_BIN="$path" E2E_REQUIRED=0 \
        bash "$TMP/tests/e2e/run.sh" > "$TMP/prebuilt.log" 2>&1 || rc=$?
    if [ "$expected" = valid ]; then
        [ "$rc" -eq 0 ] && grep -q $'^SKIP\t窗口场景: window-launch\t缺少 ' "$result/e2e.cases"
    else
        [ "$rc" -ne 0 ] && grep -q $'^FAIL\t窗口场景: window-launch\tE2E_APP_BIN' "$result/e2e.cases"
    fi
}
cp "$BASH" "$TMP/测试 产物.exe" || exit 1
tcase "预构建窗口二进制支持带空格的绝对路径" check_prebuilt "$TMP/测试 产物.exe" valid
tcase "预构建窗口二进制拒绝相对路径" check_prebuilt tests/e2e/run.sh invalid
tcase "预构建窗口二进制拒绝目录" check_prebuilt "$TMP" invalid
tcase "预构建窗口二进制拒绝缺失文件" check_prebuilt "$TMP/missing" invalid

check_windows_mock_startup() {
    local mode="$1"
    local wbin="$TMP/win-bin-$mode"
    local result="$TMP/win-result-$mode"
    copy_posix_tools_bin "$wbin" \
        bash env mkdir rmdir rm cp mv cat grep sed awk wc tr head tail find sleep mktemp ps kill dirname basename date git chmod sort cut touch seq || return 1
    cat > "$wbin/uname" <<'SH'
#!/usr/bin/env bash
printf 'MINGW64_NT-10.0\n'
SH
    cat > "$wbin/cygpath" <<'SH'
#!/usr/bin/env bash
if [ "$1" = '-am' ]; then
    printf 'W:%s\n' "$2"
    exit 0
fi
exit 1
SH
    cat > "$wbin/taskkill.exe" <<'SH'
#!/usr/bin/env bash
exit 1
SH
    cat > "$wbin/python3" <<SH
#!/usr/bin/env bash
if [ "\$1" != '-u' ]; then
    echo "missing -u flag" >&2
    exit 2
fi
case "\$2:\$3" in
    W:*:W:*) ;;
    *) echo "missing cygpath -am conversion: \$2 \$3" >&2; exit 3 ;;
esac
port_path="\${3#W:}"
if [ "$mode" = fail ]; then
    echo "mock startup boom" >&2
    exit 1
fi
sleep 0.4
printf '45678\n' > "\$port_path"
sleep 10
SH
    cat > "$TMP/fake-win-app.exe" <<'SH'
#!/usr/bin/env bash
sleep 10
SH
    printf '# mock\n' > "$TMP/tests/e2e/mock_provider.py"
    chmod +x "$wbin/uname" "$wbin/cygpath" "$wbin/taskkill.exe" "$wbin/python3" "$TMP/fake-win-app.exe"

    local rc=0
    BASH_ENV="" PATH="$wbin" RESULT_DIR="$result" E2E_SCENARIO=window-launch E2E_APP_BIN="$TMP/fake-win-app.exe" E2E_REQUIRED=1 \
        bash "$TMP/tests/e2e/run.sh" > "$TMP/win-$mode.log" 2>&1 || rc=$?
    if [ "$mode" = ok ]; then
        [ "$rc" -eq 0 ] && grep -qx $'PASS\t窗口场景: window-launch' "$result/e2e-window-cases.raw"
    else
        [ "$rc" -ne 0 ] && grep -q 'mock startup boom' "$TMP/win-$mode.log"
    fi
}
tcase "Windows mock 替身使用无缓冲与 cygpath 转换并等待就绪" check_windows_mock_startup ok
tcase "Windows mock 替身异常退出时回显诊断日志" check_windows_mock_startup fail
tfinish
