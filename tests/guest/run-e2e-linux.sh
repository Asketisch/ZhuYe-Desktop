#!/usr/bin/env bash
# 在 UTM Linux 来宾内运行离线 L5 窗口场景。可指定场景与预构建二进制。
set -euo pipefail

workspace="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$workspace"
mkdir -p .test-results

export RESULT_DIR="$workspace/.test-results/guest-linux-l5"
rm -rf "$RESULT_DIR"
mkdir -p "$RESULT_DIR"

args=()
for scenario in "$@"; do
    args+=(--scenario "$scenario")
done
if [ "${#args[@]}" -gt 0 ]; then
    export E2E_SCENARIOS="${*}"
fi
export E2E_REQUIRED=1 GATE_STRICT=1 E2E_SKIP_VISUAL=1
# E2E_PREBUILT=1:被测二进制为 release 构建(前端内嵌),跳过 Vite dev
# server —— UTM 来宾免装 node/pnpm。默认二进制也指 release 产物。
export E2E_PREBUILT="${E2E_PREBUILT:-1}"
[ -n "${E2E_APP_BIN:-}" ] || export E2E_APP_BIN="$workspace/target/release/zhuye-desktop"

bash tests/run_all.sh e2e

