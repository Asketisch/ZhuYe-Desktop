#!/usr/bin/env bash
# 隔离 HOME 后必须调用已安装的 Vitest，不能触发包管理器联网安装。
set -u
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
source "$ROOT/tests/lib.sh"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/bin" "$TMP/out" "$TMP/work"
cat > "$TMP/bin/node" <<'NODE'
#!/bin/sh
printf '%s\n' "$@" > "$E2E_TEST_ARGS"
NODE
cat > "$TMP/bin/pnpm" <<'PNPM'
#!/bin/sh
echo '不应调用 pnpm' >&2
exit 9
PNPM
cat > "$TMP/bin/xvfb-run" <<'XVFB'
#!/bin/sh
shift
exec "$@"
XVFB
chmod +x "$TMP/bin/node" "$TMP/bin/pnpm" "$TMP/bin/xvfb-run"
PATH="$TMP/bin:$PATH" E2E_SCENARIO=chat E2E_TEST_ARGS="$TMP/args" \
    bash "$ROOT/tests/e2e/window-client.sh" /fake/app "$TMP/out" "$TMP/work" || exit 1
grep -q '/node_modules/vitest/vitest.mjs' "$TMP/args" || exit 1
grep -q 'tests/e2e/window.scenario.test.ts' "$TMP/args" || exit 1
echo 'e2e-client-offline.test.sh: ok'
