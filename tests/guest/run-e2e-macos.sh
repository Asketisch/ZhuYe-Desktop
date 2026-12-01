#!/usr/bin/env bash
# 在 Tart macOS 来宾内运行离线 L5 窗口场景。需要系统辅助功能授权。
set -euo pipefail

workspace="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$workspace"
mkdir -p .test-results

export RESULT_DIR="$workspace/.test-results/guest-macos-l5"
rm -rf "$RESULT_DIR"
mkdir -p "$RESULT_DIR"

for scenario in "$@"; do
    export E2E_SCENARIOS="$*"
done
export E2E_REQUIRED=1 GATE_STRICT=1 E2E_SKIP_VISUAL=1
# E2E_PREBUILT=1:被测二进制为纯 Rust GPUI release 构建。
export E2E_PREBUILT="${E2E_PREBUILT:-1}"
[ -n "${E2E_APP_BIN:-}" ] || export E2E_APP_BIN="$workspace/target/release/bundle/macos/ZhuYe.app/Contents/MacOS/zhuye-desktop"

bash tests/run_all.sh e2e

