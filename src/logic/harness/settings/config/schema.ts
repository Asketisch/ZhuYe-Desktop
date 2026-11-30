/**
 * ZhuyeConfig 的纯结构化配置 schema。
 *
 * 覆盖 zhuye-agent/crates/resources/zhuye-config/src/schema.rs 暴露的每个分区
 * （25+ 个分区，包括 mcp_servers / lsp_servers / hooks / routing /
 * subagent_models / coordinator / postgres_session / sse_redis /
 * voice / dap / acp / feature_flags / ask_user_question / sanitize /
 * plugins / analytics / notifications / bridge / sandbox / model /
 * subagent models。例外：`compact` / `token_budget` 段不进表单 ——
 * 压缩触发已下沉为模型组级 auto_compact，其余为引擎底层治理参数）。
 *
 * 纯工具：通过 `readField` / `applyField` 读写 TOML 字符串，
 * 未知键保持不变，高级 TOML 编辑器仍作为出口闸阀。后端校验仍
 * 通过 `zhuye_save_config` -> `ZhuyeConfig::load_from_str` 完成。
 *
 * **i18n 约定**：`label` / `placeholder` 改为 `labelKey` / `placeholderKey`，渲染时
 * 通过 `t(labelKey)` 拿到当前 locale 文本。技术字段（skills / model / permission
 * mode id）保留原样。
 */

import type { LocaleKey } from '@/utils/i18n';

export type FieldKind = 'text' | 'number' | 'integer' | 'boolean' | 'select' | 'textarea';

export interface FieldSpec {
  /** 分区 key，如 'sandbox' 或 'model'。 */
  section: string;
  /** 分区内的字段 key。 */
  key: string;
  /** 面向用户标签的 i18n key。 */
  labelKey: LocaleKey;
  kind: FieldKind;
  /** `select` 字段的选项。 */
  options?: string[];
  /** 该字段是否为密钥。 */
  secret?: boolean;
  /** 占位符的可选 i18n key。 */
  placeholderKey?: LocaleKey;
  /**
   * 隐藏：桌面 GUI 无消费面的分区（上游 stub / headless 服务端件）。
   * 定义保留 —— 引擎接通后去掉标记即恢复展示；被隐藏的分区的存量
   * TOML 值原样保留（未知键透传 + 高级 TOML 编辑器仍是出口）。
   */
  hidden?: boolean;
}

const SIMPLE_FIELDS: FieldSpec[] = [
  // 模型接入（[[model_group]] / [active].group）由「模型组」页统一管理 ——
  // 结构化表单不再重复承载 provider 段。
  // 内置 skill 包开关（上游 0.1.8 起默认关闭）：核心 bootstrap 与
  // `zhuye_list_skills` 同按此开关决定是否合入 15 个编译期内置技能。
  { section: 'active', key: 'bundled_skills', labelKey: 'settings.config.field.active.bundled_skills', kind: 'boolean' },
  // Persona / 用户偏好注入开关（上游 F19）：`None` = 用户未表态 → 默认
  // 开启（persona 文件 / 偏好库不存在时零变化）；显式关闭后引擎不读
  // `<workspace>/.zhuye/persona.toml`、`~/.zhuye/persona.toml` 与
  // `$ZHUYE_HOME/preferences.json`。偏好由模型经 `preference` 工具
  // 学到、过 `zhuye preference accept` 审批门落库。
  { section: 'active', key: 'persona', labelKey: 'settings.config.field.active.persona', kind: 'boolean' },

  // compact / token_budget 段不进表单:压缩触发已下沉为模型组级
  // 「自动压缩阈值」(auto_compact,默认 85% 上下文);全局固定 token
  // 阈值与会话 token 预算属引擎底层治理参数, GUI 面向用户的两套
  // 入口只会互相打架。高级 TOML 编辑器仍是出口。

  { section: 'sandbox', key: 'os_level', labelKey: 'settings.config.field.sandbox.os_level', kind: 'boolean' },
  { section: 'sandbox', key: 'allow_network', labelKey: 'settings.config.field.sandbox.allow_network', kind: 'boolean' },

  { section: 'routing.main', key: 'primary', labelKey: 'settings.config.field.routing.main.primary', kind: 'text', placeholderKey: 'settings.config.placeholder.routing.main.primary' },
  { section: 'routing.compact', key: 'primary', labelKey: 'settings.config.field.routing.compact.primary', kind: 'text' },
  { section: 'routing.subagent', key: 'primary', labelKey: 'settings.config.field.routing.subagent.primary', kind: 'text' },

  { section: 'coordinator', key: 'enabled', labelKey: 'settings.config.field.coordinator.enabled', kind: 'select', options: ['inherit', 'true', 'false'] },
  { section: 'coordinator', key: 'system_prompt_path', labelKey: 'settings.config.field.coordinator.system_prompt_path', kind: 'text' },
  { section: 'coordinator', key: 'max_workers', labelKey: 'settings.config.field.coordinator.max_workers', kind: 'integer' },

  { section: 'ask_user_question', key: 'enabled', labelKey: 'settings.config.field.ask_user_question.enabled', kind: 'boolean' },
  { section: 'ask_user_question', key: 'max_questions', labelKey: 'settings.config.field.ask_user_question.max_questions', kind: 'integer' },
  { section: 'ask_user_question', key: 'max_options', labelKey: 'settings.config.field.ask_user_question.max_options', kind: 'integer' },
  { section: 'ask_user_question', key: 'default_timeout_secs', labelKey: 'settings.config.field.ask_user_question.default_timeout_secs', kind: 'integer' },

  { section: 'model', key: 'context_window', labelKey: 'settings.config.field.model.context_window', kind: 'integer' },

  // v1.x 模型清单发现(`[model_discovery]`)—— `model = "free"` 的规则。
  // enabled 关掉后 `model = "free"` 直接报错(明确失败优于模糊兜底)。
  { section: 'model_discovery', key: 'enabled', labelKey: 'settings.config.field.model_discovery.enabled', kind: 'boolean' },
  { section: 'model_discovery', key: 'timeout_secs', labelKey: 'settings.config.field.model_discovery.timeout_secs', kind: 'integer' },
  { section: 'model_discovery', key: 'prefer', labelKey: 'settings.config.field.model_discovery.prefer', kind: 'text', placeholderKey: 'settings.config.placeholder.model_discovery.prefer' },
  { section: 'model_discovery', key: 'always_free', labelKey: 'settings.config.field.model_discovery.always_free', kind: 'textarea' },
  { section: 'model_discovery', key: 'free_id_patterns', labelKey: 'settings.config.field.model_discovery.free_id_patterns', kind: 'textarea' },

  // ===== 隐藏分区（桌面 GUI 无消费面,引擎接通后去掉 hidden 即恢复）====
  // 逐个核实口径（引擎生产代码 grep + 桌面 src-tauri/app-core grep）：
  // - bridge / voice / dap / acp —— 上游 schema 注释自述 P2/P3 stub,
  //   引擎零生产消费,桌面未接线;
  // - analytics —— headless 遥测（engine headless.rs/doctor.rs）,桌面
  //   只在 runtime_status 里**显示**其开关状态,从不发射;
  // - notifications —— webhook_url 仅被 CLI doctor 打印,桌面通知走
  //   系统托盘/dock 徽标,不经此字段;
  // - postgres_session / sse_redis —— headless 服务端部署件（会话落库 /
  //   SSE 跨进程扇出）,桌面运行时未接线。
  { section: 'analytics', key: 'enabled', labelKey: 'settings.config.field.analytics.enabled', kind: 'boolean', hidden: true },
  { section: 'analytics', key: 'endpoint', labelKey: 'settings.config.field.analytics.endpoint', kind: 'text', hidden: true },
  { section: 'analytics', key: 'service_name', labelKey: 'settings.config.field.analytics.service_name', kind: 'text', hidden: true },
  { section: 'analytics', key: 'flush_timeout_ms', labelKey: 'settings.config.field.analytics.flush_timeout_ms', kind: 'integer', hidden: true },

  { section: 'notifications', key: 'webhook_url', labelKey: 'settings.config.field.notifications.webhook_url', kind: 'text', hidden: true },

  { section: 'postgres_session', key: 'database_url', labelKey: 'settings.config.field.postgres_session.database_url', kind: 'text', secret: true, hidden: true },
  { section: 'postgres_session', key: 'table_prefix', labelKey: 'settings.config.field.postgres_session.table_prefix', kind: 'text', hidden: true },

  { section: 'sse_redis', key: 'redis_url', labelKey: 'settings.config.field.sse_redis.redis_url', kind: 'text', hidden: true },
  { section: 'sse_redis', key: 'key_prefix', labelKey: 'settings.config.field.sse_redis.key_prefix', kind: 'text', hidden: true },

  { section: 'bridge', key: 'endpoint', labelKey: 'settings.config.field.bridge.endpoint', kind: 'text', hidden: true },

  { section: 'voice', key: 'enabled', labelKey: 'settings.config.field.voice.enabled', kind: 'boolean', hidden: true },
  { section: 'voice', key: 'provider', labelKey: 'settings.config.field.voice.provider', kind: 'text', hidden: true },

  { section: 'dap', key: 'adapter', labelKey: 'settings.config.field.dap.adapter', kind: 'text', hidden: true },

  { section: 'acp', key: 'bind', labelKey: 'settings.config.field.acp.bind', kind: 'text', placeholderKey: 'settings.config.placeholder.acp.bind', hidden: true },

  { section: 'sanitize', key: 'enabled', labelKey: 'settings.config.field.sanitize.enabled', kind: 'boolean' },
  { section: 'sanitize', key: 'marker', labelKey: 'settings.config.field.sanitize.marker', kind: 'text' },
  { section: 'sanitize', key: 'disable_default_patterns', labelKey: 'settings.config.field.sanitize.disable_default_patterns', kind: 'boolean' },

  // F01:提示注入防护开关(默认开启;`false` 显式关闭)。与 sanitize 同属
  // 安全/脱敏域,相邻渲染便于用户对照「输出脱敏」与「输入注入扫描」。
  { section: 'prompt_guard', key: 'enabled', labelKey: 'settings.config.field.prompt_guard.enabled', kind: 'boolean' },

  { section: 'plugins', key: 'enabled_plugins', labelKey: 'settings.config.field.plugins.enabled_plugins', kind: 'textarea' },
  // 门控型 bundled 插件显式禁用表(上游 0.1.16):条目 `name@marketplace`
  // 或裸 `name`,写即关闭对应工具(web_search / notebook_edit 等)。
  { section: 'plugins', key: 'disabled_plugins', labelKey: 'settings.config.field.plugins.disabled_plugins', kind: 'textarea' },

  // 引擎内部版本计数 —— 非用户可调项,隐藏。
  { section: 'config_version', key: 'version', labelKey: 'settings.config.field.config_version.version', kind: 'integer', hidden: true },
];

export const SIMPLE_FIELDS_BY_SECTION: Record<string, FieldSpec[]> = SIMPLE_FIELDS.reduce(
  (acc, field) => {
    // hidden = 桌面无消费面的分区（stub / headless 服务端件）,不进表单,
    // 也不产生空分区卡;定义保留,接通后去掉标记即恢复。
    if (field.hidden) return acc;
    const list = acc[field.section] ?? [];
    list.push(field);
    acc[field.section] = list;
    return acc;
  },
  {} as Record<string, FieldSpec[]>,
);

export const COMPLEX_SECTIONS = [
  'subagent_models',
  'routing',
  'mcp_servers',
  'lsp_servers',
  'hooks',
  'feature_flags',
] as const;

export const STRUCTURED_SECTIONS: readonly string[] = Array.from(
  new Set([...COMPLEX_SECTIONS, ...Object.keys(SIMPLE_FIELDS_BY_SECTION)]),
);

/**
 * 数组型字段(`Vec<String>`)—— 值在 UI 里按行编辑,写回 TOML 时是数组
 * 字面量而不是字符串。
 *
 * 键名格式 `section.key`。
 *
 * 此前只有 `plugins.enabled_plugins` 走数组路径,且写回时被 `encodeScalar`
 * 当成普通字符串二次编码(`"a", "b"` → `"\"a\", \"b\""`)—— 落到 TOML 上
 * 是**字符串**而非数组,后端 `Vec<String>` 反序列化直接失败(保存配置报
 * 校验错误)。这里改成按字段登记 + 直接写数组字面量,一并修掉那个坑。
 */
const LIST_FIELDS = new Set([
  'plugins.enabled_plugins',
  'plugins.disabled_plugins',
  'model_discovery.always_free',
  'model_discovery.free_id_patterns',
]);

/** 该字段是否是数组型(按行编辑 → TOML 数组字面量)。 */
function isListField(section: string, key: string): boolean {
  return LIST_FIELDS.has(`${section}.${key}`);
}

/** 从 TOML 字符串读取标量 / 数组字段。 */
export function readField(toml: string, section: string, key: string): string {
  const lines = toml.split('\n');
  let active: string | null = section === 'config_version' ? '' : null;
  for (const raw of lines) {
    const line = raw.trim();
    const sectionMatch = /^\[([^\]]+)\]/.exec(line);
    if (sectionMatch) {
      active = sectionMatch[1].trim() === section ? section : null;
      continue;
    }
    if (active === null) continue;
    const m = new RegExp(`^${escapeRegExp(key)}\\s*=\\s*(.+)$`).exec(line);
    if (!m) continue;
    const value = m[1].trim();
    if (isListField(section, key) && value.startsWith('[') && value.endsWith(']')) {
      return value
        .slice(1, -1)
        .split(',')
        .map((v) => v.trim().replace(/^['"]|['"]$/g, ''))
        .filter(Boolean)
        .join('\n');
    }
    if ((value.startsWith('"') && value.endsWith('"')) || (value.startsWith("'") && value.endsWith("'"))) {
      return value.slice(1, -1);
    }
    return value;
  }
  if (section === 'config_version' && key === 'version') {
    const m = /^config_version\s*=\s*(\d+)/m.exec(toml);
    return m ? m[1] : '';
  }
  return '';
}

/** 将字段变更写回 TOML 字符串。 */
export function applyField(toml: string, section: string, key: string, value: string, kind: FieldKind): string {
  if (section === 'config_version' && key === 'version') {
    return replaceOrAppend(toml, /^config_version\s*=\s*\d+?$/m, `config_version = ${value || '1'}`);
  }
  if (kind === 'boolean') {
    const encoded = value === 'true' || value === 'on' ? 'true' : value === 'false' || value === 'off' ? 'false' : '';
    return setSectionKey(toml, section, key, encoded);
  }
  if (kind === 'integer' || kind === 'number') {
    const trimmed = value.trim();
    return setSectionKey(toml, section, key, trimmed === '' ? '' : trimmed);
  }
  if (kind === 'select') {
    if (section === 'coordinator' && key === 'enabled') {
      if (value === 'inherit') return removeSectionKey(toml, 'coordinator', 'enabled');
      return setSectionKey(toml, 'coordinator', 'enabled', value);
    }
    return setSectionKey(toml, section, key, value);
  }
  if (isListField(section, key)) {
    const items = value
      .split('\n')
      .map((v) => v.trim())
      .filter(Boolean);
    if (items.length === 0) return removeSectionKey(toml, section, key);
    const list = `[${items.map((v) => `"${v.replace(/"/g, '\\"')}"`).join(', ')}]`;
    // 数组字面量**不能**再过 `encodeScalar`(那会把它变成字符串)。
    return setSectionKeyEncoded(toml, section, key, list);
  }
  if (kind === 'textarea') {
    if (!value.trim()) return removeSectionKey(toml, section, key);
    return setSectionKey(toml, section, key, value.replace(/\n/g, '\\n'));
  }
  return setSectionKey(toml, section, key, value);
}

function setSectionKey(toml: string, section: string, key: string, encoded: string): string {
  // 空值 = 清除该键。**必须在编码前判断** —— `encodeScalar('')` 得到
  // `'""'`,编码后再判断会把「清除」变成「写入一个空字符串」。
  if (!section.includes('.') && !encoded) return removeSectionKey(toml, section, key);
  return setSectionKeyEncoded(toml, section, key, encodeScalar(encoded));
}

/**
 * 写回**已编码**的 TOML 值 —— 数组字面量(`["a", "b"]`)等不能再过一次
 * `encodeScalar`,否则会被 JSON 编码成字符串。
 */
function setSectionKeyEncoded(toml: string, section: string, key: string, encoded: string): string {
  if (!section.includes('.') && !encoded) return removeSectionKey(toml, section, key);
  const lines = toml.split('\n');
  let sectionStart = -1;
  let sectionEnd = lines.length;
  for (let i = 0; i < lines.length; i++) {
    const sec = /^\[([^\]]+)\]/.exec(lines[i].trim());
    if (sec) {
      if (sectionStart !== -1 && sectionEnd === lines.length) sectionEnd = i;
      if (sec[1].trim() === section && sectionStart === -1) sectionStart = i;
    }
  }
  if (sectionStart === -1) {
    if (!encoded) return toml;
    return `${toml.replace(/\s*$/, '')}\n\n[${section}]\n${key} = ${encoded}\n`;
  }
  for (let i = sectionStart + 1; i < sectionEnd; i++) {
    if (new RegExp(`^${escapeRegExp(key)}\\s*=`).test(lines[i].trim())) {
      if (!encoded) {
        lines.splice(i, 1);
        return lines.join('\n');
      }
      lines[i] = `${key} = ${encoded}`;
      return lines.join('\n');
    }
  }
  if (!encoded) return lines.join('\n');
  lines.splice(sectionEnd, 0, `${key} = ${encoded}`);
  return lines.join('\n');
}

function removeSectionKey(toml: string, section: string, key: string): string {
  const lines = toml.split('\n');
  let sectionStart = -1;
  let sectionEnd = lines.length;
  for (let i = 0; i < lines.length; i++) {
    const sec = /^\[([^\]]+)\]/.exec(lines[i].trim());
    if (sec) {
      if (sectionStart !== -1 && sectionEnd === lines.length) sectionEnd = i;
      if (sec[1].trim() === section && sectionStart === -1) sectionStart = i;
    }
  }
  if (sectionStart === -1) return toml;
  for (let i = sectionStart + 1; i < sectionEnd; i++) {
    if (new RegExp(`^${escapeRegExp(key)}\\s*=`).test(lines[i].trim())) {
      lines.splice(i, 1);
      return lines.join('\n');
    }
  }
  return lines.join('\n');
}

function encodeScalar(value: string): string {
  if (value === '') return '""';
  if (/^(true|false)$/.test(value)) return value;
  if (/^-?\d+(\.\d+)?$/.test(value)) return value;
  return JSON.stringify(value);
}

function replaceOrAppend(toml: string, pattern: RegExp, line: string): string {
  if (pattern.test(toml)) return toml.replace(pattern, line);
  return `${toml.replace(/\s*$/, '')}\n${line}\n`;
}

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}