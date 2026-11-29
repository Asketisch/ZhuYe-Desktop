/**
 * useResponsiveShell 的评测逻辑测试。
 *
 * `evaluateResponsive` 与 DOM 解耦（注入 ShellMeasure 快照），直接对真实
 * store 断言折叠顺序 / 滞回 / 用户手动停手标记。DOM 测量与 resize 监听
 * 不在本测试范围（jsdom 无布局）。
 */
import { beforeEach, describe, expect, it } from 'vitest';
import { useShellUi } from '@/stores/shellUi';
import {
  evaluateResponsive,
  HYSTERESIS,
  MAIN_MIN,
  SIDEBAR_WIDTH,
  type ShellMeasure,
  type ShellOwnership,
} from './useResponsiveShell';

/** 构造宽度快照：dock 开合状态从 store 读取保持一致。 */
function measure(main: number, dock: number, sidebar = SIDEBAR_WIDTH): ShellMeasure {
  return { main, dock, sidebar };
}

function freshOwnership(): ShellOwnership {
  return { dock: false, rail: false };
}

describe('evaluateResponsive · 折叠', () => {
  beforeEach(() => {
    useShellUi.setState({
      dockOpen: false,
      rail: false,
      dockFullView: false,
      autoDockCollapsed: false,
      autoRailCollapsed: false,
    });
  });

  it('宽区无动作', () => {
    useShellUi.setState({ dockOpen: true });
    const owned = freshOwnership();
    expect(evaluateResponsive(measure(1400, 400), owned)).toBe(false);
    expect(useShellUi.getState().dockOpen).toBe(true);
  });

  it('完整视图跳过（.main display:none 是显式选择）', () => {
    useShellUi.setState({ dockOpen: true, dockFullView: true });
    expect(evaluateResponsive(null, freshOwnership())).toBe(false);
    expect(useShellUi.getState().dockOpen).toBe(true);
  });

  it('主区不足先收右 dock（标签页保留）', () => {
    useShellUi.setState({ dockOpen: true });
    expect(evaluateResponsive(measure(400, 400), freshOwnership())).toBe(true);
    const s = useShellUi.getState();
    expect(s.dockOpen).toBe(false);
    expect(s.autoDockCollapsed).toBe(true);
    expect(s.dockTabs.length).toBeGreaterThan(0);
  });

  it('dock 收起后仍不足再收侧栏进 rail', () => {
    useShellUi.setState({ dockOpen: false, autoDockCollapsed: true });
    expect(evaluateResponsive(measure(400, 0), freshOwnership())).toBe(true);
    const s = useShellUi.getState();
    expect(s.rail).toBe(true);
    expect(s.autoRailCollapsed).toBe(true);
  });

  it('dock 收起后宽度足够则不动侧栏', () => {
    // 收 dock 前主区 400 + dock 400；收 dock 后主区落在滞回带（520~568）
    // 内：不折叠也不恢复，侧栏保持不动。
    useShellUi.setState({ dockOpen: false, autoDockCollapsed: true });
    expect(evaluateResponsive(measure(MAIN_MIN + 10, 0), freshOwnership())).toBe(false);
    expect(useShellUi.getState().rail).toBe(false);
  });

  it('用户窄区内手动打开过 dock 则停手', () => {
    useShellUi.setState({ dockOpen: true });
    const owned = freshOwnership();
    owned.dock = true;
    expect(evaluateResponsive(measure(400, 400), owned)).toBe(false);
    expect(useShellUi.getState().dockOpen).toBe(true);
  });

  it('用户窄区内手动退出过 rail 则停手', () => {
    useShellUi.setState({ dockOpen: false, autoDockCollapsed: true });
    const owned = freshOwnership();
    owned.rail = true;
    expect(evaluateResponsive(measure(400, 0), owned)).toBe(false);
    expect(useShellUi.getState().rail).toBe(false);
  });
});

describe('evaluateResponsive · 恢复', () => {
  beforeEach(() => {
    useShellUi.setState({
      dockOpen: false,
      rail: false,
      dockFullView: false,
      autoDockCollapsed: true,
      autoRailCollapsed: true,
    });
  });

  it('滞回带内不恢复', () => {
    expect(evaluateResponsive(measure(MAIN_MIN + HYSTERESIS - 1, 0, 52), freshOwnership())).toBe(false);
    expect(useShellUi.getState().autoRailCollapsed).toBe(true);
  });

  it('先恢复侧栏再恢复 dock（与折叠顺序相反）', () => {
    const owned = freshOwnership();
    expect(evaluateResponsive(measure(1400, 0, 52), owned)).toBe(true);
    expect(useShellUi.getState().rail).toBe(false);
    expect(useShellUi.getState().autoRailCollapsed).toBe(false);
    // 同一宽区再评测一轮才恢复 dock。
    expect(evaluateResponsive(measure(1400, 0), owned)).toBe(true);
    expect(useShellUi.getState().dockOpen).toBe(true);
    expect(useShellUi.getState().autoDockCollapsed).toBe(false);
  });

  it('进入宽区复位用户停手标记', () => {
    const owned = freshOwnership();
    owned.dock = true;
    owned.rail = true;
    evaluateResponsive(measure(1400, 0, 52), owned);
    expect(owned.dock).toBe(false);
    expect(owned.rail).toBe(false);
  });
});
