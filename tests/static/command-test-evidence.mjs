#!/usr/bin/env node
// 自测纯 Rust 静态分析器的核心结构与路线接线约束。
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const analyzer = readFileSync(join(root, 'tests/static/analyze.mjs'), 'utf8');

for (const needle of [
  'services-mods-wired',
  'nav-route-view-exists',
  'file-size-budget',
  'no-debug-leftover',
  'i18n-catalog-valid',
  'theme-token-discipline',
  'legacy-stack-retired',
]) {
  if (!analyzer.includes(needle)) {
    throw new Error(`静态分析器缺少关键检查项: ${needle}`);
  }
}
console.log('纯 Rust 静态分析器自测通过');
