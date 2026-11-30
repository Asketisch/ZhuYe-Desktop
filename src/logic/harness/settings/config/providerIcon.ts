/**
 * Provider 图标 —— **内置**第一方提供方图标（`public/icons/providers/`）。
 *
 * v1.12 智能切换接线时本地化:取代早期 models.dev 在线拉取 —— 离线 /
 * 弱网下模型组页照常出品牌图标,不再退化为字母 monogram（monogram
 * 只留给登记表外的冷门组）。资产为 lobehub/icons（MIT）子集的本地转拷,来源与许可见
 * `public/icons/providers/README.md`。
 *
 * 推导链:组 id 精确命中登记表 → base_url / label 关键词映射 →
 * 未识别返回 null（调用方回退字母 monogram）。
 */

/** 内置图标登记表:key → 文件名。`mono` = 单色 SVG（CSS mask 跟随主题
 * 色,避免暗色主题 `<img>` 黑块）;缺省 = `-color` 彩色版（`<img>` 直出）。 */
const PROVIDER_ICONS: Record<string, { file: string; mono?: boolean }> = {
  // ── 国际五强 ──
  openai: { file: 'openai.svg', mono: true },
  anthropic: { file: 'anthropic.svg', mono: true },
  claude: { file: 'claude-color.svg' },
  gemini: { file: 'gemini-color.svg' },
  google: { file: 'google-color.svg' },
  xai: { file: 'xai.svg', mono: true },
  grok: { file: 'grok.svg', mono: true },
  microsoft: { file: 'microsoft-color.svg' },
  azure: { file: 'azure-color.svg' },
  // ── 国产主流 ──
  deepseek: { file: 'deepseek-color.svg' },
  zhipu: { file: 'zhipu-color.svg' },
  chatglm: { file: 'chatglm-color.svg' },
  zai: { file: 'zai.svg', mono: true },
  kimi: { file: 'kimi.svg', mono: true },
  moonshot: { file: 'moonshot.svg', mono: true },
  qwen: { file: 'qwen-color.svg' },
  bailian: { file: 'bailian-color.svg' },
  alibabacloud: { file: 'alibabacloud-color.svg' },
  minimax: { file: 'minimax-color.svg' },
  doubao: { file: 'doubao-color.svg' },
  volcengine: { file: 'volcengine-color.svg' },
  hunyuan: { file: 'hunyuan-color.svg' },
  wenxin: { file: 'wenxin-color.svg' },
  spark: { file: 'spark-color.svg' },
  stepfun: { file: 'stepfun-color.svg' },
  yi: { file: 'yi.svg' },
  baichuan: { file: 'baichuan-color.svg' },
  internlm: { file: 'internlm-color.svg' },
  sensenova: { file: 'sensenova-color.svg' },
  xiaomimimo: { file: 'xiaomimimo.svg', mono: true },
  longcat: { file: 'longcat.svg', mono: true },
  modelscope: { file: 'modelscope-color.svg' },
  tiangong: { file: 'tiangong-color.svg' },
  yuanbao: { file: 'yuanbao-color.svg' },
  // ── 聚合 / 推理平台 ──
  openrouter: { file: 'openrouter.svg', mono: true },
  siliconflow: { file: 'siliconcloud-color.svg' },
  groq: { file: 'groq.svg', mono: true },
  mistral: { file: 'mistral-color.svg' },
  ollama: { file: 'ollama.svg', mono: true },
  lmstudio: { file: 'lmstudio.svg', mono: true },
  together: { file: 'together-color.svg' },
  fireworks: { file: 'fireworks-color.svg' },
  cerebras: { file: 'cerebras.svg', mono: true },
  perplexity: { file: 'perplexity-color.svg' },
  cohere: { file: 'cohere-color.svg' },
  novita: { file: 'novita-color.svg' },
  aihubmix: { file: 'aihubmix-color.svg' },
  newapi: { file: 'newapi-color.svg' },
  zenmux: { file: 'zenmux.svg', mono: true },
  nebius: { file: 'nebius.svg', mono: true },
  nvidia: { file: 'nvidia-color.svg' },
  deepinfra: { file: 'deepinfra-color.svg' },
  vllm: { file: 'vllm-color.svg' },
  sambanova: { file: 'sambanova-color.svg' },
  ppio: { file: 'ppio-color.svg' },
  giteeai: { file: 'giteeai.svg', mono: true },
  cherryin: { file: 'cherryin-color.svg' },
  hyperbolic: { file: 'hyperbolic-color.svg' },
};

/** 关键词 → 图标 key（base_url / 组 id / label 命中即用;**顺序敏感**:
 * 特异词在前,泛化词在后 —— 如 moonshot 先于 openai 兜底）。 */
const KEYWORD_MAP: [RegExp, string][] = [
  // 国产主流(特异 host / 品牌词)
  [/bigmodel|zhipu|智谱/i, 'zhipu'],
  [/z\.ai|chatglm/i, 'zai'],
  [/moonshot/i, 'moonshot'],
  [/kimi/i, 'kimi'],
  [/minimax/i, 'minimax'],
  [/deepseek/i, 'deepseek'],
  [/dashscope|qwen|通义/i, 'qwen'],
  [/bailian|百炼/i, 'bailian'],
  [/aliyun|alibabacloud|阿里云/i, 'alibabacloud'],
  [/volc|doubao|豆包|方舟/i, 'doubao'],
  [/hunyuan|混元|tencent/i, 'hunyuan'],
  [/wenxin|ernie|baidu|文心/i, 'wenxin'],
  [/spark|iflytek|xfyun|讯飞/i, 'spark'],
  [/stepfun|阶跃/i, 'stepfun'],
  [/baichuan/i, 'baichuan'],
  [/internlm|书生/i, 'internlm'],
  [/sensenova|商汤/i, 'sensenova'],
  [/xiaomimimo|xiaomi|mimo/i, 'xiaomimimo'],
  [/longcat|meituan|美团/i, 'longcat'],
  [/modelscope|魔搭/i, 'modelscope'],
  [/tiangong|天工/i, 'tiangong'],
  [/yuanbao|腾讯元宝/i, 'yuanbao'],
  [/giteeai|gitee/i, 'giteeai'],
  [/cherryin|cherry/i, 'cherryin'],
  // 国际五强
  [/anthropic|claude/i, 'anthropic'],
  [/gemini|generativelanguage|deepmind/i, 'gemini'],
  [/google/i, 'google'],
  [/grok/i, 'grok'],
  [/xai/i, 'xai'],
  [/azure/i, 'azure'],
  [/microsoft/i, 'microsoft'],
  [/openai/i, 'openai'],
  // 聚合 / 推理平台
  [/openrouter/i, 'openrouter'],
  [/siliconflow|siliconcloud|硅基/i, 'siliconflow'],
  [/aihubmix/i, 'aihubmix'],
  [/new-?api/i, 'newapi'],
  [/zenmux/i, 'zenmux'],
  [/novita/i, 'novita'],
  [/nebius/i, 'nebius'],
  [/nvidia/i, 'nvidia'],
  [/deepinfra/i, 'deepinfra'],
  [/vllm/i, 'vllm'],
  [/sambanova/i, 'sambanova'],
  [/ppio/i, 'ppio'],
  [/hyperbolic/i, 'hyperbolic'],
  [/perplexity/i, 'perplexity'],
  [/cohere/i, 'cohere'],
  [/cerebras/i, 'cerebras'],
  [/fireworks/i, 'fireworks'],
  [/together/i, 'together'],
  [/mistral/i, 'mistral'],
  [/groq/i, 'groq'],
  [/lmstudio/i, 'lmstudio'],
  [/ollama/i, 'ollama'],
];

/** 推导组的图标 key。组 id 精确命中登记表优先（自定义组 id 常就是
 * provider 名）;否则关键词映射;未识别返回 null（回退 monogram）。 */
export function providerKeyOf(group: { id: string; label: string; endpoint: string; baseUrl: string }): string | null {
  const id = group.id.trim().toLowerCase();
  if (id && PROVIDER_ICONS[id]) return id;
  const haystack = `${group.id} ${group.label} ${group.baseUrl}`;
  for (const [pattern, key] of KEYWORD_MAP) {
    if (pattern.test(haystack)) return key;
  }
  // endpoint 兜底:四大线格式端点里 ollama 自成品牌,其余太泛不猜。
  return group.endpoint.toLowerCase() === 'ollama' ? 'ollama' : null;
}

/** 图标元数据（mono 标记供渲染层分路）。未识别返回 null。 */
export function providerIconMeta(
  group: { id: string; label: string; endpoint: string; baseUrl: string },
): { file: string; mono: boolean } | null {
  const key = providerKeyOf(group);
  if (!key) return null;
  const meta = PROVIDER_ICONS[key];
  return meta ? { file: meta.file, mono: meta.mono ?? false } : null;
}

/** 内置图标的本地地址（`public/icons/providers/<file>`）。未识别返回 null。 */
export function providerIconUrl(group: { id: string; label: string; endpoint: string; baseUrl: string }): string | null {
  const meta = providerIconMeta(group);
  return meta ? `/icons/providers/${meta.file}` : null;
}
