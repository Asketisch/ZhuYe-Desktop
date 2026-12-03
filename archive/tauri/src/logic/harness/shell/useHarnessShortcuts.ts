/**
 * useHarnessShortcuts —— harness 壳层快捷键（设计稿 KEYMAP 对齐）。
 *
 * 绑定（macOS Meta / 其余平台 Ctrl）：
 *   ⌘\ 折叠侧栏      ⌘` 终端面板     ⌘I dock 开合    ⌘P 计划视图
 *   ⌘⇧B 浏览器 dock   ⌘⇧E 文件 dock   ⌘⇧S 子代理 dock  ⌘⇧C 用量 dock
 *   ⌘⇧P 插件市场      ⌘⇧A 子代理泳道  ⌘⇧N 任务中心
 *   ⌘⇧U 单色模式      ⌘⇧L 亮暗主题
 *
 * **不在此注册**（归属原生菜单 accelerator，见 src-tauri/src/menu.rs，
 * 事件经 useMenuEvents 落地）：⌘, 设置 / ⌘B 侧栏 / ⌘` 终端 /
 * ⌘N 新建 / ⌘⇧M 切换模型 / ⌘⇧R 切换思考强度 / ⌘⇧I 中断。
 * macOS 上菜单 accelerator 先吞按键，webview 侧同名分支永不触发 ——
 * 同一动作只保留一个入口。任务中心 / 单色模式原本占用 ⌘⇧R / ⌘⇧M，
 * 为让位改绑 ⌘⇧N（iNbox）/ ⌘⇧U（monochrome 的剩余可用字母）。
 *
 * Esc 依层级关闭：任务中心 → 设置 → 命令面板（palette 的 Esc 在
 * useCommandPaletteShortcut 内处理，这里兜底其余浮层）。
 */
import { useEffect } from 'react';
import { useShellUi, type DockTabKind } from '@/stores/shellUi';
import { useThemeCycle } from './useThemeCycle';

export interface HarnessShortcutHandlers {
  /** 路由跳转（/plan、/market、/lanes）。 */
  onNavigate?: (to: string) => void;
}

export function useHarnessShortcuts(handlers: HarnessShortcutHandlers = {}): void {
  const ui = useShellUi();
  const { cycleTheme } = useThemeCycle();

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const mod = e.metaKey || e.ctrlKey;
      if (!mod) {
        if (e.key === 'Escape' && ui.paletteOpen) {
          // palette 优先级最低：仅在自身打开时兜底（hook 内已处理，此处防御）。
          return;
        }
        if (e.key === 'Escape' && ui.inboxOpen) {
          e.preventDefault();
          ui.closeInbox();
          return;
        }
        if (e.key === 'Escape' && ui.settingsOpen) {
          e.preventDefault();
          ui.setSettingsOpen(false);
          return;
        }
        return;
      }
      const key = e.key.toLowerCase();
      const withShift = e.shiftKey;
      // ⌘`（Backquote）终端面板。
      if (key === '`') {
        e.preventDefault();
        ui.toggleTerm();
        return;
      }
      if (key === '\\') {
        e.preventDefault();
        ui.toggleRail();
        return;
      }
      if (!withShift) {
        if (key === 'i') {
          e.preventDefault();
          ui.toggleDockOpen();
        } else if (key === 'p') {
          e.preventDefault();
          handlers.onNavigate?.('/plan');
        }
        return;
      }
      // ===== shift 组合 =====
      const dockOrNav = (kind: Exclude<DockTabKind, 'new-tab'>) => {
        e.preventDefault();
        ui.openDockTab(kind);
      };
      if (key === 'b') dockOrNav('browser');
      else if (key === 'e') dockOrNav('files');
      else if (key === 's') dockOrNav('agents');
      else if (key === 'c') dockOrNav('usage');
      else if (key === 'p') {
        e.preventDefault();
        window.dispatchEvent(new CustomEvent('zhuye-navigate', { detail: '/market' }));
      } else if (key === 'a') {
        e.preventDefault();
        window.dispatchEvent(new CustomEvent('zhuye-navigate', { detail: '/lanes' }));
      } else if (key === 'n') {
        e.preventDefault();
        ui.toggleInbox();
      } else if (key === 'u') {
        e.preventDefault();
        ui.toggleSemantic();
      } else if (key === 'l') {
        e.preventDefault();
        cycleTheme();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
    // cycleTheme / handlers 引用变化时重挂监听（轻量）。
  }, [ui, cycleTheme, handlers]);
}
