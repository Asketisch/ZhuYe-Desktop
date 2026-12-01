#!/usr/bin/env node
// Rust Op 与跨运行时契约样本 tests/contracts/ops.json 保持同步；仅检查变体名。
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '../..');
const rustFile = process.argv[2] ?? join(root, 'zhuye-agent/crates/protocol/zhuye-protocol/src/op.rs');
const samplesFile = process.argv[3] ?? join(root, 'tests/contracts/ops.json');
const rust = readFileSync(rustFile, 'utf8');

function segment(text, start, end) {
  const first = text.indexOf(start);
  const last = first < 0 ? -1 : text.indexOf(end, first + start.length);
  if (first < 0 || last < 0) throw new Error(`missing boundary: ${start} → ${end}`);
  return text.slice(first, last);
}

function snake(name) {
  return name.replace(/([a-z0-9])([A-Z])/g, '$1_$2').replace(/([A-Z])([A-Z][a-z])/g, '$1_$2').toLowerCase();
}

const variants = new Set(
  [...segment(rust, 'pub enum Op {', '\n}').matchAll(/^    ([A-Z]\w+)\s*(?:\{|,|\()/gm)].map((match) =>
    snake(match[1]),
  ),
);
const samples = JSON.parse(readFileSync(samplesFile, 'utf8')).ops;
const sampleNames = new Set(Object.keys(samples));

const failures = [];
if (variants.size < 26) failures.push(`Rust Op 解析到 ${variants.size} 项，低于已知下限 26`);
const missing = [...variants].filter((name) => !sampleNames.has(name));
const extra = [...sampleNames].filter((name) => !variants.has(name));
if (missing.length) failures.push(`ops.json 缺少: ${missing.join(', ')}`);
if (extra.length) failures.push(`ops.json 多出: ${extra.join(', ')}`);
for (const [name, sample] of Object.entries(samples)) {
  if (sample?.type !== name) failures.push(`ops.json ${name} 的 type 不匹配`);
}
if (failures.length) {
  console.error(failures.join('\n'));
  process.exitCode = 1;
} else {
  console.log(`提交操作一致: ${variants.size} 个 Rust Op = ops.json`);
}
