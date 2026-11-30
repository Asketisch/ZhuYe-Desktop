/**
 * 原生菜单动作 —— `menu-*` 事件的前端落地逻辑（纯函数，可脱离 React 单测）。
 *
 * 后端 `menu.rs` 的「编写器」菜单四个条目里，循环切换模型 / 思考强度
 * 没有现成的前端循环函数（输入框选择器是点选式的）：这里按
 * ModelsBinding 的「读当前 → 取下一项 → 写回 → 记 per-session 偏好」
 * 同款模式实现循环。两处约定与 ModelsBinding 保持一致：
 *  - 思考强度档位只在该模型支持的菜单里循环（`ALL_EFFORTS` 顺序）；
 *  - 显式切档要写 per-session 偏好，否则换绑后被配置默认重置。
 *
 * 依赖注入（读 / 写 / 偏好）使循环逻辑可测；`useMenuEvents` 把 IPC
 * 命令与 zustand 接进来。
 */

import { ALL_EFFORTS, type Effort } from '@/logic/input/composer/useEffortCapability';

export interface CycleEffortDeps {
  /** 读当前档位（`zhuye_get_effort`）。 */
  readCurrent: () => Promise<string>;
  /** 该模型支持的档位菜单（空 = 不限制，用全集）。 */
  supported: readonly Effort[];
  /** 写回档位（`zhuye_set_effort`）。 */
  write: (level: Effort) => Promise<unknown>;
  /** 记 per-session 偏好（`writeEffortPreference`）。 */
  remember: (sessionId: string | null | undefined, level: Effort) => void;
}

/**
 * 思考强度循环到下一档：当前档在 `supported`（去重保序）里的下一项，
 * 末项回到首项。当前档不在菜单里（配置了不支持的档）→ 落到首项。
 * 返回切换后的档位；`supported` 为空时不动并返回 null。
 */
export async function cycleEffort(
  deps: CycleEffortDeps,
  sessionId: string | null | undefined,
): Promise<Effort | null> {
  const menu = dedupeEfforts(deps.supported);
  if (menu.length === 0) return null;
  const current = (await deps.readCurrent().catch(() => '')) as Effort;
  const index = menu.indexOf(current);
  const next = index < 0 ? menu[0] : menu[(index + 1) % menu.length];
  await deps.write(next);
  deps.remember(sessionId, next);
  return next;
}

/** 按 `ALL_EFFORTS` 顺序去重保序（选择器给的菜单可能有重复 / 乱序）。 */
function dedupeEfforts(levels: readonly Effort[]): Effort[] {
  const present = new Set<Effort>(levels);
  return ALL_EFFORTS.filter((level) => present.has(level));
}

/** 组内下一项（末项回首项）；不足两项返回 null（无可切换目标）。 */
export function nextInList<T>(items: readonly T[], current: T | null | undefined): T | null {
  if (items.length < 2) return null;
  const index = current == null ? -1 : items.indexOf(current);
  return index < 0 ? items[0] : items[(index + 1) % items.length];
}
