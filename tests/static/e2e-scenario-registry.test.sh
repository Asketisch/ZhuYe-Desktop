#!/usr/bin/env bash
# 场景清单与 WebDriver 实现必须一一对应。
set -eu
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
source "$ROOT/tests/lib.sh"
node --input-type=module - "$ROOT" <<'NODE'
import { readFileSync } from 'node:fs';
import assert from 'node:assert/strict';
const root = process.argv[2];
const names = readFileSync(`${root}/tests/e2e/scenario-names.txt`, 'utf8').trim().split('\n');
const source = readFileSync(`${root}/tests/e2e/window.scenario.test.ts`, 'utf8');
const cases = [...source.matchAll(/case '([^']+)':/g)].map((match) => match[1]).filter((name) => !name.startsWith('live-'));
assert.equal(new Set(names).size, names.length, '场景名重复');
assert.deepEqual([...names].sort(), cases.sort(), '清单与场景实现不一致');
NODE
echo 'e2e-scenario-registry.test.sh: ok'
