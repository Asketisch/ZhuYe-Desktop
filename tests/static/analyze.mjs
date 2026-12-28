#!/usr/bin/env node
/**
 * 静态审查分析器 —— 发布门禁 L1 的纯 Rust + GPUI 源码级检查。
 *
 * 检查项：
 *   1. 纯 Rust 宿主服务模块全部落地且存在可编译实现；
 *   2. GPUI `NavRoute` 枚举与 `ui/mod.rs` 路由渲染器完整接线（无占位存根）；
 *   3. GPUI 视图目录主题令牌纪律（不出现直接十六进制硬编码颜色）；
 *   4. 生产与测试 Rust 文件行数预算棘轮（<= 500 行，存量见 baseline.json）；
 *   5. 生产源码无 `dbg!` / `todo!` / `unimplemented!` 调试残留；
 *   6. 多语言字典 `crates/gpui/locales/strings.json` 结构与双语完备；
 *   7. 跨运行时契约样本 `tests/contracts/*.json` 解析有效且无退化；
 *   8. 生产源码无硬编码密钥；
 *   9. 遗留 Tauri / React / Node 工具链文件已彻底退场。
 */
import { readFileSync, readdirSync, existsSync } from 'node:fs';
import { join, relative, isAbsolute } from 'node:path';
import { fileURLToPath } from 'node:url';
import { countLines } from './line-count.mjs';

const ROOT = join(fileURLToPath(new URL('.', import.meta.url)), '..', '..');
const BASELINE_PATH = join(ROOT, 'tests', 'static', 'baseline.json');
const resolveOut = (p) => (isAbsolute(p) ? p : join(ROOT, p));

const results = [];
const emit = (status, name, reason) => results.push({ status, name, reason: reason ?? '' });
const pass = (name, detail) => emit('PASS', name, detail);
const fail = (name, reason) => emit('FAIL', name, reason);

const read = (p) => readFileSync(join(ROOT, p), 'utf8');

function walk(dir, filter, out = []) {
  const abs = join(ROOT, dir);
  if (!existsSync(abs)) return out;
  for (const entry of readdirSync(abs, { withFileTypes: true })) {
    const rel = join(dir, entry.name);
    if (entry.isDirectory()) {
      if (entry.name === 'target') continue;
      walk(rel, filter, out);
    } else if (filter(rel)) {
      out.push(rel);
    }
  }
  return out;
}

const isRustTestFile = (p) =>
  p.endsWith('tests.rs') || p.includes('/tests/') || p.endsWith('_tests.rs');

const prodRustFiles = [
  ...walk('crates/plugin-api/src', (p) => p.endsWith('.rs')),
  ...walk('crates/remote-ipc/src', (p) => p.endsWith('.rs')),
  ...walk('crates/remote-host/src', (p) => p.endsWith('.rs')),
  ...walk('crates/browser-ipc/src', (p) => p.endsWith('.rs')),
  ...walk('crates/browser-host/src', (p) => p.endsWith('.rs')),
  ...walk('crates/desktop-host/src', (p) => p.endsWith('.rs')),
  ...walk('crates/gpui/src', (p) => p.endsWith('.rs')),
].filter((p) => !isRustTestFile(p));

// ── 1. 宿主服务模块声明 ↔ 文件存在性 ────────────────────────────────────────
const servicesMod = read('crates/desktop-host/src/services/mod.rs');
const serviceMods = [...servicesMod.matchAll(/^pub mod (\w+);/gm)].map((m) => m[1]);
const missingServiceMods = serviceMods.filter((m) => {
  const fileA = join(ROOT, `crates/desktop-host/src/services/${m}.rs`);
  const fileB = join(ROOT, `crates/desktop-host/src/services/${m}/mod.rs`);
  return !existsSync(fileA) && !existsSync(fileB);
});
if (serviceMods.length < 20) {
  fail('services-mods-wired', `仅解析到 ${serviceMods.length} 个宿主服务模块，预期 >= 20`);
} else if (missingServiceMods.length === 0) {
  pass('services-mods-wired', `${serviceMods.length} 个宿主服务模块声明与文件一致`);
} else {
  fail('services-mods-wired', `缺失服务模块文件: ${missingServiceMods.join(', ')}`);
}

// ── 2. GPUI NavRoute ↔ 视图渲染器全接线（零占位存根）─────────────────────────
const navSrc = read('crates/gpui/src/ui/nav.rs');
const enumMatch = navSrc.match(/pub enum NavRoute \{([\s\S]*?)\n\}/);
const uiRootSrc = read('crates/gpui/src/ui/mod.rs');
const wave3StubLeftover = uiRootSrc.includes('Scheduled for Wave 3') || uiRootSrc.includes('wave3_notice_card');
if (!enumMatch) {
  fail('nav-route-view-exists', 'nav.rs 中解析不到 pub enum NavRoute');
} else if (wave3StubLeftover) {
  fail('nav-route-view-exists', 'ui/mod.rs 仍残留占位存根字符串');
} else {
  const variants = [...enumMatch[1].matchAll(/^\s*([A-Z]\w+),/gm)].map((m) => m[1]);
  const unmapped = variants.filter((v) => !uiRootSrc.includes(`NavRoute::${v}`));
  if (variants.length < 15) {
    fail('nav-route-view-exists', `NavRoute 仅 ${variants.length} 个路由，低于预期`);
  } else if (unmapped.length === 0) {
    pass('nav-route-view-exists', `${variants.length} 个 GPUI NavRoute 路由全部已接线`);
  } else {
    fail('nav-route-view-exists', `ui/mod.rs 未处理路由: ${unmapped.join(', ')}`);
  }
}

// ── 3. 生产与测试 Rust 文件大小预算（<= 500 行棘轮）───────────────────────────
const MAX_LINES = 500;
const baseline = existsSync(BASELINE_PATH) ? JSON.parse(read('tests/static/baseline.json')) : {};
const knownOversized = new Set(baseline['file-size-budget'] ?? []);
const allOwnRs = [
  ...walk('crates/plugin-api/src', (p) => p.endsWith('.rs')),
  ...walk('crates/remote-ipc/src', (p) => p.endsWith('.rs')),
  ...walk('crates/remote-host/src', (p) => p.endsWith('.rs')),
  ...walk('crates/remote-host/tests', (p) => p.endsWith('.rs')),
  ...walk('crates/browser-ipc/src', (p) => p.endsWith('.rs')),
  ...walk('crates/browser-host/src', (p) => p.endsWith('.rs')),
  ...walk('crates/browser-host/tests', (p) => p.endsWith('.rs')),
  ...walk('crates/desktop-host/src', (p) => p.endsWith('.rs')),
  ...walk('crates/desktop-host/tests', (p) => p.endsWith('.rs')),
  ...walk('crates/desktop-host/examples', (p) => p.endsWith('.rs')),
  ...walk('crates/gpui/src', (p) => p.endsWith('.rs')),
];
const oversized = [];
for (const f of allOwnRs) {
  const lines = countLines(read(f));
  if (lines > MAX_LINES) oversized.push(`${f}(${lines})`);
}
const newOversized = oversized.filter((f) => !knownOversized.has(f.split('(')[0]));
const cratesOversized = oversized.filter((f) => f.startsWith('crates/'));
if (cratesOversized.length > 0) {
  fail('file-size-budget', `crates/ 下禁止超 ${MAX_LINES} 行文件: ${cratesOversized.join(', ')}`);
} else if (newOversized.length === 0) {
  pass('file-size-budget', `无新增超 ${MAX_LINES} 行文件（存量 ${oversized.length} 个已登记基线）`);
} else {
  fail('file-size-budget', `新增超预算文件: ${newOversized.join(', ')}`);
}

// ── 4. 调试残留 ───────────────────────────────────────────────────────────
const debugHits = [];
for (const f of prodRustFiles) {
  const src = read(f);
  for (const p of [/\bdbg!\(/, /\btodo!\(/, /\bunimplemented!\(/]) {
    if (p.test(src)) {
      const line = src.split('\n').findIndex((l) => p.test(l)) + 1;
      debugHits.push(`${f}:${line}`);
    }
  }
}
if (debugHits.length === 0) {
  pass('no-debug-leftover', `${prodRustFiles.length} 个生产文件无 dbg!/todo!/unimplemented! 残留`);
} else {
  fail('no-debug-leftover', `调试残留: ${debugHits.join(', ')}`);
}

// ── 5. 多语言字典结构完整性 + 生产代码字面量键存在性 ───────────────────────
try {
  const dict = JSON.parse(read('crates/gpui/locales/strings.json'));
  const entries = Object.entries(dict);
  const knownKeys = new Set(Object.keys(dict));
  const bad = entries.filter(
    ([, v]) =>
      !v ||
      typeof v.en !== 'string' ||
      v.en.length === 0 ||
      typeof v['zh-CN'] !== 'string' ||
      v['zh-CN'].length === 0,
  );
  const keyCallRe =
    /\b(?:crate::i18n::t|i18n::t|crate::i18n::t_vars|i18n::t_vars|i18n::pluralize|tr|tr_vars|PendingToast::key)\(\s*"([^"]+)"/g;
  const gpuiProdRs = walk('crates/gpui/src', (p) => p.endsWith('.rs') && !isRustTestFile(p));
  const missingLocaleKeys = [];
  for (const f of gpuiProdRs) {
    const prodSrc = read(f).split('#[cfg(test)]')[0];
    for (const m of prodSrc.matchAll(keyCallRe)) {
      if (!knownKeys.has(m[1])) missingLocaleKeys.push(`${f}:${m[1]}`);
    }
  }
  if (entries.length < 1000) {
    fail('i18n-catalog-valid', `词典条目过少: ${entries.length}`);
  } else if (bad.length > 0) {
    fail('i18n-catalog-valid', `存在缺 en/zh-CN 文案键: ${bad.slice(0, 5).map((x) => x[0]).join(', ')}`);
  } else if (missingLocaleKeys.length > 0) {
    fail(
      'i18n-catalog-valid',
      `生产代码引用了未在 strings.json 定义的 i18n 键: ${missingLocaleKeys.slice(0, 8).join(', ')}`,
    );
  } else {
    pass('i18n-catalog-valid', `locales/strings.json 校验通过（${entries.length} 条中英双语映射，生产字面量键全命中）`);
  }
} catch (err) {
  fail('i18n-catalog-valid', `locales/strings.json 解析失败: ${err.message}`);
}

// ── 6. 跨运行时契约样本完整性 ─────────────────────────────────────────────
try {
  const eventsCount = Object.keys(JSON.parse(read('tests/contracts/events.json')).events ?? {}).length;
  const opsCount = Object.keys(JSON.parse(read('tests/contracts/ops.json')).ops ?? {}).length;
  const payloadsCount = Object.keys(JSON.parse(read('tests/contracts/payloads.json')).commands ?? {}).length;
  if (eventsCount < 50 || opsCount < 26 || payloadsCount < 100) {
    fail('contracts-valid', `契约样本规模不足: events=${eventsCount} ops=${opsCount} payloads=${payloadsCount}`);
  } else {
    pass('contracts-valid', `跨运行时契约样本有效（events=${eventsCount}, ops=${opsCount}, payloads=${payloadsCount}）`);
  }
} catch (err) {
  fail('contracts-valid', `契约样本解析失败: ${err.message}`);
}

// ── 7. 硬编码密钥检查 ─────────────────────────────────────────────────────
const SECRET_PATTERNS = [
  /sk-[A-Za-z0-9]{20,}/,
  /ghp_[A-Za-z0-9]{20,}/,
  /AKIA[0-9A-Z]{16}/,
  /(?:api[_-]?key|secret|password|token)\s*=\s*"[^"]{16,}"/i,
];
const secretHits = [];
for (const f of prodRustFiles) {
  const src = read(f);
  for (const p of SECRET_PATTERNS) {
    if (p.test(src)) secretHits.push(f);
  }
}
if (secretHits.length === 0) {
  pass('no-hardcoded-secret', '生产 Rust 源码未发现硬编码密钥');
} else {
  fail('no-hardcoded-secret', `疑似硬编码密钥: ${[...new Set(secretHits)].join(', ')}`);
}

// ── 8. GPUI UI 目录主题令牌纪律 ──────────────────────────────────────────
const uiViewFiles = walk('crates/gpui/src/ui', (p) => p.endsWith('.rs') && !isRustTestFile(p));
const colorLeaks = [];
for (const f of uiViewFiles) {
  const src = read(f);
  if (/\brgb\(\s*0x[0-9a-fA-F]{6}\s*\)/.test(src) || /\brgba\(\s*0x[0-9a-fA-F]{8}\s*\)/.test(src)) {
    colorLeaks.push(f);
  }
}
if (colorLeaks.length === 0) {
  pass('theme-token-discipline', `${uiViewFiles.length} 个 GPUI 视图文件全部遵循 ZhuyeTheme 语义令牌`);
} else {
  fail('theme-token-discipline', `视图层存在硬编码十六进制颜色: ${colorLeaks.join(', ')}`);
}

// ── 9. 遗留 Tauri / React 栈彻底退场验证 ──────────────────────────────────
const legacyPaths = [
  'src',
  'src-tauri',
  'package.json',
  'pnpm-lock.yaml',
  'vite.config.ts',
  'vitest.config.ts',
  'tsconfig.json',
];
const lingering = legacyPaths.filter((p) => existsSync(join(ROOT, p)));
if (lingering.length === 0) {
  pass('legacy-stack-retired', '遗留 Tauri / React / Node 工具链文件已彻底退场');
} else {
  fail('legacy-stack-retired', `仍残留遗留文件: ${lingering.join(', ')}`);
}

// ── 输出与 --write-baseline ────────────────────────────────────────────────
const flags = new Set(process.argv.slice(2).filter((a) => a.startsWith('--')));
const positional = process.argv.slice(2).filter((a) => !a.startsWith('--'));
const outPath = positional[0];
const writeBaseline = flags.has('--write-baseline');

if (writeBaseline) {
  const { writeFileSync } = await import('node:fs');
  const nextBaseline = {
    'file-size-budget': oversized.map((f) => f.split('(')[0]).sort(),
  };
  writeFileSync(BASELINE_PATH, `${JSON.stringify(nextBaseline, null, 2)}\n`);
  process.stdout.write(`基线已写入 ${relative(ROOT, BASELINE_PATH)}\n`);
}

const lines = results.map((r) =>
  r.reason ? `${r.status}\t${r.name}\t${r.reason}` : `${r.status}\t${r.name}`,
);
const text = lines.join('\n') + '\n';
if (outPath) {
  const { writeFileSync } = await import('node:fs');
  writeFileSync(resolveOut(outPath), text);
} else {
  process.stdout.write(text);
}
process.exit(results.some((r) => r.status === 'FAIL') ? 1 : 0);
