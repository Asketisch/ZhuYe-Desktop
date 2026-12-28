#!/usr/bin/env bash
# 在隔离夹具中验证 backend、e2e、live runner 的依赖和结果传递。
set -u
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
fail() { echo "FAIL: $*" >&2; exit 1; }

export GATE_STRICT=0
export E2E_REQUIRED=0
FIXTURE="$TMP/repo"
mkdir -p "$FIXTURE/tests" "$FIXTURE/crates/desktop-host/tests" "$TMP/bin"
cp "$ROOT/crates/desktop-host/tests/perf_budgets.rs" "$FIXTURE/crates/desktop-host/tests/"
cp "$ROOT/tests/run_all.sh" "$ROOT/tests/lib.sh" "$FIXTURE/tests/"
cp -R "$ROOT/tests/backend" "$ROOT/tests/e2e" "$ROOT/tests/live" "$FIXTURE/tests/"

cat > "$TMP/bin/cargo" <<'CARGO'
#!/usr/bin/env bash
case "$1" in
    test|llvm-cov)
        [ -n "${CARGO_TEST_MARKER:-}" ] && touch "$CARGO_TEST_MARKER"
        [ "$HOME" != "$OUTSIDE_HOME" ] && [ -f "$HOME/.zhuye/config.toml" ] &&
            [ -z "${ZHUYE_HOME+x}" ] && [ -z "${ZHUYE_HUMAN_INPUT_DIR+x}" ] &&
            [ -z "${ZHUYE_ROLLOUT_BASE+x}" ] && [ -z "${ZHUYE_QUOTA_STATE+x}" ] &&
            [ -n "${CARGO_HOME:-}" ] &&
            [ -n "${RUSTUP_HOME:-}" ] && [ "${INSTA_WORKSPACE_ROOT:-}" = "$FIXTURE" ] &&
            [ "${INSTA_UPDATE:-}" = no ] &&
            [ "${npm_config_offline:-}" = true ] &&
            [ "${npm_config_cache:-}" = "$HOME/.npm" ] &&
            [ "${npm_config_registry:-}" = "http://127.0.0.1:9/" ] &&
            [ "$TMPDIR" -ef "$PWD/tmp" ] &&
            grep -qx 'offline=true' "$HOME/.npmrc" &&
            grep -qx 'registry=http://127.0.0.1:9/' "$HOME/.npmrc" &&
            [ "$(git config --global --get init.defaultBranch)" = master ] || exit 9
        if [ "${FAKE_UNAME:-}" = Darwin ]; then
            case "$HOME" in "$FIXTURE"/.test-results/backend-homes/*) ;; *) exit 10 ;; esac
        fi
        if [ "$1" = test ]; then
            case " $* " in
                *' --all-targets '*)
                    printf ' Running unittests src/lib.rs (/tmp/zhuye_plugin_api-abcd)\n'
                    printf 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n'
                    printf ' Running unittests src/lib.rs (/tmp/zhuye_remote_ipc-abcd)\n'
                    printf 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n'
                    printf ' Running unittests src/lib.rs (/tmp/zhuye_remote_host-abcd)\n'
                    printf 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n'
                    printf ' Running unittests src/lib.rs (/tmp/zhuye_browser_ipc-abcd)\n'
                    printf 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n'
                    printf 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n'
                    printf ' Running unittests src/lib.rs (/tmp/zhuye_browser_host-abcd)\n'
                    printf 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n'
                    printf ' Running unittests src/lib.rs (/tmp/zhuye_desktop_host-abcd)\n'
                    printf 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n'
                    printf ' Running unittests src/lib.rs (/tmp/zhuye_gpui-abcd)\n'
                    printf 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n'
                    if [ "${FAKE_MISSING_TARGET:-0}" != 1 ]; then
                        printf ' Running tests/perf_budgets.rs (/tmp/perf_budgets-abcd)\n'
                        printf 'test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n'
                    fi
                    case "${FAKE_IGNORED:-0}" in
                        1)
                            printf ' Running unittests src/lib.rs (/tmp/zhuye_desktop_host-abcd)\n'
                            printf 'test browser_backend::page::tests::chrome_streams_frames_after_navigation ... ignored, optional\n'
                            printf 'test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out\n'
                            printf ' Running tests/perf_budgets.rs (/tmp/perf_budgets-abcd)\n'
                            printf 'test model_regression ... ignored, known regression\n'
                            printf 'test result: ok. 1 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out\n'
                            ;;
                        collision)
                            printf ' Running unittests src/lib.rs (/tmp/other-abcd)\n'
                            printf 'test browser_backend::page::tests::chrome_streams_frames_after_navigation ... ignored, unrelated\n'
                            printf 'test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out\n'
                            ;;
                        missing)
                            printf 'test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out\n'
                            ;;
                    esac
                    ;;
            esac
        fi
        ;;
esac
exit 0
CARGO
chmod +x "$TMP/bin/cargo"
cat > "$TMP/bin/uname" <<'UNAME'
#!/usr/bin/env bash
if [ "${FAKE_UNAME:-}" = Darwin ]; then printf 'Darwin\n'; else exec /usr/bin/uname "$@"; fi
UNAME
chmod +x "$TMP/bin/uname"
cat > "$TMP/bin/mktemp" <<'MKTEMP'
#!/usr/bin/env bash
case "${FAKE_MKTEMP_FAIL:-}:$*" in
    home:*zhuye-desktop-test-home*) exit 1 ;;
    cwd:*zhuye-desktop-test-cwd*) exit 1 ;;
esac
exec /usr/bin/mktemp "$@"
MKTEMP
chmod +x "$TMP/bin/mktemp"

# 为纯 E2E 缺依赖测试保留基础系统命令（故意不含 cargo / xvfb-run / swift）。
(
    source "$ROOT/tests/lib.sh"
    copy_posix_tools_bin "$TMP/e2e-empty-bin" \
        bash env mkdir rmdir rm cp mv cat grep sed awk wc tr head tail find uname sleep mktemp ps kill python3 dirname basename date git chmod sort cut touch seq
) || fail "准备隔离 PATH 工具目录失败"

export PATH="$TMP/bin:/usr/bin:/bin:/usr/sbin:/sbin"
export RESULT_DIR="$TMP/results"
export OUTSIDE_HOME="$HOME"
export ZHUYE_HOME="$TMP/outside-data"
export ZHUYE_HUMAN_INPUT_DIR="$TMP/outside-input"
export ZHUYE_ROLLOUT_BASE="$TMP/outside-rollouts"
export ZHUYE_QUOTA_STATE="$TMP/outside-quota"
export FIXTURE

GATE_STRICT=1 bash "$FIXTURE/tests/run_all.sh" backend > "$TMP/backend.log" 2>&1 || { cat "$TMP/backend.log"; fail "可选覆盖率工具缺失不应使严格门禁失败"; }
grep -q $'^INFO\tcargo llvm-cov' "$RESULT_DIR/backend.cases" || fail "应记录未生成可选覆盖率报告"

FAKE_IGNORED=1 bash "$FIXTURE/tests/run_all.sh" backend > "$TMP/backend.log" 2>&1 || fail "普通模式应记录被忽略的测试"
grep -q $'^SKIP\tRust 忽略的测试(model_regression)' "$RESULT_DIR/backend.cases" || fail "已忽略的回归测试必须记录为跳过"
grep -q $'^INFO\t可选外网演练(browser_backend::page::tests::chrome_streams_frames_after_navigation)' "$RESULT_DIR/backend.cases" || fail "可选桌面浏览器探针必须标明"

if FAKE_IGNORED=1 GATE_STRICT=1 bash "$FIXTURE/tests/run_all.sh" backend > "$TMP/backend.log" 2>&1; then fail "严格模式不得放过被忽略的回归测试"; fi
grep -q '❌ 严格门禁未通过' "$RESULT_DIR/release-review.md" || fail "部分通过但含跳过的套件在严格模式报告中不能显示通过"

FAKE_IGNORED=collision bash "$FIXTURE/tests/run_all.sh" backend > "$TMP/backend.log" 2>&1 || fail "同名测试在普通模式应记录跳过"
grep -q $'^SKIP\tRust 忽略的测试(browser_backend::page::tests::chrome_streams_frames_after_navigation)' "$RESULT_DIR/backend.cases" || fail "其他二进制的同名测试不能当作可选入口"

if FAKE_IGNORED=missing bash "$FIXTURE/tests/run_all.sh" backend > "$TMP/backend.log" 2>&1; then fail "忽略项明细与汇总不一致必须失败"; fi

printf 'invalid awk syntax }\n' > "$FIXTURE/tests/backend/ignored.awk"
if bash "$FIXTURE/tests/run_all.sh" backend > "$TMP/backend.log" 2>&1; then fail "忽略项解析器异常时必须失败"; fi
grep -q $'^FAIL\tRust 测试忽略项解析器运行' "$RESULT_DIR/backend.cases" || fail "解析器异常必须写入结果"
[ -s "$RESULT_DIR/backend-ignored.log" ] || fail "解析器异常日志必须保留"
cp "$ROOT/tests/backend/ignored.awk" "$FIXTURE/tests/backend/ignored.awk"

if FAKE_MISSING_TARGET=1 bash "$FIXTURE/tests/run_all.sh" backend > "$TMP/backend.log" 2>&1; then fail "未发现的集成测试目标必须失败"; fi
grep -q $'^FAIL\t桌面集成测试目标全部运行' "$RESULT_DIR/backend.cases" || fail "缺失集成测试目标必须写入结果"

FAKE_UNAME=Darwin BACKEND_COVERAGE=0 bash "$FIXTURE/tests/run_all.sh" backend > "$TMP/backend.log" 2>&1 || { cat "$TMP/backend.log"; fail "macOS 隔离环境或可选覆盖率开关异常"; }
grep -q $'^INFO\tcargo llvm-cov.*BACKEND_COVERAGE=0' "$RESULT_DIR/backend.cases" || fail "应记录显式关闭覆盖率报告"

for failure in home cwd; do
    if FAKE_MKTEMP_FAIL="$failure" CARGO_TEST_MARKER="$TMP/unisolated-cargo" BACKEND_COVERAGE=0 \
        bash "$FIXTURE/tests/run_all.sh" backend > "$TMP/backend.log" 2>&1; then
        fail "隔离 $failure 创建失败时必须拒绝运行后端测试"
    fi
    [ ! -e "$TMP/unisolated-cargo" ] || fail "隔离失败后仍执行了 cargo test"
done

printf 'stale\n' > "$RESULT_DIR/e2e-window.log"
printf 'stale\n' > "$RESULT_DIR/e2e-window.png"
if PATH="$TMP/e2e-empty-bin" E2E_REQUIRED=1 bash "$FIXTURE/tests/run_all.sh" e2e > "$TMP/e2e.log" 2>&1; then fail "强制 E2E 缺依赖时必须失败"; fi
[ ! -e "$RESULT_DIR/e2e-window.log" ] && [ ! -e "$RESULT_DIR/e2e-window.png" ] || fail "依赖缺失时不得保留旧窗口日志或截图"

RESULT_DIR="$TMP/live-results" bash "$FIXTURE/tests/run_all.sh" live > "$TMP/live-skip.log" 2>&1 || fail "未设 ZHUYE_LIVE=1 时 live 层必须安全跳过"
grep -q '^status=skip$' "$TMP/live-results/live.status" || fail "默认 live status 应为 skip"

echo "runner-contract.test.sh self-test: ok"
