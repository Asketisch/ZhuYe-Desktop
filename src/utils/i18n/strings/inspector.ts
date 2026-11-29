/**
 * i18n 命名空间 —— inspector.*
 *
 * 由 strings/index.ts merge 进 STRINGS dict；不要直接 import 此模块 ——
 * 走 `@/utils/i18n` 的统一入口。
 *
 * v2.1 检查器去重：与文件 / 审查 / 用量 / 子代理标签重复的内容
 * （Token 用量节、会话指标、按模型统计、子代理状态 feed、文件/改动
 * 子页签）连同其文案键一并移除；`inspector.tokenInput/Output/Cached/
 * CacheWrite/Total` 保留（状态栏仍在用），`usage.*` 命名空间承载用量面板。
 */
import type { StringEntry } from '../types';

const inspector: Record<string, StringEntry> = {
  'inspector.title':             { en: 'Inspector',                   'zh-CN': '检查器' },
  'inspector.pending':           { en: 'Pending',                     'zh-CN': '待处理' },
  'inspector.pendingEmpty':      { en: 'No pending interactions.',    'zh-CN': '没有待处理交互。' },
  'inspector.pendingApprovals':  { en: 'Approvals',                   'zh-CN': '权限' },
  'inspector.pendingQuestions':  { en: 'Questions',                   'zh-CN': '问题' },
  'inspector.pendingInputs':     { en: 'Inputs',                      'zh-CN': '输入' },
  'inspector.mcpServers':        { en: 'MCP servers',                 'zh-CN': 'MCP 服务' },
  'inspector.mcpEmpty':          { en: 'No MCP servers configured.',  'zh-CN': '未配置 MCP 服务。' },
  'inspector.lspServers':        { en: 'LSP servers',                 'zh-CN': 'LSP 服务' },
  'inspector.lspEmpty':          { en: 'No LSP servers configured.',  'zh-CN': '未配置 LSP 服务。' },
  'inspector.lastError':         { en: 'Last error',                  'zh-CN': '最近错误' },
  'inspector.dismiss':           { en: 'Dismiss',                     'zh-CN': '忽略' },

  // ===== agent 的 todo 清单(来自 `TodoWrite` 工具输出元数据)=====
  'inspector.todoList':          { en: 'Todo list',                   'zh-CN': 'Todo 清单' },

  // ===== token 快照字段（状态栏悬浮摘要用；面板侧归 usage.* 命名空间）=====
  'inspector.tokenInput':        { en: 'Input',                       'zh-CN': '输入' },
  'inspector.tokenOutput':       { en: 'Output',                      'zh-CN': '输出' },
  'inspector.tokenCached':       { en: 'Cached',                      'zh-CN': '缓存命中' },
  'inspector.tokenCacheWrite':   { en: 'Cache write',                 'zh-CN': '缓存写入' },
  'inspector.tokenTotal':        { en: 'Total',                       'zh-CN': '合计' },
  'inspector.compactionsDetail': { en: 'Per-compaction detail',      'zh-CN': '逐次压缩明细' },

  // ===== v2.1：概览 / git 两 tab（文件/改动子页签随去重移除）=====
  'inspector.tab.overview':      { en: 'Overview',                    'zh-CN': '概览' },
  'inspector.contextGauge':      { en: 'Context window',              'zh-CN': '上下文窗口' },
  'inspector.contextEmpty':      { en: 'No context usage reported yet.', 'zh-CN': '尚未上报上下文用量。' },
  'inspector.compactions':       { en: 'Context compactions',         'zh-CN': '上下文压缩' },
  'inspector.compactionsSaved':  { en: 'Tokens saved by pruning',     'zh-CN': '压缩节省 tokens' },
};

export default inspector;
