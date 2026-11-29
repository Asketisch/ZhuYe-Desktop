/**
 * Inspector —— 右 dock「检查器」标签（v2.1 去重瘦身版）。
 *
 * 只保留其他标签没有的独有信息：
 * - **概览**：上下文窗口仪表（占比条 + 压缩阈值提示 + 压缩次数/节省 tokens
 *   聚合统计与逐次明细）+ 待处理交互（审批 / 提问 / 输入）+ MCP/LSP
 *   服务器状态 + Todo 清单 + 最近错误。
 * - **git**：分支 / 变更列表 / 最近提交（「审查」标签只有 diff，无此信息）。
 *
 * 与「文件」「审查」「用量」「子代理」标签重复的内容已移除：文件树、
 * git diff（→ 审查标签）、Token 用量与会话指标（→ 用量标签）、子代理
 * 状态 feed（→ 子代理标签）。缓存命中率的回合级口径随 Token 节一并移除，
 * 用量标签的会话级口径成为唯一承载（见 features/AGENTS.md）。
 *
 * 数据获取用 useEffect + useState（Inspector 可能脱离 QueryClientProvider
 * 挂载，如独立测试），失败静默为空态。
 */
import { useEffect, useState } from 'react';
import { Server, Cpu, AlertTriangle, MessageCircleQuestion, Gauge, GitBranch, GitCommitHorizontal } from 'lucide-react';
import { Icon, Badge } from '@/features/harness/design-system';
import { useAgentStore } from '@/stores/agentStore';
import { useI18n } from '@/utils/i18n';
import { useContextRatio } from '@/logic/harness/shell/useContextRatio';
import { useShellUi } from '@/stores/shellUi';
import { TodoPanel } from '@/features/harness/shell/status/TodoPanel';
import s from '@/render/harness/shell/Inspector.module.css';

export function Inspector() {
  const { t } = useI18n();
  // 页签真源在 shellUi store：状态面板「计划」行点击可编程切到 plan 页签。
  const tab = useShellUi((st) => st.inspectorTab);
  const setTab = useShellUi((st) => st.setInspectorTab);

  return (
    <div className={s.root}>
      <div className={s.tabs} role="tablist" aria-label={t('inspector.title')} data-testid="inspector-tabs">
        <button type="button" role="tab" aria-selected={tab === 'overview'} className={s.tab} data-active={tab === 'overview' || undefined} onClick={() => setTab('overview')} data-testid="inspector-tab-overview">
          <Icon icon={Gauge} size={12} /> {t('inspector.tab.overview')}
        </button>
        <button type="button" role="tab" aria-selected={tab === 'git'} className={s.tab} data-active={tab === 'git' || undefined} onClick={() => setTab('git')} data-testid="inspector-tab-git">
          <Icon icon={GitCommitHorizontal} size={12} /> {t('inspector.tab.git')}
        </button>
      </div>
      {tab === 'overview' && <OverviewTab />}
      {tab === 'git' && <GitTab />}
    </div>
  );
}

// ====== 概览 ======

function OverviewTab() {
  const mcpServers = useAgentStore((st) => st.mcpServers);
  const lspServers = useAgentStore((st) => st.lspServers);
  const pendingApprovals = useAgentStore((st) => st.pendingApprovals);
  const pendingQuestions = useAgentStore((st) => st.pendingQuestions);
  const pendingAskUser = useAgentStore((st) => st.pendingAskUser);
  const lastError = useAgentStore((st) => st.lastError);
  const clearError = useAgentStore((st) => st.clearError);
  const compactions = useAgentStore((st) => st.compactions);
  const [showCompactionDetail, setShowCompactionDetail] = useState(false);
  const ctx = useContextRatio();
  const { t } = useI18n();

  const pendingTotal = pendingApprovals.length + pendingQuestions.length + pendingAskUser.length;

  return (
    <>
      <section className={s.section}>
        <h3 className={s.sectionTitle}>
          <Icon icon={Gauge} size={14} />
          {t('inspector.contextGauge')}
        </h3>
        {ctx.pct === null ? (
          <p className={s.empty}>{t('inspector.contextEmpty')}</p>
        ) : (
          <div data-testid="inspector-context-gauge">
            <div className={s.gaugeRow}>
              <span className={s.gaugeBadge} data-warn={ctx.warn || undefined}>{ctx.pct}%</span>
              <span className={s.value}>
                {ctx.usedTokens.toLocaleString()} / {(ctx.windowSize ?? 0).toLocaleString()}
              </span>
            </div>
            <div className={s.gaugeBar} role="img" aria-label={`${ctx.pct}%`}>
              <span className={s.gaugeFill} style={{ width: `${Math.max(2, ctx.pct)}%` }} data-warn={ctx.warn || undefined} />
              {/* 压缩阈值提示线（80%，对标 Reasonix「压缩 800000」刻度） */}
              <span className={s.gaugeThreshold} style={{ left: '80%' }} title={t('composer.contextNearFull', { pct: '80' })} />
            </div>
            {ctx.warn && <p className={s.gaugeHint}>{t('composer.contextNearFull', { pct: String(ctx.pct) })}</p>}
          </div>
        )}
        {/* 压缩聚合统计（context_compacted / 历史 compaction record）。
            hover 展示最近一次明细，如 `smart_prune: 0 msgs (7731 → 5344 tokens)`。 */}
        {compactions.count > 0 && (
          <>
            <ul className={s.list} data-testid="inspector-compactions" title={compactions.last ?? undefined}>
              <li className={s.row}>
                <span className={s.name}>{t('inspector.compactions')}</span>
                <span className={s.value}>{compactions.count}</span>
              </li>
              {compactions.tokensSaved > 0 && (
                <li className={s.row}>
                  <span className={s.name}>{t('inspector.compactionsSaved')}</span>
                  <span className={s.value}>{compactions.tokensSaved.toLocaleString()}</span>
                </li>
              )}
            </ul>
            {/* 逐次压缩明细 —— 让「每次压缩省了多少」可核对,而不只是一行 hover。 */}
            {compactions.records.length > 0 && (
              <button
                type="button"
                className={s.subToggle}
                onClick={() => setShowCompactionDetail((v) => !v)}
                aria-expanded={showCompactionDetail}
                data-testid="inspector-compactions-toggle"
              >
                {showCompactionDetail ? '▾' : '▸'} {t('inspector.compactionsDetail')}
              </button>
            )}
            {showCompactionDetail && compactions.records.length > 0 && (
              <ul className={s.list} data-testid="inspector-compactions-detail">
                {compactions.records.map((r, i) => (
                  <li key={`${r.at}-${i}`} className={s.row} title={new Date(r.at).toLocaleString()}>
                    <span className={s.name}>{r.strategy}</span>
                    <span className={s.value}>
                      {r.beforeTokens.toLocaleString()} → {r.afterTokens.toLocaleString()}
                      {' · '}
                      {r.tokensSaved.toLocaleString()}
                    </span>
                  </li>
                ))}
              </ul>
            )}
          </>
        )}
      </section>

      <section className={s.section}>
        <h3 className={s.sectionTitle}>
          <Icon icon={MessageCircleQuestion} size={14} />
          {t('inspector.pending')}
          {pendingTotal > 0 && <Badge variant="warning" solid>{pendingTotal}</Badge>}
        </h3>
        {pendingTotal === 0 ? (
          <p className={s.empty}>{t('inspector.pendingEmpty')}</p>
        ) : (
          <ul className={s.list}>
            {pendingApprovals.length > 0 && (
              <li className={s.row}>
                <span>{t('inspector.pendingApprovals')}</span>
                <Badge variant="warning">{pendingApprovals.length}</Badge>
              </li>
            )}
            {pendingQuestions.length > 0 && (
              <li className={s.row}>
                <span>{t('inspector.pendingQuestions')}</span>
                <Badge variant="warning">{pendingQuestions.length}</Badge>
              </li>
            )}
            {pendingAskUser.length > 0 && (
              <li className={s.row}>
                <span>{t('inspector.pendingInputs')}</span>
                <Badge variant="warning">{pendingAskUser.length}</Badge>
              </li>
            )}
          </ul>
        )}
      </section>

      <ServersSection
        icon={Server}
        title={t('inspector.mcpServers')}
        count={mcpServers.length}
        emptyText={t('inspector.mcpEmpty')}
        entries={mcpServers.map((m) => ({ name: m.name, status: m.status, detail: m.detail }))}
      />
      <ServersSection
        icon={Cpu}
        title={t('inspector.lspServers')}
        count={lspServers.length}
        emptyText={t('inspector.lspEmpty')}
        entries={lspServers.map((l) => ({ name: l.name, status: l.status, detail: l.detail }))}
      />

      {/* agent 的 todo 清单(来自 `TodoWrite` 工具输出元数据)。 */}
      <TodoPanel />

      {lastError && (
        <section className={s.section}>
          <h3 className={s.sectionTitle}>
            <Icon icon={AlertTriangle} size={14} />
            {t('inspector.lastError')}
          </h3>
          <div className={s.errorBox}>
            <pre className={s.errorText}>{lastError}</pre>
            <button className={s.dismiss} onClick={clearError}>
              {t('inspector.dismiss')}
            </button>
          </div>
        </section>
      )}
    </>
  );
}

// ====== 服务器状态（MCP / LSP 共用渲染） ======
function ServersSection({ icon: SectionIcon, title, count, emptyText, entries }: {
  icon: typeof Server;
  title: string;
  count: number;
  emptyText: string;
  entries: { name: string; status: string; detail?: string }[];
}) {
  return (
    <section className={s.section}>
      <h3 className={s.sectionTitle}>
        <Icon icon={SectionIcon} size={14} />
        {title}
        {count > 0 && <Badge variant="neutral">{count}</Badge>}
      </h3>
      {count === 0 ? (
        <p className={s.empty}>{emptyText}</p>
      ) : (
        <ul className={s.list}>
          {entries.map((m) => (
            <li key={m.name} className={s.row}>
              <span className={s.name}>{m.name}</span>
              <span className={s.dot} data-status={m.status} title={m.detail ?? m.status} />
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

// ====== Git tab(v2:v2-shell-redesign；「审查」标签只有 diff，此页签独有)======

function GitTab() {
  const { t } = useI18n();
  type ZhuyeGitStatusT = import('@/utils/commands/workbench/git').ZhuyeGitStatus;
  const [status, setStatus] = useState<ZhuyeGitStatusT | null>(null);
  const [log, setLog] = useState<import('@/utils/commands/workbench/git').ZhuyeGitLogEntry[]>([]);
  useEffect(() => {
    let alive = true;
    void import('@/utils/commands/workbench/git').then((m) => {
      void m.zhuye_git_status().then((r) => { if (alive) setStatus(r); }).catch(() => undefined);
      void m.zhuye_git_log(8).then((r) => { if (alive) setLog(r); }).catch(() => undefined);
    });
    return () => { alive = false; };
  }, []);
  const empty = (key: string) => <p className={s.gitEmpty}>{key}</p>;
  if (!status) return <div data-testid="inspector-git">{empty('…')}</div>;
  if (!status.is_repo) return <div data-testid="inspector-git">{empty('—')}</div>;
  return (
    <div data-testid="inspector-git">
      <div className={s.gitBranchRow}>
        <GitBranch size={12} />
        <span className={s.gitBranchName}>{status.branch ?? '—'}</span>
        {status.upstream && (
          <span className={s.gitUpstream}>
            ↑{status.ahead} ↓{status.behind}
          </span>
        )}
      </div>
      <p className={s.gitEmpty}>{t('inspector.git.changes', { count: status.entries.length })}</p>
      {status.entries.length === 0 && <p className={s.gitEmpty}>{t('inspector.git.clean')}</p>}
      {status.entries.map((e) => (
        <div key={e.path + e.staged} className={s.gitFile}>
          <span className={s.gitPath}>{e.path}</span>
          <span className={s.gitStatusChip}>{e.status}</span>
        </div>
      ))}
      <p className={s.gitEmpty}>{t('inspector.git.commits')}</p>
      {log.map((c) => (
        <div key={c.hash} className={s.gitFile}>
          <span className={s.gitPath} style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{c.subject}</span>
          <span className={s.gitStatusChip}>{c.short_hash}</span>
        </div>
      ))}
    </div>
  );
}
