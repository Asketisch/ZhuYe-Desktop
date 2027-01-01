#!/usr/bin/env node
/**
 * 缺陷回归登记静态校验 —— 发布门禁 L1。
 *
 * 与 Agent 使用清单分开：本表只保证修过的用户可见缺陷仍有对应用例。
 *   1. 锁定编号缺项或出现未锁定编号 → 失败；
 *   2. 登记的测试文件或用例不存在 → 失败；
 *   3. 编号与使用清单撞车，或缺少 REGRESSIONS.md 登记 → 失败。
 *
 * 支持 `--root <dir>` 指定隔离测试根目录。
 */
import { existsSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

function parseRootArg() {
  const idx = process.argv.indexOf('--root');
  if (idx !== -1 && process.argv[idx + 1]) return resolve(process.argv[idx + 1]);
  return resolve(join(fileURLToPath(new URL('.', import.meta.url)), '..', '..'));
}

const ROOT = parseRootArg();
const ERRORS = [];
const err = (msg) => ERRORS.push(msg);

/** 锁定的缺陷编号；删除或改名都会被本表拦住。 */
const REQUIRED_DEFECT_IDS = [
  'reg.inflight_hot_switch',
  'reg.compact_smaller_window',
  'reg.plan_idle_unmatched',
  'reg.plan_session_isolation',
  'reg.background_plan_gate',
  'reg.stream_closed_abort',
  'reg.kill_recover_pending',
  'reg.traces_rotation_ghost',
  'reg.plugin_mcp_tool_names',
  'reg.secret_plaintext_echo',
  'reg.invalid_config_silent_default',
  'reg.restart_context_in_next_turn',
  'reg.git_write_protect',
  'reg.single_429_keeps_group',
  'reg.incomplete_turn_hint',
  'reg.subagent_progress_leak',
  'reg.plan_approval_send_fail',
  'reg.session_stream_crosstalk',
  'reg.submit_fail_rollback',
  'reg.replay_live_mismatch',
  'reg.reopen_interrupted_turn',
  'reg.stream_cut_ui_running',
  'reg.queue_while_running',
];

function readJson(rel) {
  const abs = join(ROOT, rel);
  if (!existsSync(abs)) {
    err(`缺少文件: ${rel}`);
    return null;
  }
  try {
    return JSON.parse(readFileSync(abs, 'utf8'));
  } catch (e) {
    err(`${rel} 不是合法 JSON: ${e.message}`);
    return null;
  }
}

function readText(rel) {
  const abs = join(ROOT, rel);
  if (!existsSync(abs)) return null;
  return readFileSync(abs, 'utf8');
}

function sameSet(actual, expected, label) {
  const a = new Set(actual);
  const e = new Set(expected);
  for (const id of e) {
    if (!a.has(id)) err(`${label} 缺项: ${id}`);
  }
  for (const id of a) {
    if (!e.has(id)) err(`${label} 出现未锁定编号: ${id}`);
  }
}

/** 网关场景按注册名查找；Rust 用例按函数名查找。 */
function caseExists(src, file, caseName) {
  if (file.endsWith('.py')) {
    return src.includes(`"${caseName}"`) && src.includes('lib.Scenario(');
  }
  if (file.endsWith('.rs')) {
    return new RegExp(`fn\\s+${caseName}\\b`).test(src);
  }
  return src.includes(caseName);
}

function checkDefect(defect, md, usageIds) {
  const id = defect?.id;
  if (!id) {
    err('缺陷登记缺少编号');
    return;
  }
  if (!defect.symptom) err(`缺陷 ${id} 必须写明用户可见症状`);
  if (!defect.file || !defect.case) {
    err(`缺陷 ${id} 缺少测试文件或用例名`);
    return;
  }
  if (usageIds.has(id)) err(`缺陷 ${id} 与使用清单编号撞车，两份登记必须分开`);
  if (md && !md.includes(`\`${id}\``)) err(`REGRESSIONS.md 未登记缺陷 ${id}`);
  const src = readText(defect.file);
  if (src == null) {
    err(`缺陷 ${id} 登记的测试文件不存在: ${defect.file}`);
    return;
  }
  if (!caseExists(src, defect.file, defect.case)) {
    err(`缺陷 ${id} 登记的用例不存在: ${defect.file} :: ${defect.case}`);
  }
}

function main() {
  const catalog = readJson('tests/regressions.json');
  const md = readText('tests/REGRESSIONS.md');
  if (!md) err('缺少 tests/REGRESSIONS.md');
  if (md && md.includes('AGENT_USAGE.md 的替代')) {
    err('REGRESSIONS.md 不能充当使用清单');
  }

  const usage = readJson('tests/agent_usage.json');
  const usageIds = new Set((usage?.items || []).map((item) => item.id).filter(Boolean));

  if (!catalog) {
    reportAndExit();
    return;
  }
  if (!Array.isArray(catalog.defects) || catalog.defects.length === 0) {
    err('regressions.json 缺少 defects');
    reportAndExit();
    return;
  }

  const ids = catalog.defects.map((d) => d.id);
  sameSet(ids, REQUIRED_DEFECT_IDS, '缺陷回归登记');
  for (const defect of catalog.defects) checkDefect(defect, md || '', usageIds);
  reportAndExit();
}

function reportAndExit() {
  if (ERRORS.length) {
    for (const line of ERRORS) console.error(line);
    console.error(`缺陷回归登记检查失败（${ERRORS.length}）`);
    process.exit(1);
  }
  console.log('缺陷回归登记检查通过');
}

main();
