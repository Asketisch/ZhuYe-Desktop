#!/usr/bin/env node
/**
 * Agent 使用清单静态校验 —— 发布门禁 L1。
 *
 * 锁定清单项、测试名和断言口径：
 *   1. 封闭清单缺项或出现未锁定编号 → 失败；
 *   2. 已登记测试文件或用例不存在 → 失败；
 *   3. 断言口径为 command_called / exit_code / contract_replay，或检查条件只证明命令被调用 → 失败；
 *   4. 仍有 pending 使用路径或未闭合的协议项 → 失败（清单未闭合时保持失败）。
 *
 * 支持 `--root <dir>` 指定隔离测试根目录。
 */
import { existsSync, readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

function parseRootArg() {
  const idx = process.argv.indexOf('--root');
  if (idx !== -1 && process.argv[idx + 1]) return resolve(process.argv[idx + 1]);
  return resolve(join(fileURLToPath(new URL('.', import.meta.url)), '..', '..'));
}

const ROOT = parseRootArg();
const ERRORS = [];
const err = (msg) => ERRORS.push(msg);

/** 计划使用清单展开后的封闭编号，删除或改名都会被本表拦住。 */
const REQUIRED_ITEM_IDS = [
  'session.create',
  'session.bind',
  'session.restore',
  'session.rename',
  'session.fork_at_turn',
  'session.archive',
  'session.unarchive',
  'session.delete',
  'session.search',
  'session.export',
  'session.import_external',
  'workspace.switch',
  'workspace.remove',
  'workspace.multi_dir',
  'workspace.unassigned',
  'session.background_continue',
  'session.switch_back_no_crosstalk',
  'session.reopen_graceful',
  'session.reopen_killed',
  'session.reopen_interrupted_turn',
  'session.reopen_pending_gates',
  'input.plain_text',
  'input.multi_turn',
  'input.image',
  'input.local_image',
  'input.file_ref',
  'input.skill_ref',
  'input.slash_command',
  'input.at_file',
  'input.bang_local',
  'input.queue_while_running',
  'input.queue_auto_send',
  'input.steer',
  'input.steer_fail_keeps_message',
  'input.submit_fail_rollback',
  'input.submit_fail_no_pollute_other',
  'turn.stream_text',
  'turn.thinking_delta',
  'turn.tool_args_delta',
  'turn.tool_output_delta',
  'turn.tool_success',
  'turn.tool_failure',
  'turn.tool_denied',
  'turn.interrupt_then_continue',
  'turn.rewind_then_continue',
  'turn.compact_manual',
  'turn.compact_auto',
  'turn.compact_reread_active_file',
  'turn.incomplete_prompt',
  'turn.incomplete_continue',
  'turn.workspace_changes',
  'gate.tool_approve_once',
  'gate.tool_approve_session',
  'gate.tool_deny',
  'gate.tool_approve_edited',
  'gate.hook_allow',
  'gate.hook_deny',
  'gate.plan_enter',
  'gate.plan_draft',
  'gate.plan_review',
  'gate.plan_approve',
  'gate.plan_reject',
  'gate.plan_idle_approve_exec',
  'gate.plan_unmatched_error',
  'gate.ask_structured',
  'gate.ask_freetext',
  'gate.ask_secret',
  'gate.ask_timeout',
  'gate.mcp_elicit_accept',
  'gate.mcp_elicit_decline',
  'gate.mcp_elicit_cancel',
  'gate.mcp_elicit_timeout',
  'gate.permission_mode_switch',
  'gate.new_session_inherit',
  'gate.pending_switch_session',
  'gate.pending_switch_model',
  'gate.pending_reload_config',
  'gate.pending_restart_restore',
  'mode.plan_readonly',
  'mode.plan_execute_after_approve',
  'mode.goal_met',
  'mode.goal_unmet',
  'mode.goal_budget',
  'mode.goal_no_progress',
  'mode.goal_pause_resume',
  'mode.goal_exit',
  'mode.perm_prompt',
  'mode.perm_auto',
  'mode.perm_full',
  'mode.perm_full_network',
  'mode.perm_full_git_protect',
  'model.switch_idle',
  'model.switch_inflight',
  'model.switch_group_idle',
  'model.switch_group_inflight',
  'model.switch_effort_idle',
  'model.switch_effort_inflight',
  'model.smaller_window_compact',
  'config.hot_reload',
  'config.iteration_limit_no_interrupt',
  'routing.429_rotate_credential',
  'routing.credentials_exhausted',
  'routing.cross_group_fallback',
  'routing.single_429_keeps_group',
  'dialect.openai',
  'dialect.anthropic',
  'dialect.google',
  'dialect.responses',
  'config.secret_read_save_no_plaintext',
  'config.invalid_fails_closed',
  'tools.core_builtin',
  'tools.background_cmd',
  'tools.background_wait_kill',
  'tools.todo',
  'tools.subagent',
  'tools.memory',
  'tools.preference',
  'tools.cron',
  'tools.goal',
  'tools.web_fetch_search',
  'tools.checkpoint',
  'tools.browser',
  'tools.oversized_spill',
  'tools.skill_activate',
  'tools.plugin_install_enable_disable',
  'tools.builtin_plugin_config',
  'tools.mcp_call',
  'tools.mcp_resources',
  'tools.mcp_prompts',
  'tools.mcp_tool_list_change',
  'tools.mcp_start_fail',
  'tools.lsp_start',
  'tools.lsp_diagnostics',
  'tools.lsp_fail',
  'tools.prompt_scheme_switch',
  'tools.prompt_scheme_next_request',
  'tools.memory_in_next_request',
  'tools.notes_recall',
  'tools.kms_rw_search',
  'orch.subagent_sync',
  'orch.subagent_async',
  'orch.subagent_resume',
  'orch.subagent_nested',
  'orch.subagent_cancel',
  'orch.subagent_progress_isolated',
  'orch.subagent_approval_bubble',
  'orch.side_channel',
  'orch.btw',
  'orch.arena',
  'orch.tasks',
  'orch.teams',
  'orch.squads',
  'orch.discussion',
  'orch.pipeline',
  'orch.cron_fire',
  'orch.cron_disable',
  'orch.cron_persist_restart',
  'orch.autopilot_fire',
  'orch.autopilot_disable',
  'orch.autopilot_persist_restart',
  'orch.bg_wake_next',
  'orch.bg_wake_on_fail_config',
  'security.sandbox_outside_write',
  'security.sandbox_outbound',
  'security.permission_rules_immediate',
  'security.prompt_injection_blocked',
  'security.credentials_not_in_request',
  'security.hook_pre_post_deny',
  'security.hook_ask',
  'security.hook_inject',
  'recover.text_stream_cut',
  'recover.tool_args_cut',
  'recover.thinking_cut',
  'recover.pre_first_byte_cut',
  'recover.retry_exhausted',
  'recover.ui_leaves_running',
  'recover.ui_can_continue',
  'recover.rollout_matches_reopen',
  'recover.event_gap_resync',
  'recover.event_gap_keeps_unflushed',
  'observe.traces_after_rotation',
  'observe.traces_no_ghost',
  'observe.usage_ui',
  'observe.activity_ui',
  'observe.context_composition_ui',
  'remote.no_listen_uninstalled',
  'remote.ssh_connect',
  'remote.ssh_dir',
  'remote.ssh_files',
  'remote.ssh_git',
  'remote.ssh_reconnect',
  'remote.workspace_first_turn',
  'browser.success',
  'browser.runtime_unavailable',
];

const REQUIRED_EXCLUSION_IDS = [
  'exclude.package',
  'exclude.platform_ui',
  'exclude.model_quality',
  'exclude.tailscale_field',
  'exclude.remote_tool_protocol',
];

const REQUIRED_OP_EXCLUSIONS = new Set([
  'register_tools',
  'tool_execution_response',
  'rename_session',
  'query_pending_interactions',
  'fork_at_turn',
  'unregister_tools',
  'tool_execution_output_delta',
  'register_hooks',
  'unregister_hooks',
  'hook_invocation_response',
  'custom',
  'set_plugin_enabled',
  'update_plugin_config',
  'reload_plugins',
  'register_prompt_section',
  'unregister_prompt_section',
  'register_commands',
  'unregister_commands',
]);

const REQUIRED_EVENT_EXCLUSIONS = new Set([
  'submission_closed',
  'tool_execution_request',
  'tool_execution_cancel',
  'hook_invocation_request',
  'custom',
]);

const ALLOWED_ASSERTIONS = new Set(['behavior', 'ui_state']);
const REJECTED_ASSERTIONS = new Set(['command_called', 'exit_code', 'contract_replay']);
const REQUIRED_FIELDS = ['id', 'group', 'path', 'trigger', 'must_see', 'layer', 'status'];
const ALLOWED_LAYERS = new Set(['gateway', 'fullstack', 'gateway+fullstack']);
const ALLOWED_STATUS = new Set(['covered', 'pending']);

/** 行为结果词：检查条件里至少要出现一类，避免只证明命令返回。 */
const OUTCOME_RE =
  /completed|exists|final_text|error_codes|tool_results|rollout|truncated|last_fired|status|content|MARKER|markdown|pending_gates|permission_mode|in_progress|budget_limited|command_passed|functionResponse|streamGenerateContent|spill|REDACTED|cache_write|child-approved|leak\.txt|approved\.txt|denied\.txt|out\.txt|b\.txt|inside\.txt|ghost\.txt|hot-skill|desk-team|desk-squad|STEP2_OK|SIDE_OK|北极星|麒麟|朱雀|COMPACT-PINNED|ACTIVE-RECOVERY|MCP_|HOT_SKILL|HOST_NOTE|DESKTOP_LSP|PROMPT_INJECTED|STOP_INJECT|EXTRA_DIR|BG_PROMOTE|SESSION_|remote_ok|spill_ok|pipe_ok|desk_crud|fired_ok|mcp_turn_ok|lsp_ok|sanitized|blocked-by-rule|outside|history|nodes|claimed_by|alt-model|backup-cred|fallback-group|high-tier|gemini|Responses|cache_read|calls_sync|calls_async|roles|questions|approved_tools|drafts|plan_ready|plan_rejected|plan_approved|interaction_resolved|turn_aborted|turn_complete|stream_error|agent_message_reset|permission_bubble|extensions_rescanned|plugin_loaded|guard_stats|side_channel|subagent_|collab_finished|request_echo|cached_tokens|==|!=| in |>=|<=|>|</;

const WEAK_ONLY_RE =
  /^(?:\s|bool\(|is not None|isinstance\([^)]*dict\)|len\([^)]*\)\s*[><=]+\s*0)+$/;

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

function caseExists(src, file, caseName) {
  if (file.endsWith('.py')) {
    return src.includes(`"${caseName}"`) && src.includes('lib.Scenario(');
  }
  if (file.endsWith('.rs')) {
    return new RegExp(`fn\\s+${caseName}\\b`).test(src);
  }
  return src.includes(caseName);
}

function nearbyPredicate(src, checkName) {
  const idx = src.indexOf(checkName);
  if (idx < 0) return '';
  return src.slice(idx, idx + 480);
}

function looksLikeCommandOnly(block) {
  const compact = block.replace(/\s+/g, ' ');
  if (/命令受理|命令被调用|仅调用|只调用|bool\(ack\)|bye is not None/.test(compact)) return true;
  if (/isinstance\([^)]+,\s*dict\)\s*and\s*isinstance\([^)]+,\s*dict\)/.test(compact) && !OUTCOME_RE.test(compact)) {
    return true;
  }
  if (WEAK_ONLY_RE.test(compact)) return true;
  return !OUTCOME_RE.test(compact);
}

function checkRegisteredTest(owner, test, { requireNeedle, needle } = {}) {
  if (!test || typeof test !== 'object') {
    err(`${owner} 的测试登记不是对象`);
    return;
  }
  const { file, case: caseName, assertion, checks } = test;
  if (!file || !caseName) {
    err(`${owner} 缺少测试文件或用例名`);
    return;
  }
  if (REJECTED_ASSERTIONS.has(assertion)) {
    err(`${owner} 的断言口径 ${assertion} 不算覆盖`);
    return;
  }
  if (!ALLOWED_ASSERTIONS.has(assertion)) {
    err(`${owner} 的断言口径必须是 behavior 或 ui_state，实际为 ${assertion}`);
    return;
  }
  if (file.includes('contract_tests.rs')) {
    err(`${owner} 不能用契约回放样本充当使用覆盖`);
    return;
  }
  const src = readText(file);
  if (src == null) {
    err(`${owner} 登记的测试文件不存在: ${file}`);
    return;
  }
  if (!caseExists(src, file, caseName)) {
    err(`${owner} 登记的用例不存在: ${file} :: ${caseName}`);
    return;
  }
  if (!Array.isArray(checks) || checks.length === 0) {
    err(`${owner} 必须登记至少一条行为检查名`);
    return;
  }
  for (const checkName of checks) {
    if (!src.includes(checkName)) {
      err(`${owner} 登记的检查名不存在: ${checkName}`);
      continue;
    }
    const block = nearbyPredicate(src, checkName);
    if (looksLikeCommandOnly(block)) {
      err(`${owner} 的检查「${checkName}」只有命令被调用或缺少行为结果`);
    }
  }
  if (requireNeedle && needle && !src.includes(needle)) {
    err(`${owner} 的测试未出现协议针 ${needle}`);
  }
}

function checkItem(item, md) {
  for (const field of REQUIRED_FIELDS) {
    if (item[field] == null || item[field] === '') err(`清单项 ${item.id || '?'} 缺少字段 ${field}`);
  }
  if (item.layer && !ALLOWED_LAYERS.has(item.layer)) err(`清单项 ${item.id} 的层不合法: ${item.layer}`);
  if (item.status && !ALLOWED_STATUS.has(item.status)) err(`清单项 ${item.id} 的状态不合法: ${item.status}`);
  if (md && item.id && !md.includes(`\`${item.id}\``)) err(`AGENT_USAGE.md 未登记清单项 ${item.id}`);

  if (item.status === 'covered') {
    if (!Array.isArray(item.tests) || item.tests.length === 0) {
      err(`清单项 ${item.id} 标为 covered 但没有测试`);
      return;
    }
    if (item.layer === 'fullstack' && item.tests.every((t) => String(t.file || '').includes('desktop_e2e_scenarios'))) {
      err(`清单项 ${item.id} 要求全栈断言，不能只登记网关场景`);
    }
    for (const test of item.tests) checkRegisteredTest(`清单项 ${item.id}`, test);
  } else if (item.status === 'pending') {
    if (Array.isArray(item.tests) && item.tests.length > 0) {
      err(`清单项 ${item.id} 仍为 pending，不应登记覆盖测试`);
    }
    if (!item.gap) err(`清单项 ${item.id} 为 pending 时必须写明缺口`);
  }
}

function checkProtocol(kind, records, contractNames, lockedExclusions) {
  const names = records.map((r) => r.name);
  sameSet(names, contractNames, `协议 ${kind}`);
  for (const rec of records) {
    if (!rec.name || !rec.status) {
      err(`协议 ${kind} 记录缺少 name/status`);
      continue;
    }
    if (rec.status === 'excluded') {
      if (!lockedExclusions.has(rec.name)) err(`协议 ${kind} ${rec.name} 被标为排除，但不在锁定排除表`);
      if (!rec.reason) err(`协议 ${kind} ${rec.name} 排除项必须写明原因`);
      continue;
    }
    if (lockedExclusions.has(rec.name)) {
      err(`协议 ${kind} ${rec.name} 必须登记为排除项`);
    }
    if (rec.status === 'covered') {
      if (!Array.isArray(rec.tests) || rec.tests.length === 0) {
        err(`协议 ${kind} ${rec.name} 标为 covered 但没有测试`);
        continue;
      }
      for (const test of rec.tests) {
        checkRegisteredTest(`协议 ${kind} ${rec.name}`, test, { requireNeedle: true, needle: rec.needle });
      }
    } else if (rec.status === 'pending') {
      if (!rec.gap) err(`协议 ${kind} ${rec.name} 为 pending 时必须写明缺口`);
    } else {
      err(`协议 ${kind} ${rec.name} 状态不合法: ${rec.status}`);
    }
  }
}

function main() {
  const catalog = readJson('tests/agent_usage.json');
  const md = readText('tests/AGENT_USAGE.md');
  if (!md) err('缺少 tests/AGENT_USAGE.md');
  const ops = readJson('tests/contracts/ops.json');
  const events = readJson('tests/contracts/events.json');
  if (!catalog || !ops || !events) {
    reportAndExit();
    return;
  }

  if (!Array.isArray(catalog.items)) err('agent_usage.json 缺少 items');
  const items = catalog.items || [];
  sameSet(
    items.map((i) => i.id),
    REQUIRED_ITEM_IDS,
    '使用清单',
  );
  for (const item of items) checkItem(item, md || '');

  const exclusions = catalog.exclusions || [];
  sameSet(
    exclusions.map((e) => e.id),
    REQUIRED_EXCLUSION_IDS,
    '明确排除',
  );
  for (const ex of exclusions) {
    if (!ex.reason) err(`排除项 ${ex.id} 必须写明原因`);
    if (md && !md.includes(`\`${ex.id}\``)) err(`AGENT_USAGE.md 未登记排除项 ${ex.id}`);
  }

  const protocol = catalog.protocol || {};
  checkProtocol('Op', protocol.ops || [], Object.keys(ops.ops || {}), REQUIRED_OP_EXCLUSIONS);
  checkProtocol('EventMsg', protocol.events || [], Object.keys(events.events || {}), REQUIRED_EVENT_EXCLUSIONS);

  const pendingItems = items.filter((i) => i.status === 'pending').map((i) => i.id);
  const pendingOps = (protocol.ops || []).filter((i) => i.status === 'pending').map((i) => i.name);
  const pendingEvents = (protocol.events || []).filter((i) => i.status === 'pending').map((i) => i.name);
  if (pendingItems.length) err(`使用清单尚未闭合，pending ${pendingItems.length} 项: ${pendingItems.slice(0, 12).join(', ')}${pendingItems.length > 12 ? ' …' : ''}`);
  if (pendingOps.length) err(`协议 Op 尚未闭合，pending ${pendingOps.length} 项: ${pendingOps.join(', ')}`);
  if (pendingEvents.length) err(`协议 EventMsg 尚未闭合，pending ${pendingEvents.length} 项: ${pendingEvents.slice(0, 12).join(', ')}${pendingEvents.length > 12 ? ' …' : ''}`);

  reportAndExit();
}

function reportAndExit() {
  if (ERRORS.length) {
    for (const line of ERRORS) console.error(line);
    console.error(`Agent 使用清单检查失败（${ERRORS.length}）`);
    process.exit(1);
  }
  console.log('Agent 使用清单检查通过');
}

main();
