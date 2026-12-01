/**
 * Vitest —— 菜单循环动作（menuActions）。
 */
import { describe, expect, it, vi } from 'vitest';
import { cycleEffort, nextInList } from './menuActions';

describe('cycleEffort', () => {
  const deps = (current: string, supported: string[]) => ({
    readCurrent: vi.fn(async () => current),
    supported: supported as never,
    write: vi.fn(async () => undefined),
    remember: vi.fn(),
  });

  it('切到支持菜单里的下一档，末档回首档', async () => {
    const d = deps('low', ['low', 'medium', 'high']);
    await expect(cycleEffort(d, 'sess-1')).resolves.toBe('medium');
    const d2 = deps('high', ['low', 'medium', 'high']);
    await expect(cycleEffort(d2, 'sess-1')).resolves.toBe('low');
  });

  it('写回档位并记 per-session 偏好', async () => {
    const d = deps('medium', ['low', 'medium', 'high']);
    await cycleEffort(d, 'sess-1');
    expect(d.write).toHaveBeenCalledWith('high');
    expect(d.remember).toHaveBeenCalledWith('sess-1', 'high');
  });

  it('当前档不在支持菜单里 → 落到首项', async () => {
    const d = deps('ultra', ['low', 'medium']);
    await expect(cycleEffort(d, null)).resolves.toBe('low');
  });

  it('读当前档失败按未知处理（不抛，落首项）', async () => {
    const d = deps('high', ['low', 'high']);
    d.readCurrent = vi.fn(async () => { throw new Error('ipc down'); });
    await expect(cycleEffort(d, 's')).resolves.toBe('low');
  });

  it('支持菜单为空 → 不动作', async () => {
    const d = deps('low', []);
    await expect(cycleEffort(d, 's')).resolves.toBeNull();
    expect(d.write).not.toHaveBeenCalled();
  });

  it('菜单有重复 / 乱序时按 ALL_EFFORTS 顺序去重', async () => {
    // 菜单按 ALL_EFFORTS 归一为 [low, medium, high]；high 的下一档回首 low。
    const d = deps('high', ['high', 'low', 'high', 'medium']);
    await expect(cycleEffort(d, 's')).resolves.toBe('low');
    const d2 = deps('low', ['high', 'low', 'medium']);
    await expect(cycleEffort(d2, 's')).resolves.toBe('medium');
  });
});

describe('nextInList', () => {
  it('下一项 / 末项回首项', () => {
    expect(nextInList(['a', 'b', 'c'], 'a')).toBe('b');
    expect(nextInList(['a', 'b', 'c'], 'c')).toBe('a');
  });

  it('当前不在列表 → 首项；不足两项 → null', () => {
    expect(nextInList(['a', 'b'], 'zzz')).toBe('a');
    expect(nextInList(['a'], 'a')).toBeNull();
    expect(nextInList([], null)).toBeNull();
  });
});
