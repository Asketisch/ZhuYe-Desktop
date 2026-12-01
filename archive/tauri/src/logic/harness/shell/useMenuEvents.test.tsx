/**
 * Vitest —— 原生菜单事件消费（useMenuEvents）。
 *
 * 锁三件事：① `menu.rs` 派发的每个 menu-* 事件都有前端消费者（防再次
 * 断线）；② 事件到达时取**最新** handlers 闭包（ref 模式，防陈旧状态）；
 * ③ 卸载时解除全部订阅。
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { renderHook } from '@testing-library/react';
import { MENU_EVENT_ROUTES, useMenuEvents, type MenuEventHandlers } from './useMenuEvents';
import { listen as bridgeListen } from '@/utils/bridge';

vi.mock('@/utils/bridge', () => ({
  listen: vi.fn(async () => () => {}),
}));

const listenMock = vi.mocked(bridgeListen);
const unsub = vi.fn();

function makeHandlers(over: Partial<MenuEventHandlers> = {}): MenuEventHandlers {
  return {
    navigate: vi.fn(),
    openSettings: vi.fn(),
    toggleRail: vi.fn(),
    toggleTerminal: vi.fn(),
    cycleEffort: vi.fn(),
    cycleModel: vi.fn(),
    newSession: vi.fn(),
    interrupt: vi.fn(),
    ...over,
  };
}

/** 取某事件的注册回调。 */
function callbackFor(event: string) {
  const call = listenMock.mock.calls.find(([name]) => name === event);
  if (!call) throw new Error(`未订阅事件: ${event}`);
  return call[1] as () => void;
}

afterEach(() => {
  listenMock.mockReset();
  listenMock.mockImplementation(async () => unsub);
  unsub.mockReset();
});

describe('MENU_EVENT_ROUTES', () => {
  it('覆盖 menu.rs 派发的全部自定义菜单事件（防再次断线）', () => {
    // 与 src-tauri/src/menu.rs 的 handle_menu_event emit 名一一对应。
    const emitted = [
      'menu-about', // 由 AppShell 的 about 弹窗单独消费，不经本 hook
      'menu-check-updates',
      'menu-settings',
      'menu-cycle-model',
      'menu-cycle-reasoning',
      'menu-new-agent',
      'menu-interrupt',
      'menu-toggle-sidebar',
      'menu-toggle-terminal',
    ];
    const routed = MENU_EVENT_ROUTES.map(([event]) => event);
    for (const event of emitted) {
      if (event === 'menu-about') continue;
      expect(routed, `菜单事件 ${event} 缺前端消费者`).toContain(event);
    }
  });

  it('事件名与 handler 一一映射', () => {
    expect(MENU_EVENT_ROUTES).toEqual([
      ['menu-check-updates', 'navigate'],
      ['menu-settings', 'openSettings'],
      ['menu-toggle-sidebar', 'toggleRail'],
      ['menu-toggle-terminal', 'toggleTerminal'],
      ['menu-cycle-reasoning', 'cycleEffort'],
      ['menu-cycle-model', 'cycleModel'],
      ['menu-new-agent', 'newSession'],
      ['menu-interrupt', 'interrupt'],
    ]);
  });
});

describe('useMenuEvents', () => {
  it('每个事件各订阅一次，并触发对应 handler', async () => {
    const handlers = makeHandlers();
    renderHook(() => useMenuEvents(handlers));
    await Promise.resolve();
    expect(listenMock).toHaveBeenCalledTimes(MENU_EVENT_ROUTES.length);

    callbackFor('menu-settings')();
    callbackFor('menu-toggle-sidebar')();
    callbackFor('menu-toggle-terminal')();
    callbackFor('menu-cycle-reasoning')();
    callbackFor('menu-cycle-model')();
    callbackFor('menu-new-agent')();
    callbackFor('menu-interrupt')();
    callbackFor('menu-check-updates')();

    expect(handlers.openSettings).toHaveBeenCalledTimes(1);
    expect(handlers.toggleRail).toHaveBeenCalledTimes(1);
    expect(handlers.toggleTerminal).toHaveBeenCalledTimes(1);
    expect(handlers.cycleEffort).toHaveBeenCalledTimes(1);
    expect(handlers.cycleModel).toHaveBeenCalledTimes(1);
    expect(handlers.newSession).toHaveBeenCalledTimes(1);
    expect(handlers.interrupt).toHaveBeenCalledTimes(1);
    // check-updates → 设置页路由（挂载时自动检查完成「触发检查」语义）。
    expect(handlers.navigate).toHaveBeenCalledWith('/settings');
  });

  it('事件到达时取最新 handlers 闭包（重渲染后不调陈旧函数）', async () => {
    const first = makeHandlers({ openSettings: vi.fn() });
    const second = makeHandlers({ openSettings: vi.fn() });
    const { rerender } = renderHook(({ h }) => useMenuEvents(h), { initialProps: { h: first } });
    await Promise.resolve();
    rerender({ h: second });
    callbackFor('menu-settings')();
    expect(first.openSettings).not.toHaveBeenCalled();
    expect(second.openSettings).toHaveBeenCalledTimes(1);
    // 只订阅一次：ref 模式不随渲染重建订阅。
    expect(listenMock).toHaveBeenCalledTimes(MENU_EVENT_ROUTES.length);
  });

  it('卸载时解除全部订阅', async () => {
    const handlers = makeHandlers();
    const { unmount } = renderHook(() => useMenuEvents(handlers));
    await Promise.resolve();
    unmount();
    expect(unsub).toHaveBeenCalledTimes(MENU_EVENT_ROUTES.length);
  });

  it('单个事件订阅失败不影响其余事件', async () => {
    listenMock.mockImplementation(async (name: string) => {
      if (name === 'menu-settings') throw new Error('boom');
      return unsub;
    });
    const handlers = makeHandlers();
    renderHook(() => useMenuEvents(handlers));
    await new Promise((r) => setTimeout(r, 0));
    callbackFor('menu-interrupt')();
    expect(handlers.interrupt).toHaveBeenCalledTimes(1);
  });
});
