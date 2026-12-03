/**
 * Vitest —— provider 图标推导(本地内置图标链)。
 *
 * 锁三件事:登记表精确命中、关键词映射覆盖(含顺序敏感特异词)、
 * 未识别返回 null(monogram 兜底)。资产文件的存在性由 L1 仓库卫生
 * 与 public/icons/providers/README.md 约定保障。
 */
import { describe, expect, it } from 'vitest';
import { providerIconMeta, providerIconUrl, providerKeyOf } from './providerIcon';

const group = (over: Partial<{ id: string; label: string; endpoint: string; baseUrl: string }> = {}) => ({
  id: 'my-group',
  label: 'My Group',
  endpoint: 'openai',
  baseUrl: '',
  ...over,
});

describe('providerKeyOf', () => {
  it('组 id 精确命中登记表(minimax / zai / deepseek 等惯用 id)', () => {
    expect(providerKeyOf(group({ id: 'minimax' }))).toBe('minimax');
    expect(providerKeyOf(group({ id: 'deepseek' }))).toBe('deepseek');
    expect(providerKeyOf(group({ id: 'ZAI' }))).toBe('zai');
  });

  it('base_url host 关键词映射(国产主流 + 国际 + 聚合)', () => {
    expect(providerKeyOf(group({ baseUrl: 'https://open.bigmodel.cn/api/paas/v4' }))).toBe('zhipu');
    expect(providerKeyOf(group({ baseUrl: 'https://api.z.ai/api/paas/v4' }))).toBe('zai');
    expect(providerKeyOf(group({ baseUrl: 'https://api.moonshot.cn/v1' }))).toBe('moonshot');
    expect(providerKeyOf(group({ baseUrl: 'https://api.kimi.com/coding/v1' }))).toBe('kimi');
    expect(providerKeyOf(group({ baseUrl: 'https://api.deepseek.com/v1' }))).toBe('deepseek');
    expect(providerKeyOf(group({ baseUrl: 'https://api.siliconflow.cn/v1' }))).toBe('siliconflow');
    expect(providerKeyOf(group({ baseUrl: 'https://openrouter.ai/api/v1' }))).toBe('openrouter');
    expect(providerKeyOf(group({ baseUrl: 'https://api.openai.com/v1' }))).toBe('openai');
    expect(providerKeyOf(group({ baseUrl: 'https://generativelanguage.googleapis.com' }))).toBe('gemini');
    expect(providerKeyOf(group({ baseUrl: 'https://ark.cn-beijing.volces.com/api/v3' }))).toBe('doubao');
  });

  it('endpoint 兜底:ollama 自成品牌,其余未识别返回 null', () => {
    expect(providerKeyOf(group({ endpoint: 'ollama' }))).toBe('ollama');
    expect(providerKeyOf(group({ id: 'my-relay', label: '中转', baseUrl: 'https://relay.example.com' }))).toBeNull();
  });
});

describe('providerIconMeta / providerIconUrl', () => {
  it('mono 标记随登记表(单色 SVG 走 CSS mask)', () => {
    expect(providerIconMeta(group({ id: 'openai' }))?.mono).toBe(true);
    expect(providerIconMeta(group({ id: 'deepseek' }))?.mono).toBe(false);
  });

  it('URL 指向本地资产(离线可用,不再走 models.dev)', () => {
    const url = providerIconUrl(group({ id: 'minimax' }));
    expect(url).toBe('/icons/providers/minimax-color.svg');
    expect(url).not.toContain('https://');
  });

  it('未识别返回 null(调用方回退字母 monogram)', () => {
    expect(providerIconMeta(group({ id: 'unknown-relay' }))).toBeNull();
    expect(providerIconUrl(group({ id: 'unknown-relay' }))).toBeNull();
  });
});
