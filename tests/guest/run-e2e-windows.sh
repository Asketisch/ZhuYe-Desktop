#!/usr/bin/env bash
# 在 UTM Windows ARM64 来宾的 Git Bash 内运行离线 L5 窗口场景。
set -euo pipefail

workspace="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$workspace"
mkdir -p .test-results

export RESULT_DIR="$workspace/.test-results/guest-windows-l5"
rm -rf "$RESULT_DIR"
mkdir -p "$RESULT_DIR"

for scenario in "$@"; do
    export E2E_SCENARIOS="$*"
done
export E2E_REQUIRED=1 GATE_STRICT=1 E2E_SKIP_VISUAL=1
[ -n "${E2E_APP_BIN:-}" ] || export E2E_APP_BIN="$workspace/target/debug/zhuye-desktop.exe"

bash tests/run_all.sh e2e

