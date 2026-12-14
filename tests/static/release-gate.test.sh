#!/usr/bin/env bash
# 验证两段式发布门禁、pre-push tag 守卫与 release.yml 演练资产校验契约。
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

bash -n \
  scripts/create_tag.sh \
  scripts/release_preflight.sh \
  scripts/git_pre_push_tag_gate.sh

python3 -m py_compile \
  scripts/check_release_ready.py \
  tests/test_release_gate.py

ZHUYE_IN_RELEASE_GATE_TEST=1 python3 -m unittest -v tests.test_release_gate
echo "PASS: two-stage release gate & pre-push tag guard verified"
