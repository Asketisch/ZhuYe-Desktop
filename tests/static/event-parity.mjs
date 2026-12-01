#!/usr/bin/env node
/**
 * 事件面三方奇偶校验 —— 发布门禁 L1 的协议事件检查（纯 Rust 版）。
 *
 * 协议 `EventMsg` 的变体名单存在于三处,Rust 协议定义是唯一真源:
 *   1. Rust enum(`zhuye-agent/.../event_msg/mod.rs`)—— serde wire 名;
 *   2. 纯 Rust GPUI reducer(`crates/zhuye-gpui/src/stores/reducer.rs` 的 `match &event.msg`) —— 无通配符穷举消费;
 *   3. 跨运行时契约样本(`tests/contracts/events.json`)。
 */
import { readFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const RUST_ENUM = join(ROOT, 'zhuye-agent/crates/protocol/zhuye-protocol/src/event_msg/mod.rs');
const GPUI_REDUCER = join(ROOT, 'crates/zhuye-gpui/src/stores/reducer.rs');
const CONTRACT = join(ROOT, 'tests/contracts/events.json');

/** serde snake_case 转换(与 `#[serde(rename_all = "snake_case")]` 一致)。 */
function serdeSnakeCase(ident) {
  let out = '';
  for (let i = 0; i < ident.length; i++) {
    const c = ident[i];
    const prev = ident[i - 1];
    const next = ident[i + 1];
    const isUpper = (ch) => ch && ch === ch.toUpperCase() && ch !== ch.toLowerCase();
    const isLowerOrDigit = (ch) => ch && (ch === ch.toLowerCase() || /[0-9]/.test(ch));
    if (isUpper(c) && i > 0 && (isLowerOrDigit(prev) || (isUpper(prev) && next && isLower(next)))) {
      out += '_';
    }
    out += c.toLowerCase();
  }
  return out;
}

function isLower(ch) {
  return ch && ch === ch.toLowerCase() && ch !== ch.toUpperCase();
}

/** Rust enum 变体名单 → serde wire 名。 */
function rustVariants() {
  const src = readFileSync(RUST_ENUM, 'utf8');
  const body = src.slice(src.indexOf('pub enum EventMsg'));
  const end = body.indexOf('\n}');
  const names = [...body.slice(0, end).matchAll(/^    ([A-Z]\w+)[({,]?/gm)].map((m) => m[1]);
  return new Set(names.map(serdeSnakeCase));
}

/** GPUI reducer 中显式匹配的 `EventMsg::<Variant>`（禁止 `_ =>` 通配退化）。 */
function reducerVariants() {
  const src = readFileSync(GPUI_REDUCER, 'utf8');
  const start = src.indexOf('match &event.msg');
  const fnEnd = src.indexOf('\n    effects\n}', start);
  const seg = start >= 0 && fnEnd > start ? src.slice(start, fnEnd) : src;
  const hasWildcard = /^\s*_\s*=>/m.test(seg);
  const names = [...seg.matchAll(/EventMsg::([A-Z]\w+)/g)].map((m) => serdeSnakeCase(m[1]));
  return { variants: new Set(names), hasWildcard };
}

/** 契约样本表键。 */
function contractVariants() {
  const doc = JSON.parse(readFileSync(CONTRACT, 'utf8'));
  return new Set(Object.keys(doc.events));
}

const rust = rustVariants();
const reducer = reducerVariants();
const contract = contractVariants();

const failures = [];
const diff = (name, a, b) => {
  const missing = [...a].filter((x) => !b.has(x)).sort();
  const stale = [...b].filter((x) => !a.has(x)).sort();
  if (missing.length) failures.push(`${name} 缺少:${missing.join(', ')}`);
  if (stale.length) failures.push(`${name} 多出(已删/改名):${stale.join(', ')}`);
};

if (reducer.hasWildcard) {
  failures.push('GPUI reducer 存在通配符 `_ =>` 分支，必须保持全变体穷举');
}
diff('Rust → GPUI reducer EventMsg', rust, reducer.variants);
diff('Rust → events.json 样本表', rust, contract);
if (rust.size < 50) failures.push(`Rust enum 只有 ${rust.size} 个变体,低于下限 50(解析坏了?)`);

if (failures.length) {
  console.error(`事件面三方奇偶校验失败(Rust EventMsg ↔ GPUI reducer ↔ 契约样本):\n  ${failures.join('\n  ')}`);
  process.exit(1);
}
console.log(`事件面一致:${rust.size} 个变体(Rust EventMsg = GPUI reducer = events.json)`);
