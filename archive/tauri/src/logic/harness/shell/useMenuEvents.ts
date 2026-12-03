/**
 * 原生菜单事件 → 前端动作。
 *
 * 后端 `menu.rs` 把菜单点击（含菜单 accelerator ⌘, / ⌘⇧M 等）emit 成
 * `menu-<kebab>` 事件。此前只有 check-updates 有消费者，「编写器」与
 * 「显示」菜单的全部条目按了没反应（菜单 accelerator 还会吞掉按键，
 * webview 侧的同名快捷键永不触发）。
 *
 * 现在全部菜单事件都在此落地，动作与 webview 快捷键 handler
 * （`useHarnessShortcuts`）调**同一批函数**，保证两路入口语义一致。
 * 依赖以 handlers 对象注入（与 useHarnessShortcuts 同构），便于单测。
 *
 * handlers 经 ref 透传：订阅只建一次，事件到达时取**最新**闭包
 * （handlers 每次渲染都是新对象，直接进闭包会调到过期状态）。
 */
import { useEffect, useRef } from 'react';
import { listen } from '@/utils/bridge';

export interface MenuEventHandlers {
  /** 导航到路由（check-updates → 设置页，由挂载时的自动检查完成触发）。 */
  navigate: (to: string) => void;
  /** 打开设置弹窗（⌘,）。 */
  openSettings: () => void;
  /** 侧栏 rail 开合（⌘B）。 */
  toggleRail: () => void;
  /** 底部终端开合（⌘`）。 */
  toggleTerminal: () => void;
  /** 思考强度循环到下一档（⌘⇧R）。 */
  cycleEffort: () => void;
  /** 模型循环到下一个（⌘⇧M）。 */
  cycleModel: () => void;
  /** 新会话（⌘N）。 */
  newSession: () => void;
  /** 中断当前回合（⌘⇧I）。 */
  interrupt: () => void;
}

/** 事件名 → handler 的映射表（单一事实源，测试据此核对覆盖面）。 */
export const MENU_EVENT_ROUTES: ReadonlyArray<readonly [event: string, handler: keyof MenuEventHandlers]> = [
  ['menu-check-updates', 'navigate'],
  ['menu-settings', 'openSettings'],
  ['menu-toggle-sidebar', 'toggleRail'],
  ['menu-toggle-terminal', 'toggleTerminal'],
  ['menu-cycle-reasoning', 'cycleEffort'],
  ['menu-cycle-model', 'cycleModel'],
  ['menu-new-agent', 'newSession'],
  ['menu-interrupt', 'interrupt'],
];

export function useMenuEvents(handlers: MenuEventHandlers): void {
  // 每次渲染同步到 ref；effect 内只读 ref.current。
  const ref = useRef(handlers);
  ref.current = handlers;

  useEffect(() => {
    const unlisteners: Array<() => void> = [];
    let cancelled = false;
    for (const [event, handler] of MENU_EVENT_ROUTES) {
      listen(event, () => {
        const current = ref.current;
        if (handler === 'navigate') current.navigate('/settings');
        else current[handler]();
      }).then((un) => {
        if (cancelled) un();
        else unlisteners.push(un);
      }).catch(() => {
        // 监听失败（极早期 / webview 环境异常）静默：该菜单项退化为
        // 无响应，不让一个事件的失败影响其余订阅。
      });
    }
    return () => {
      cancelled = true;
      for (const un of unlisteners) un();
    };
  }, []);
}
