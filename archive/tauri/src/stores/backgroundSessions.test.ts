/**
 * src/stores/backgroundSessions.test.ts —— 后台会话注册表(v1.x 后台持续运行)。
 *
 * 锁定三个契约:
 * 1. ingest 复用主 reducer:后台事件驱动 running / pending 投影,形状与
 *    主 store 的 pending* 字段一致(审批/提问/plan 不漂移);
 * 2. demote 把前台在飞投影(turns + 待确认交互)播种进后台 scratch,
 *    mergePendingInto 在切回时与回放历史**按 turn id 并集合并**后注回
 *    主 store —— gate 请求不落 rollout、在飞回合的 assistant 消息也要
 *    等回合结束才落盘,两者都只能靠内存投影跨会话切换存活;
 * 3. demote 播种切走时的运行态(turn_started 是前台事件,降级后的
 *    后台通道不会重发),后续 turn 收尾事件把它拉回 false。
 *
 * 并集合并契约(回归):回放历史是基,scratch 只补在飞 delta / 未落盘
 * 新轮 —— scratch 从空初始化(空闲切走后引擎自续)时不得用只含新轮的
 * 投影整表覆盖回放历史(切回后整段历史消失的最严重形态)。
 */
import { beforeEach, describe, expect, it } from 'vitest';
import { __resetBackgroundScratchesForTests, useBackgroundSessions } from './backgroundSessions';
import { useAgentStore } from './agentStore';
import type { ZhuyeEvent } from '@/types/protocol';

function ev(id: string, msg: Record<string, unknown>): ZhuyeEvent {
  return { id, msg } as unknown as ZhuyeEvent;
}

const SESSION_A = 'sess-bg-a';
const SESSION_B = 'sess-bg-b';

/** 构造一份「前台在飞」的投影(在飞 turn + 已产出的助手输出)。 */
function foregroundProjection() {
  return {
    turns: [
      {
        id: 't-live',
        items: [
          { kind: 'user_text' as const, text: '跑起来' },
          { kind: 'assistant_text' as const, text: '正在做' },
        ],
        status: 'streaming' as const,
      },
    ],
    pendingApprovals: [],
    pendingQuestions: [],
    pendingAskUser: [],
    pendingPlan: null,
  };
}

beforeEach(() => {
  __resetBackgroundScratchesForTests();
  useBackgroundSessions.setState({ sessions: {} });
  useAgentStore.getState().reset();
});

describe('backgroundSessions — ingest 复用主 reducer', () => {
  it('turn_started → running=true;turn_complete → running=false', () => {
    const { ingest } = useBackgroundSessions.getState();
    ingest(SESSION_A, ev('t1', { type: 'turn_started' }));
    expect(useBackgroundSessions.getState().sessions[SESSION_A]).toMatchObject({
      running: true,
      pendingCount: 0,
    });
    ingest(SESSION_A, ev('t1', { type: 'turn_complete', usage: {}, status: 'done' }));
    expect(useBackgroundSessions.getState().sessions[SESSION_A]?.running).toBe(false);
  });

  it('审批请求累积 pending(形状 = 主 store PendingApproval),收尾轮清掉本轮 pending', () => {
    const { ingest } = useBackgroundSessions.getState();
    ingest(SESSION_A, ev('t1', { type: 'turn_started' }));
    ingest(
      SESSION_A,
      ev('t1', {
        type: 'approval_request',
        request_id: 'req-1',
        kind: { type: 'tool', tool_name: 'Bash', args: { cmd: 'ls' } },
        risk: 'medium',
      }),
    );
    const snapshot = useBackgroundSessions.getState().sessions[SESSION_A];
    expect(snapshot?.pendingCount).toBe(1);
    expect(snapshot?.pending.approvals[0]).toMatchObject({
      id: 'req-1',
      kind: 'tool',
      toolName: 'Bash',
      turnId: 't1',
    });
    // turn 收尾清 pending(reducer 既有语义经复用自动成立)。
    ingest(SESSION_A, ev('t1', { type: 'turn_complete', usage: {}, status: 'done' }));
    expect(useBackgroundSessions.getState().sessions[SESSION_A]?.pendingCount).toBe(0);
  });

  it('plan 请求进 pending.plan;各会话投影互不串线', () => {
    const { ingest } = useBackgroundSessions.getState();
    ingest(SESSION_A, ev('t1', { type: 'plan_ready', plan_id: 'p1', markdown: '# plan' }));
    ingest(
      SESSION_B,
      ev('t2', {
        type: 'approval_request',
        request_id: 'req-2',
        kind: { type: 'hook', hook_name: 'gate' },
      }),
    );
    const sessions = useBackgroundSessions.getState().sessions;
    expect(sessions[SESSION_A]?.pending.plan?.id).toBe('p1');
    expect(sessions[SESSION_A]?.pending.approvals).toHaveLength(0);
    expect(sessions[SESSION_B]?.pending.approvals).toHaveLength(1);
    expect(sessions[SESSION_B]?.pending.plan).toBeNull();
  });
});

describe('backgroundSessions — demote / mergePendingInto', () => {
  it('demote 播种运行态;mergePendingInto 注回主 store 并清除条目', () => {
    const { demote, ingest, mergePendingInto } = useBackgroundSessions.getState();
    // 用户在会话 A 跑着 turn 时切走 → 播种前台投影。
    demote(SESSION_A, foregroundProjection());
    expect(useBackgroundSessions.getState().sessions[SESSION_A]?.running).toBe(true);
    // 后台积攒一个审批请求。
    ingest(
      SESSION_A,
      ev('t9', {
        type: 'approval_request',
        request_id: 'req-9',
        kind: { type: 'tool', tool_name: 'Edit', args: {} },
      }),
    );
    // 切回 A:水合后合并 → 主 store 拿到 pending,条目清除。
    mergePendingInto(SESSION_A);
    expect(useAgentStore.getState().pendingApprovals.map((a) => a.id)).toEqual(['req-9']);
    expect(useBackgroundSessions.getState().sessions[SESSION_A]).toBeUndefined();
  });

  it('demote 播种的在飞历史在切回时回到主 store(rollout 尚未落盘 assistant 消息)', () => {
    const { demote, mergePendingInto } = useBackgroundSessions.getState();
    demote(SESSION_A, foregroundProjection());
    // 切回时先按 rollout 水合(此处模拟:历史为空 —— 回合未结束,
    // assistant 消息还没落盘),再由后台投影覆盖。
    useAgentStore.setState({ turns: [] });
    mergePendingInto(SESSION_A);
    const turns = useAgentStore.getState().turns;
    expect(turns).toHaveLength(1);
    expect(turns[0].status).toBe('streaming');
    expect(turns[0].items).toEqual([
      { kind: 'user_text', text: '跑起来' },
      { kind: 'assistant_text', text: '正在做' },
    ]);
    // 运行态随之恢复 → 停止按钮重新可用。
    expect(useAgentStore.getState().turns.some((turn) => turn.status === 'streaming')).toBe(true);
  });

  it('demote 播种的待审批 plan 在切回时回到主 store(审批框自动重弹)', () => {
    const { demote, mergePendingInto } = useBackgroundSessions.getState();
    demote(SESSION_A, {
      ...foregroundProjection(),
      pendingPlan: {
        id: 'p1',
        kind: 'ready',
        payload: { type: 'plan_ready', plan_id: 'p1', markdown: '# plan' },
        turnId: 't-live',
      },
    });
    expect(useBackgroundSessions.getState().sessions[SESSION_A]?.pendingCount).toBe(1);
    useAgentStore.setState({ pendingPlan: null });
    mergePendingInto(SESSION_A);
    expect(useAgentStore.getState().pendingPlan?.id).toBe('p1');
  });

  it('mergePendingInto 对无条目会话是 no-op(不动主 store pending)', () => {
    useAgentStore.setState({ pendingApprovals: [] });
    useBackgroundSessions.getState().mergePendingInto('sess-missing');
    expect(useAgentStore.getState().pendingApprovals).toEqual([]);
  });

  it('clearSession 清投影(会话删除路径)', () => {
    useBackgroundSessions.getState().demote(SESSION_A, foregroundProjection());
    useBackgroundSessions.getState().clearSession(SESSION_A);
    expect(useBackgroundSessions.getState().sessions[SESSION_A]).toBeUndefined();
  });

  it('并集合并：回放历史为基 + 后台新轮补充,不再整表覆盖', () => {
    // 切回 A:已按 rollout 水合出两轮历史。
    const replayed = [
      { id: 't-old-1', items: [{ kind: 'user_text' as const, text: 'old-1' }], status: 'done' as const },
      { id: 't-old-2', items: [{ kind: 'user_text' as const, text: 'old-2' }], status: 'done' as const },
    ];
    useAgentStore.setState({ turns: replayed as never });
    // 后台期间 scratch 从空初始化(空闲切走 → 引擎自续),只积攒了新轮。
    useBackgroundSessions.getState().ingest(SESSION_A, ev('t-new', { type: 'turn_started' }));
    useBackgroundSessions.getState().ingest(SESSION_A, ev('t-new', { type: 'agent_message_delta', delta: 'live' }));
    useBackgroundSessions.getState().mergePendingInto(SESSION_A);
    const turns = useAgentStore.getState().turns;
    // 旧实现「scratch 非空即整表覆盖」这里会只剩 t-new —— 整段历史消失。
    expect(turns.map((t) => t.id)).toEqual(['t-old-1', 't-old-2', 't-new']);
    expect(turns[0].status).toBe('done');
  });

  it('并集合并同 id 轮取 items 更鲜的一份(后台 delta 不丢)', () => {
    const base = [
      { id: 't-live', items: [{ kind: 'user_text' as const, text: 'u' }], status: 'streaming' as const },
    ];
    useAgentStore.setState({ turns: base as never });
    const { demote, ingest, mergePendingInto } = useBackgroundSessions.getState();
    demote(SESSION_A, {
      turns: base as never,
      pendingApprovals: [],
      pendingQuestions: [],
      pendingAskUser: [],
      pendingPlan: null,
    });
    // 后台期间又流出一条 delta(scratch 的 items 更多更鲜)。
    ingest(SESSION_A, ev('t-live', { type: 'agent_message_delta', delta: 'more' }));
    mergePendingInto(SESSION_A);
    const turn = useAgentStore.getState().turns.find((t) => t.id === 't-live');
    expect(turn?.items.length).toBeGreaterThan(base[0].items.length);
  });

  it('并集合并按 rolloutId 去重（Submission.id 与 TurnId 不同时切回不重复渲染同一轮）', () => {
    // 切走前：前台以 Submission.id 建轮并携带 turn_started 给出的 rolloutId。
    const { demote, ingest, mergePendingInto } = useBackgroundSessions.getState();
    demote(SESSION_A, {
      turns: [
        {
          id: 'sub-uuid-1',
          rolloutId: 'turn-uuid-1',
          items: [
            { kind: 'user_text', text: 'window-tool-write-test' },
            { kind: 'tool_call', toolName: 'bash', argsSummary: 'ls', callId: 'c1', status: 'running' },
          ],
          status: 'streaming',
        },
      ],
      pendingApprovals: [],
      pendingQuestions: [],
      pendingAskUser: [],
      pendingPlan: null,
    });
    // 切回后：rollout 以引擎 TurnId（turn-uuid-1）落盘回放；同时此前已有一轮更早历史。
    useAgentStore.setState({
      turns: [
        { id: 'turn-uuid-0', items: [{ kind: 'user_text', text: 'earlier' }], status: 'done' },
        {
          id: 'turn-uuid-1',
          items: [
            { kind: 'user_text', text: 'window-tool-write-test' },
            { kind: 'tool_call', toolName: 'bash', argsSummary: 'ls', callId: 'c1', status: 'done' },
          ],
          status: 'done',
        },
      ] as never,
    });
    ingest(SESSION_A, ev('sub-uuid-1', { type: 'agent_message_delta', delta: 'resumed' }));
    mergePendingInto(SESSION_A);
    const turns = useAgentStore.getState().turns;
    // 必须只保留两轮且顺序不漂移，且恢复后的该轮保留 Submission.id 以承接后续在飞事件。
    expect(turns).toHaveLength(2);
    expect(turns.map((t) => t.id)).toEqual(['turn-uuid-0', 'sub-uuid-1']);
    expect(turns[1].rolloutId).toBe('turn-uuid-1');
    expect(turns[1].status).toBe('streaming');
  });
});
