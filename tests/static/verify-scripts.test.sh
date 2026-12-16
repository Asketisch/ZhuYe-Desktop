#!/usr/bin/env bash
# 验证本地全链路顺序测试脚本 (verify_all.sh) 与工作台入口的语法及守卫契约。
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

BASH_BIN="/bin/bash"
[ -x "$BASH_BIN" ] || BASH_BIN="bash"

"$BASH_BIN" -n \
  scripts/verify_all.sh \
  scripts/docker_ci.sh \
  scripts/workflow.sh \
  scripts/release_preflight.sh

python3 -m py_compile tests/test_verify_scripts.py
python3 -m unittest -v tests.test_verify_scripts
echo "PASS: verify_all scripts syntax & guard tests verified"
