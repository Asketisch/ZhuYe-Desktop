#!/usr/bin/env bash
# tests/frontend/run.sh —— 纯 Rust GPUI 前端行为层(发布门禁 L2)。
#
# 这一层跑纯 Rust GPUI 前端的编译校验与无头行为测试:
#   1. `cargo check -p gpui --all-targets` —— 视图/状态/控件全目标编译零错误;
#   2. `cargo test -p gpui --features test-support --all-targets` —— GPUI 状态归约、
#      52+ 协议回放与幂等、6 路由切换矩阵、i18n 与帧预算测试。
#
# 退出码 0 = 全部通过。缺 cargo 时整层 SKIP。

set -u

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "$HERE/../lib.sh"

cd "$ROOT"

suite_begin "frontend"

run_isolated_frontend_cargo() (
    export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
    export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
    mkdir -p "$ROOT/.test-results/frontend-homes" || return 1
    make_isolated_env "$ROOT/.test-results/frontend-homes" || return 1
    trap cleanup_isolated_env EXIT
    mkdir -p "$ISO_CWD/tmp" || return 1
    export TMPDIR="$ISO_CWD/tmp"
    cargo "$@"
)

if ! require_cmd cargo; then
    tskip "frontend" "未安装 cargo,GPUI 前端层跳过"
    tfinish
    exit 0
fi

# ── 1. 编译与借用检查（上游已跑 workspace check 时可设 FRONTEND_SKIP_CHECK=1 跳过）──
if [ "${FRONTEND_SKIP_CHECK:-0}" != "1" ]; then
    tcase_log "cargo check -p gpui --all-targets" \
        "$RESULT_DIR/frontend-check.log" \
        cargo check --manifest-path "$ROOT/Cargo.toml" -p gpui --all-targets
fi

# ── 2. GPUI 无头 UI 行为、协议归约与性能预算测试 ──────────────────────────
tcase_log "cargo test -p gpui --features test-support --all-targets" \
    "$RESULT_DIR/frontend-test.log" \
    run_isolated_frontend_cargo test --manifest-path "$ROOT/Cargo.toml" -p gpui --features test-support --all-targets --no-fail-fast

if [ "$FAIL_COUNT" -eq 0 ] && [ -f "$RESULT_DIR/frontend-test.log" ]; then
    gpui_count=$(grep -c '^test .* \.\.\. ok$' "$RESULT_DIR/frontend-test.log" 2>/dev/null || true)
    gpui_count=${gpui_count:-0}
    echo "  ↳ GPUI 前端规模: ${gpui_count} 个通过用例"
fi

tfinish
