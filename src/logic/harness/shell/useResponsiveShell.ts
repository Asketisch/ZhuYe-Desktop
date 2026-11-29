/**
 * useResponsiveShell —— 窗口缩窄时的智能折叠（挂 ShellBinding）。
 *
 * 两侧栏全开时手动缩窗口，主区（消息流列）会被挤到不可读。本 hook 在
 * `resize` 时实测 `.main` 宽度，按「先右 dock、后左侧栏」的顺序逐级折叠；
 * 窗口拉宽后按相反顺序自动恢复（只恢复被自动收起的，手动收起的尊重用户）。
 *
 * 设计要点：
 * - **实测而非复制 CSS 常量**：dock 宽度受用户拖拽 / 宽档 / 页签类型影响，
 *   直接量 `.main` / `.inspector` 的实际宽度，对所有配置成立。
 * - **边缘触发**：只在跨过阈值时动作一次；窄区内用户手动打开 dock /
 *   手动退出 rail 后，同一窄区内自动逻辑停手（`ShellOwnership`，订阅
 *   store 变化检测），跨出窄区后复位。
 * - **滞回恢复**：主区 ≥ MAIN_MIN + HYSTERESIS 才逐级恢复，避免临界抖动。
 * - **完整视图跳过**：`dock-full` 下 `.main` 是 display:none（用户显式选择）。
 * - 一次窗口事件可能需要连续两步（先收 dock、再收侧栏），动作后布局
 *   已变化，调用方再排一帧评测即可收敛。
 *
 * 评测逻辑（`evaluateResponsive`）与 DOM 测量（`measureShell`）分离，
 * 测试直接注入宽度快照驱动 store 断言。
 */
import { useEffect } from 'react';
import { useShellUi } from '@/stores/shellUi';

/** 主区（消息流列）可用宽度下限：低于即开始逐级折叠。 */
export const MAIN_MIN = 520;
/** 恢复滞回量：主区宽过 MAIN_MIN + HYSTERESIS 才逐级恢复。 */
export const HYSTERESIS = 48;
/** 侧栏展开宽度（tokens.css `--workspace-sidebar-width`）。 */
export const SIDEBAR_WIDTH = 258;
/** 侧栏 rail 态宽度（harness.css `.app.rail` 首列）。 */
export const RAIL_WIDTH = 52;

/** 一次评测所需的实测宽度快照（DOM 无关，测试可注入）。 */
export interface ShellMeasure {
  /** 主区当前实际宽度。 */
  main: number;
  /** 右 dock 当前实际宽度（收起时为 0）。 */
  dock: number;
  /** 侧栏当前实际宽度（rail 态为 RAIL_WIDTH）。 */
  sidebar: number;
}

/** 本轮窄区内用户的手动选择（自动逻辑停手标记，由 hook 持有并复位）。 */
export interface ShellOwnership {
  /** 用户在窄区内手动打开过 dock。 */
  dock: boolean;
  /** 用户在窄区内手动退出过 rail。 */
  rail: boolean;
}

/** 从壳层 DOM 实测三列宽度；主列未占位（完整视图 / 未挂载）返回 null。 */
export function measureShell(): ShellMeasure | null {
  const widthOf = (selector: string): number =>
    document.querySelector(selector)?.getBoundingClientRect().width ?? 0;
  const main = widthOf('.main');
  if (main === 0) return null;
  const ui = useShellUi.getState();
  return {
    main,
    dock: ui.dockOpen ? widthOf('.inspector') : 0,
    sidebar: widthOf('.sidebar') || (ui.rail ? RAIL_WIDTH : SIDEBAR_WIDTH),
  };
}

/**
 * 按实测宽度执行至多一步折叠 / 恢复，返回是否发生了动作（发生动作后
 * 布局已变化，调用方应再排一帧评测）。
 *
 * 进入宽区时会复位 `owned`（手动停手标记只在同一窄区内生效）。
 */
export function evaluateResponsive(m: ShellMeasure | null, owned: ShellOwnership): boolean {
  const ui = useShellUi.getState();
  if (ui.dockFullView || m === null) return false;

  // 宽区（带滞回）：复位手动停手标记，先展开侧栏再展开 dock（与折叠相反）。
  if (m.main >= MAIN_MIN + HYSTERESIS) {
    owned.dock = false;
    owned.rail = false;
    if (ui.autoRailCollapsed) {
      restoreRail();
      return true;
    }
    if (ui.autoDockCollapsed) {
      restoreDock();
      return true;
    }
    return false;
  }

  if (m.main < MAIN_MIN) {
    // 第一级：收右 dock（标签页保留；用户窄区内手动打开过则停手）。
    if (ui.dockOpen && !ui.autoDockCollapsed && !owned.dock) {
      collapseDock();
      return true;
    }
    // 第二级：dock 收了（本帧实测已是收起后布局）仍不足 → 把左侧栏收进
    // rail（换回 258-52=206px）。极端窄窗下多一列可读宽度总是值得的。
    if (!ui.dockOpen && !ui.rail) {
      if (owned.rail) return false;
      collapseRail();
      return true;
    }
  }
  return false;
}

/** 收起右 dock（标签页原样保留；dockOpen 落盘 false —— 与手动收起同口径）。 */
function collapseDock(): void {
  const ui = useShellUi.getState();
  if (!ui.dockOpen || ui.autoDockCollapsed) return;
  ui.setDockOpen(false);
  ui.setAutoCollapse({ dock: true });
}

/** 重新展开曾被自动收起的 dock（复用手动展开路径：空标签页补「新标签页」）。 */
function restoreDock(): void {
  const ui = useShellUi.getState();
  if (!ui.autoDockCollapsed) return;
  ui.setAutoCollapse({ dock: false });
  ui.setDockOpen(true);
}

/** 把左侧栏收进 rail（持久化 rail 态）。 */
function collapseRail(): void {
  const ui = useShellUi.getState();
  if (ui.rail || ui.autoRailCollapsed) return;
  ui.setRail(true);
  ui.setAutoCollapse({ rail: true });
}

/** 把曾被自动收进的侧栏展开回原样。 */
function restoreRail(): void {
  const ui = useShellUi.getState();
  if (!ui.autoRailCollapsed) return;
  ui.setRail(false);
  ui.setAutoCollapse({ rail: false });
}

export function useResponsiveShell(): void {
  useEffect(() => {
    let frame: number | null = null;
    const owned: ShellOwnership = { dock: false, rail: false };

    const schedule = () => {
      if (frame != null) return;
      frame = requestAnimationFrame(() => {
        frame = null;
        if (evaluateResponsive(measureShell(), owned)) schedule();
      });
    };

    // 窄区内用户手动开合检测：dock 展开 / 侧栏退出 rail 的瞬间主区仍低于
    // 下限，视为用户在窄区内的主动选择 —— 本轮窄区内自动逻辑停手。
    // 自动恢复只发生在宽区（≥ MAIN_MIN + HYSTERESIS），不会误标。
    const unsubscribe = useShellUi.subscribe((state, prev) => {
      const m = measureShell();
      if (m === null) return;
      const narrow = m.main < MAIN_MIN;
      // 手动打开 dock（窄区内）→ 停手 + 清自动标记(用户接管)。
      if (state.dockOpen && !prev.dockOpen && narrow) {
        owned.dock = true;
        useShellUi.getState().setAutoCollapse({ dock: false });
      }
      // 手动退出 rail（窄区内）→ 停手 + 清自动标记(用户接管)。
      if (!state.rail && prev.rail && narrow) {
        owned.rail = true;
        useShellUi.getState().setAutoCollapse({ rail: false });
      }
      // 手动收起 dock / 手动收进 rail → 同样视为用户接管,不再自动恢复。
      if (!state.dockOpen && prev.dockOpen && narrow && state.autoDockCollapsed) {
        useShellUi.getState().setAutoCollapse({ dock: false });
      }
      if (state.rail && !prev.rail && narrow && state.autoRailCollapsed) {
        useShellUi.getState().setAutoCollapse({ rail: false });
      }
    });

    const onResize = () => schedule();
    window.addEventListener('resize', onResize);
    // 首帧评估：从 localStorage 恢复的开合在小窗口下也要立即收敛。
    schedule();

    return () => {
      window.removeEventListener('resize', onResize);
      unsubscribe();
      if (frame != null) cancelAnimationFrame(frame);
    };
  }, []);
}
