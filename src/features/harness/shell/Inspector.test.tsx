/**
 * Inspector —— v2.1 去重瘦身后的渲染测试。
 *
 * 验证：
 *   - 页签只剩「概览 / Git」（文件 / 改动子页签已随去重移除）
 *   - 概览：上下文仪表 + 压缩聚合统计 + 待处理 + Todo，不再渲染 Token
 *     用量 / 会话指标 / 子代理区块（已归用量 / 子代理标签）
 *   - Git 页签：分支 / 变更 / 最近提交
 *
 * 仿 AppShell.test.tsx 模式：QueryClient 包裹 + resetMockInvoke + store.setState。
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, cleanup, waitFor, screen } from '@testing-library/react';
import { QueryClientProvider } from '@tanstack/react-query';
import { Inspector } from '@/features/harness/shell/Inspector';
import { useAgentStore } from '@/stores/agentStore';
import { useShellUi } from '@/stores/shellUi';
import { resetMockInvoke, createTestQueryClient, mockInvoke } from '@/test/setup.tsx';

vi.mock('@tanstack/react-router', async () => {
  const actual = await vi.importActual<typeof import('@tanstack/react-router')>('@tanstack/react-router');
  return { ...actual, Outlet: () => null, Link: () => null, useNavigate: () => () => {} };
});

function wrap(node: React.ReactNode) {
  return <QueryClientProvider client={createTestQueryClient()}>{node}</QueryClientProvider>;
}

describe('Inspector — 去重后的概览', () => {
  beforeEach(() => {
    resetMockInvoke();
    useAgentStore.getState().reset();
    useShellUi.setState({ inspectorTab: 'overview' });
  });
  afterEach(() => cleanup());

  it('页签只剩概览与 Git，默认选中概览', () => {
    render(wrap(<Inspector />));
    expect(screen.getByTestId('inspector-tab-overview').getAttribute('aria-selected')).toBe('true');
    expect(screen.getByTestId('inspector-tab-git')).toBeDefined();
    expect(screen.queryByTestId('inspector-tab-files')).toBeNull();
    expect(screen.queryByTestId('inspector-tab-changes')).toBeNull();
  });

  it('概览渲染上下文仪表（占比 + 阈值线）', () => {
    useAgentStore.setState({
      tokens: { input: 300, output: 120, cached: 0, cacheWrite: 0, total: 420, cost: null, sessionCost: 0 },
      contextWindowSize: 1000,
    } as never);
    render(wrap(<Inspector />));
    // 上下文仪表：420/1000 → 42%。
    expect(screen.getByTestId('inspector-context-gauge').textContent).toContain('42%');
  });

  it('不再渲染与用量 / 子代理标签重复的区块', () => {
    useAgentStore.setState({
      tokens: {
        input: 1200, output: 300, cached: 200, cacheWrite: 500, total: 1500,
        provider: 'anthropic', credentialLabel: 'main-key', cost: null, sessionCost: 0,
      },
      subagents: {
        feed: [{ id: 'f1', role: 'explorer', text: 'scanning', kind: 'tool_begin', childId: 'c1' }],
        lastStatus: null,
      },
    } as never);
    render(wrap(<Inspector />));
    const text = document.body.textContent ?? '';
    // Token 用量节已移除（数值只归用量标签）。
    expect(text).not.toContain('Token usage');
    expect(text).not.toContain('anthropic');
    expect(screen.queryByTestId('inspector-token-composition')).toBeNull();
    expect(screen.queryByTestId('inspector-turn-count')).toBeNull();
    // 子代理 feed 已移除（归子代理标签）。
    expect(screen.queryByTestId('inspector-subagents')).toBeNull();
    expect(screen.queryByTestId('inspector-subagents-feed')).toBeNull();
  });

  it('概览显示压缩聚合统计与最近一次摘要 tooltip', () => {
    useAgentStore.setState({
      compactions: {
        count: 2,
        removedMessages: 3,
        tokensSaved: 2387,
        last: 'smart_prune: 0 msgs (7731 → 5344 tokens)',
        records: [
          {
            strategy: 'smart_prune',
            removedMessages: 3,
            beforeTokens: 7731,
            afterTokens: 5344,
            tokensSaved: 2387,
            at: 1_700_000_000_000,
          },
        ],
      },
    } as never);
    render(wrap(<Inspector />));

    const stats = screen.getByTestId('inspector-compactions');
    expect(stats.textContent).toContain('Context compactions');
    expect(stats.textContent).toContain('2');
    expect(stats.textContent).toContain('2,387'); // 压缩节省 tokens
    expect(stats.getAttribute('title')).toBe('smart_prune: 0 msgs (7731 → 5344 tokens)');
  });

  it('无压缩时不渲染压缩统计块', () => {
    render(wrap(<Inspector />));
    expect(screen.queryByTestId('inspector-compactions')).toBeNull();
  });
});

describe('Inspector — Git 页签（独有信息，审查标签只有 diff）', () => {
  beforeEach(() => {
    resetMockInvoke();
    useAgentStore.getState().reset();
    useShellUi.setState({ inspectorTab: 'git' });
  });
  afterEach(() => cleanup());

  it('渲染分支、变更列表与最近提交', async () => {
    mockInvoke('zhuye_git_status', async () => ({
      branch: 'main',
      upstream: 'origin/main',
      ahead: 2,
      behind: 1,
      is_repo: true,
      raw: '',
      entries: [{ path: 'src/a.rs', status: 'M', staged: false, old_path: null }],
    }));
    mockInvoke('zhuye_git_log', async () => [
      { hash: 'abc123def456', short_hash: 'abc123d', subject: 'feat: initial', author: 'dev', at: 0 },
    ]);
    render(wrap(<Inspector />));
    await waitFor(() => {
      const el = screen.getByTestId('inspector-git');
      expect(el.textContent).toContain('main');
      expect(el.textContent).toContain('src/a.rs');
      expect(el.textContent).toContain('feat: initial');
    });
  });

  it('非 git 仓库显示空态', async () => {
    mockInvoke('zhuye_git_status', async () => ({
      branch: null, upstream: null, ahead: 0, behind: 0, is_repo: false, raw: '', entries: [],
    }));
    render(wrap(<Inspector />));
    await waitFor(() => {
      expect(screen.getByTestId('inspector-git').textContent).toBe('—');
    });
  });
});

// ===========================================================================
// agent 的 todo 清单（来自 `TodoWrite` 工具输出元数据）
// ===========================================================================

describe('Inspector — todo 清单', () => {
  beforeEach(() => {
    resetMockInvoke();
    useAgentStore.getState().reset();
    // 页签真源在 shellUi（前一用例可能切走），回到概览。
    useShellUi.setState({ inspectorTab: 'overview' });
  });
  afterEach(() => cleanup());

  it('清单为空时不渲染面板', () => {
    render(wrap(<Inspector />));
    expect(screen.queryByTestId('inspector-todos')).toBeNull();
  });

  it('渲染清单条目与完成数徽标', () => {
    useAgentStore.setState({
      todos: [
        { content: 'design schema', status: 'in_progress', active_form: 'Designing' },
        { content: 'write tests', status: 'completed', active_form: null },
        { content: 'ship it', status: 'pending', active_form: null },
      ],
    } as never);
    render(wrap(<Inspector />));

    const panel = screen.getByTestId('inspector-todos');
    expect(panel.textContent).toContain('design schema');
    expect(panel.textContent).toContain('write tests');
    expect(panel.textContent).toContain('ship it');
    // 完成数 / 总数
    expect(panel.textContent).toContain('1 / 3');
  });
});
