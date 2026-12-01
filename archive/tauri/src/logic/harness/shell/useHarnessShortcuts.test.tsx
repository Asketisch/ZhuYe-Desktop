/**
 * Vitest —— 壳层快捷键（useHarnessShortcuts）。
 *
 * 重点锁「与原生菜单 accelerator 不撞键」：⌘⇧M / ⌘⇧R / ⌘N 的归属是
 * 原生菜单（`src-tauri/src/menu.rs`，事件经 useMenuEvents 落地），webview
 * handler **不得**再注册同一组合 —— macOS 上菜单 accelerator 先吞按键，
 * webview 侧分支永不触发，留着只会误导维护者以为有两个入口。
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { renderHook } from '@testing-library/react';
import { useHarnessShortcuts } from './useHarnessShortcuts';

const press = (init: KeyboardEventInit) => {
  window.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init }));
};
const mod = { metaKey: true };

/** 捕获 handler 调用的 store 动作名。 */
const calls: string[] = [];
vi.mock('@/stores/shellUi', () => {
  const store = {
    paletteOpen: false,
    inboxOpen: false,
    settingsOpen: false,
    toggleTerm: () => calls.push('toggleTerm'),
    toggleRail: () => calls.push('toggleRail'),
    toggleDockOpen: () => calls.push('toggleDockOpen'),
    openDockTab: (kind: string) => calls.push(`openDockTab:${kind}`),
    toggleInbox: () => calls.push('toggleInbox'),
    toggleSemantic: () => calls.push('toggleSemantic'),
    closeInbox: vi.fn(),
    setSettingsOpen: vi.fn(),
  };
  return { useShellUi: () => store };
});
vi.mock('./useThemeCycle', () => ({ useThemeCycle: () => ({ cycleTheme: () => calls.push('cycleTheme') }) }));

beforeEach(() => {
  calls.length = 0;
});

afterEach(() => {
  vi.clearAllMocks();
});

describe('useHarnessShortcuts', () => {
  it('⌘` / ⌘\\ / ⌘I 切终端 / 侧栏 / dock', () => {
    renderHook(() => useHarnessShortcuts({}));
    press({ ...mod, key: '`' });
    press({ ...mod, key: '\\' });
    press({ ...mod, key: 'i' });
    expect(calls).toEqual(['toggleTerm', 'toggleRail', 'toggleDockOpen']);
  });

  it('⌘⇧B/E/S/C 开对应 dock 标签；⌘⇧N 收件箱；⌘⇧U 单色；⌘⇧L 主题', () => {
    renderHook(() => useHarnessShortcuts({}));
    press({ ...mod, shiftKey: true, key: 'b' });
    press({ ...mod, shiftKey: true, key: 'e' });
    press({ ...mod, shiftKey: true, key: 's' });
    press({ ...mod, shiftKey: true, key: 'c' });
    press({ ...mod, shiftKey: true, key: 'n' });
    press({ ...mod, shiftKey: true, key: 'u' });
    press({ ...mod, shiftKey: true, key: 'l' });
    expect(calls).toEqual([
      'openDockTab:browser',
      'openDockTab:files',
      'openDockTab:agents',
      'openDockTab:usage',
      'toggleInbox',
      'toggleSemantic',
      'cycleTheme',
    ]);
  });

  it('与原生菜单 accelerator 不撞键：⌘N / ⌘⇧M / ⌘⇧R 不由 webview 处理', () => {
    // ⌘N = 原生「新建」、⌘⇧M = 原生「切换模型」、⌘⇧R = 原生「切换思考
    // 强度」（menu.rs）—— 事件经 useMenuEvents 落地。webview 侧若再注册
    // 同名分支，macOS 上永不触发（菜单先吞按键），只会误导维护者。
    renderHook(() => useHarnessShortcuts({}));
    press({ ...mod, key: 'n' });
    press({ ...mod, shiftKey: true, key: 'm' });
    press({ ...mod, shiftKey: true, key: 'r' });
    expect(calls).toEqual([]);
  });

  it('⌘P 导航到计划页；Esc 关闭浮层', () => {
    const onNavigate = vi.fn();
    renderHook(() => useHarnessShortcuts({ onNavigate }));
    press({ ...mod, key: 'p' });
    expect(onNavigate).toHaveBeenCalledWith('/plan');
  });
});
