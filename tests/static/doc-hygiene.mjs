#!/usr/bin/env node
/**
 * 正式文档卫生校验器 —— 发布门禁 L1 的文档一致性检查。
 *
 * 检查项：
 *   1. 相对路径链接有效性（Markdown `[label](target)` 与 `<a href="...">`）；
 *   2. `docs/AGENTS.md` 目录覆盖率（无未登记的孤儿文档）与双语 `.md` / `.en.md` 配对；
 *   3. 英文版 `.en.md` 互链指向对应 `.en.md` 且标题锚点不含中文字符；
 *   4. 活跃文档不含已退役技术栈（Tauri/React/pnpm/`src-tauri/`/`app-core/`）、失效旧文档路径与过时数量词。
 *
 * 支持 `--root <dir>` 指定隔离测试根目录。
 */
import { readFileSync, readdirSync, existsSync } from 'node:fs';
import { dirname, join, normalize, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

function parseRootArg() {
  const idx = process.argv.indexOf('--root');
  if (idx !== -1 && process.argv[idx + 1]) return resolve(process.argv[idx + 1]);
  return resolve(join(fileURLToPath(new URL('.', import.meta.url)), '..', '..'));
}

const ROOT = parseRootArg();
const ERRORS = [];
const err = (cat, file, detail) => ERRORS.push(`[${cat}] ${file}: ${detail}`);

function walkMarkdown(baseRel, out = []) {
  const abs = join(ROOT, baseRel);
  if (!existsSync(abs)) return out;
  for (const entry of readdirSync(abs, { withFileTypes: true })) {
    const rel = baseRel ? `${baseRel}/${entry.name}` : entry.name;
    if (entry.isDirectory()) {
      if (entry.name === 'target' || entry.name === '.git' || entry.name === 'node_modules') continue;
      walkMarkdown(rel, out);
    } else if (entry.name.endsWith('.md')) {
      out.push(rel);
    }
  }
  return out;
}

/** 移除 fenced 代码块（保留原始行号映射，用空行占位） */
function stripFencesPerLine(text) {
  const lines = text.split(/\r?\n/);
  let inFence = false;
  let fenceChar = '';
  return lines.map((line) => {
    const m = line.match(/^\s*(```+|~~~+)/);
    if (m) {
      if (!inFence) {
        inFence = true;
        fenceChar = m[1][0];
      } else if (m[1][0] === fenceChar) {
        inFence = false;
        fenceChar = '';
      }
      return '';
    }
    return inFence ? '' : line;
  });
}

/** 移除行内反引号片段，避免代码符号干扰正文/链接扫描 */
const stripInlineCode = (line) => line.replace(/`[^`\n]*`/g, '');

function collectDocTargets() {
  const files = new Set();
  for (const f of walkMarkdown('docs')) files.add(f);
  for (const rootFile of ['AGENTS.md', 'README.md', 'README.en.md', 'SUBMODULE.md']) {
    if (existsSync(join(ROOT, rootFile))) files.add(rootFile);
  }
  for (const f of walkMarkdown('crates')) {
    if (f.endsWith('/AGENTS.md')) files.add(f);
  }
  for (const f of walkMarkdown('tests')) {
    files.add(f);
  }
  if (existsSync(join(ROOT, 'scripts/AGENTS.md'))) {
    files.add('scripts/AGENTS.md');
  }
  return [...files].sort();
}

function extractLinks(line) {
  const links = [];
  const cleaned = stripInlineCode(line);
  const mdRe = /(?<!!)\[([^\]]*)\]\(([^)\s]+)(?:\s+"[^"]*")?\)/g;
  for (const m of cleaned.matchAll(mdRe)) links.push({ label: m[1].trim(), target: m[2].trim() });
  const hrefRe = /<a\b[^>]*\bhref=["']([^"']+)["'][^>]*>(.*?)<\/a>/gi;
  for (const m of cleaned.matchAll(hrefRe)) {
    links.push({ label: m[2].replace(/<[^>]+>/g, '').trim(), target: m[1].trim() });
  }
  return links;
}

const SKIP_SCHEME_RE = /^(https?:|mailto:|tel:|file:|data:|#|$)/i;
const LANG_SWITCH_RE = /^(中文|chinese)$/i;
const ZH_ANCHOR_RE = /[\u4e00-\u9fff]/;

function checkLinks(files) {
  for (const rel of files) {
    const absFile = join(ROOT, rel);
    const lines = stripFencesPerLine(readFileSync(absFile, 'utf8'));
    const isEn = rel.endsWith('.en.md');
    lines.forEach((line, idx) => {
      if (!line) return;
      const lineNo = idx + 1;
      for (const { label, target } of extractLinks(line)) {
        if (SKIP_SCHEME_RE.test(target) || target.includes('<') || target.includes('>')) continue;
        const hashIdx = target.indexOf('#');
        const pathPart = hashIdx === -1 ? target : target.slice(0, hashIdx);
        const anchor = hashIdx === -1 ? '' : target.slice(hashIdx + 1);
        if (!pathPart) continue;
        if (pathPart.startsWith('/')) {
          err('link', rel, `L${lineNo} 禁止使用以 / 开头的根路径链接: ${target}`);
          continue;
        }
        const resolvedAbs = resolve(dirname(absFile), pathPart);
        const relFromRoot = relative(ROOT, resolvedAbs).replaceAll('\\', '/');
        if (relFromRoot.startsWith('..')) {
          err('link', rel, `L${lineNo} 链接越界仓库根目录: ${target}`);
          continue;
        }
        if (!existsSync(resolvedAbs)) {
          err('link', rel, `L${lineNo} 相对路径目标不存在: ${target} -> ${normalize(relFromRoot)}`);
          continue;
        }
        if (isEn) {
          if (anchor && ZH_ANCHOR_RE.test(decodeSafe(anchor))) {
            err('en-anchor', rel, `L${lineNo} 英文文档锚点含中文字符: ${target}`);
          }
          if (
            pathPart.endsWith('.md') &&
            !pathPart.endsWith('.en.md') &&
            !LANG_SWITCH_RE.test(label)
          ) {
            const enTwinAbs = resolvedAbs.replace(/\.md$/, '.en.md');
            if (existsSync(enTwinAbs)) {
              err('en-link', rel, `L${lineNo} 英文文档应指向对应 .en.md 而非中文版: ${target}`);
            }
          }
        }
      }
    });
  }
}

function decodeSafe(s) {
  try {
    return decodeURIComponent(s);
  } catch {
    return s;
  }
}

function checkDocsIndexAndParity() {
  const docsDir = join(ROOT, 'docs');
  if (!existsSync(docsDir)) return;
  const allDocs = walkMarkdown('docs').filter((p) => p !== 'docs/AGENTS.md');
  const indexRel = 'docs/AGENTS.md';
  const indexAbs = join(ROOT, indexRel);
  if (!existsSync(indexAbs)) {
    err('index', 'docs', '缺少 docs/AGENTS.md 目录索引');
    return;
  }
  const indexText = readFileSync(indexAbs, 'utf8');
  const referenced = new Set();
  for (const line of stripFencesPerLine(indexText)) {
    for (const { target } of extractLinks(line)) {
      const clean = target.split('#')[0];
      if (!clean || SKIP_SCHEME_RE.test(target)) continue;
      const res = relative(ROOT, resolve(dirname(indexAbs), clean)).replaceAll('\\', '/');
      referenced.add(res);
    }
  }
  for (const doc of allDocs) {
    if (!referenced.has(doc)) {
      err('index', indexRel, `docs/AGENTS.md 未登记文档（孤儿文件）: ${doc}`);
    }
    if (doc === 'docs/development/changelog.md') continue;
    if (doc.endsWith('.en.md')) {
      const zh = doc.replace(/\.en\.md$/, '.md');
      if (!existsSync(join(ROOT, zh))) err('parity', doc, `缺少配对中文文档: ${zh}`);
    } else {
      const en = doc.replace(/\.md$/, '.en.md');
      if (!existsSync(join(ROOT, en))) err('parity', doc, `缺少配对英文文档: ${en}`);
    }
  }
}

const LEGACY_ALLOW_LINE_RE =
  /(已退役|不再引入|不引入|禁止|历史|原独立|迁入|退场|替代|retired|deprecated|never reintroduce|no longer|replaced)/i;

const DEAD_DOC_PATH_RE =
  /(?:docs\/(?:architecture|codebase-map|capabilities|protocol-bridge|user-guide|free-model-practice|changelog)\.md|docs\/multi-agent-sync-runbook\.md|docs\/headless-daemon\.md|docs\/mobile-ios-tailscale-blueprint\.md|docs\/gui\/|docs\/visual-parity\.md|docs\/zcode-client|docs\/index\.html)/;

const STALE_TECH_RULES = [
  { name: 'src-tauri/', re: /\bsrc-tauri\// },
  { name: 'app-core/', re: /\bapp-core\// },
  { name: 'pnpm', re: /\bpnpm\b/i },
  { name: 'tauri-cli', re: /\btauri\s+(?:dev|build|test)\b|tauri-driver|dump-ts-types/ },
  { name: 'ts-protocol', re: /src\/types\/protocol\.ts|src\/commands\/|tauri-icon\.png|build_run_ios/ },
  { name: 'old-bundle-id', re: /com\.asketisch\.zhuyedesktop/ },
  { name: 'streamdown', re: /\bStreamdown\b/ },
  { name: 'stale-counts', re: /(?:33\s*(?:个领域模块|域|domain\s*modules)|20\s*(?:项默认\/门控|default\/gated)|3,125|3,139|64\s*(?:个\s*EventMsg|EventMsg\s*variants)|62\s*个?\s*EventMsg|63\s*个?\s*EventMsg|29\s*个?\s*Op\b)/ },
];

function checkStalePhrases(files) {
  for (const rel of files) {
    if (rel === 'docs/development/changelog.md') continue;
    const lines = stripFencesPerLine(readFileSync(join(ROOT, rel), 'utf8'));
    lines.forEach((line, idx) => {
      if (!line) return;
      const lineNo = idx + 1;
      if (DEAD_DOC_PATH_RE.test(line)) {
        err('stale-path', rel, `L${lineNo} 引用已迁移或删除的旧文档路径: ${line.trim()}`);
      }
      if (LEGACY_ALLOW_LINE_RE.test(line)) return;
      for (const rule of STALE_TECH_RULES) {
        if (rule.re.test(line)) {
          err('stale-term', rel, `L${lineNo} 含已退役技术栈或过时计数 (${rule.name}): ${line.trim()}`);
        }
      }
    });
  }
}

const files = collectDocTargets();
checkLinks(files);
checkDocsIndexAndParity();
checkStalePhrases(files);

if (ERRORS.length > 0) {
  console.error(`doc-hygiene 失败（共 ${ERRORS.length} 项）：`);
  for (const e of ERRORS) console.error(`  - ${e}`);
  process.exit(1);
}

console.log(`doc-hygiene 通过（已检查 ${files.length} 份 Markdown 文档）`);
