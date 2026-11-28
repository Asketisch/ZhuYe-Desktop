#!/usr/bin/env bash
# 验证窗口结果折叠不会把跳过或缺失结果当成通过。
set -eu
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
source "$ROOT/tests/lib.sh"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
cat > "$TMP/report.json" <<'JSON'
{"numTotalTests":3,"testResults":[{"assertionResults":[{"fullName":"执行","status":"passed"},{"fullName":"失败","status":"failed"},{"fullName":"跳过","status":"skipped"}]}]}
JSON
node "$ROOT/tests/e2e/fold-window-results.mjs" "$TMP/report.json" > "$TMP/cases"
grep -q $'^PASS\t窗口场景: 执行' "$TMP/cases"
grep -q $'^FAIL\t窗口场景: 失败' "$TMP/cases"
grep -q $'^SKIP\t窗口场景: 跳过' "$TMP/cases"
printf '{"numTotalTests":1,"testResults":[]}' > "$TMP/report.json"
if node "$ROOT/tests/e2e/fold-window-results.mjs" "$TMP/report.json" >/dev/null 2>&1; then
    echo '空结果不能通过' >&2
    exit 1
fi
printf 'e2e-window-results.test.sh: ok\n'
