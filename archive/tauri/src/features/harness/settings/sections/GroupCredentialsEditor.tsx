/**
 * 组内凭据编辑器（`[[model_group.credentials]]` 条目）。
 *
 * 原「编码套餐（coding plan）」层的多凭据 / 配额能力下沉到这里：
 * 一个模型组 = 一个端点 + 一组凭据，组内凭据按 weight 加权派位，
 * quota 是**挂在凭据上**的订阅配额声明。
 *
 * v1.12 智能切换：quota 区加 `check_via` 下拉（余额/套餐查询来源，
 * 覆盖上游 feat/smart-switch 的钱包类九家 + 套餐类四家）与
 * 「查余额」按钮（试查用未保存表单值，直达厂商 API）。
 *
 * 纯受控组件 —— 凭据列表由父组件（GroupDetail 的表单状态）持有，
 * 增删改只回调 `onChange`，落盘由父组件统一 upsert。
 * 标题由父级折叠区（Fold）承载，这里只渲染工具行（计数 / 新增 / 显隐）。
 */
import { useState } from 'react';
import { Plus, Trash2, Wallet } from 'lucide-react';
import { Badge, Button, Icon, Input, Select, Spinner } from '@/features/harness/design-system';
import { useI18n } from '@/utils/i18n';
import { type GroupCredentialEntry } from '@/logic/harness/settings/config/groups';
import { zhuye_query_plan_quota, type PlanQuotaSnapshot } from '@/utils/commands';
import s from '@/render/harness/settings/SettingsView.module.css';

/**
 * check_via 可选来源（与 `zhuye_config::QuotaSource` snake_case 对齐）。
 * 仅列引擎已实现的 13 家；volcengine（AK/SK 签名）与 anthropic/openai
 * usage（OAuth 凭据）未实现，不进下拉。
 */
const QUOTA_SOURCES: Array<{ value: string; label: string }> = [
  // ── 套餐窗口类（5h/周窗口百分比）──
  { value: 'kimi', label: 'Kimi (Coding Plan)' },
  { value: 'zhipu', label: '智谱 GLM (Coding Plan)' },
  { value: 'minimax', label: 'MiniMax (Coding Plan)' },
  { value: 'zenmux', label: 'ZenMux (Plan)' },
  // ── 钱包余额类（余额 ≤ 0 判耗尽）──
  { value: 'deepseek', label: 'DeepSeek (余额)' },
  { value: 'moonshot', label: 'Moonshot/Kimi 开放平台 (余额)' },
  { value: 'siliconflow', label: '硅基流动 SiliconFlow (余额)' },
  { value: 'stepfun', label: 'StepFun 阶跃 (余额)' },
  { value: 'openrouter', label: 'OpenRouter (余额)' },
  { value: 'novita', label: 'Novita AI (余额)' },
  { value: 'zhipu_balance', label: '智谱 GLM (账户余额)' },
  { value: 'aihubmix', label: 'AiHubMix (余额)' },
  { value: 'newapi', label: 'new-api 中转站 (Key 余额)' },
];

/** 空凭据（label 必填 —— 引擎侧 CredentialConfig.label 必填，缺失会反序列化失败）。 */
function emptyCredential(): GroupCredentialEntry {
  return { label: '', apiKey: '', baseUrl: '', model: '', weight: 1, quota: null };
}

/** 余额试查 chip：持有自身查询状态，用表单当前值直达厂商 API。 */
function BalanceChip({ baseUrl, apiKey, checkVia }: { baseUrl: string; apiKey: string; checkVia: string }) {
  const { t } = useI18n();
  const [state, setState] = useState<
    | { phase: 'idle' }
    | { phase: 'loading' }
    | { phase: 'done'; snapshot: PlanQuotaSnapshot }
  >({ phase: 'idle' });

  const query = async () => {
    setState({ phase: 'loading' });
    try {
      const snapshot = await zhuye_query_plan_quota(baseUrl, apiKey, checkVia);
      setState({ phase: 'done', snapshot });
    } catch (e) {
      setState({
        phase: 'done',
        snapshot: {
          success: false,
          error: e instanceof Error ? e.message : String(e),
          utilization: null,
          remaining_tokens: null,
          max_tokens: null,
          resets_at: null,
          balance: null,
          currency: null,
        },
      });
    }
  };

  if (state.phase !== 'done') {
    return (
      <Button
        variant="ghost"
        size="sm"
        onClick={() => void query()}
        disabled={state.phase === 'loading' || !checkVia}
        data-testid="credential-balance-query"
      >
        {state.phase === 'loading' ? (
          <Spinner size={12} />
        ) : (
          <Icon icon={Wallet} size={12} />
        )}
        {state.phase === 'loading' ? t('settings.groups.balanceQuerying') : t('settings.groups.balanceQuery')}
      </Button>
    );
  }
  const snap = state.snapshot;
  if (!snap.success) {
    return (
      <span className={s.fetchHint} data-failed data-testid="credential-balance-result">
        {t('settings.groups.balanceFailed', { error: snap.error ?? '' })}
        {' '}
        <Button variant="ghost" size="sm" onClick={() => setState({ phase: 'idle' })}>
          {t('settings.groups.balanceQuery')}
        </Button>
      </span>
    );
  }
  // 钱包类:balance 优先;套餐类:utilization。
  const balance = snap.balance;
  const wallet = balance != null;
  const exhausted = wallet ? balance <= 0 : (snap.utilization ?? 0) >= 100;
  return (
    <span className={s.modelFetchRow} data-testid="credential-balance-result">
      <Badge variant={exhausted ? 'danger' : 'success'}>
        {wallet
          ? exhausted
            ? t('settings.groups.balanceExhausted')
            : t('settings.groups.balanceResult', {
                balance,
                currency: snap.currency ?? '',
              })
          : t('settings.groups.balanceUtilization', {
              utilization: Math.round(snap.utilization ?? 0),
              resets: snap.resets_at ? snap.resets_at.slice(0, 16).replace('T', ' ') : '—',
            })}
      </Badge>
      <Button variant="ghost" size="sm" onClick={() => setState({ phase: 'idle' })}>
        {t('settings.groups.balanceQuery')}
      </Button>
    </span>
  );
}

export function GroupCredentialsEditor({ credentials, onChange }: GroupCredentialsEditorProps) {
  const { t } = useI18n();
  const [showKey, setShowKey] = useState(false);

  const patchAt = (index: number, patch: Partial<GroupCredentialEntry>) => {
    onChange(credentials.map((c, i) => (i === index ? { ...c, ...patch } : c)));
  };

  const removeAt = (index: number) => {
    onChange(credentials.filter((_, i) => i !== index));
  };

  const addCredential = () => {
    onChange([...credentials, emptyCredential()]);
  };

  /** 配额输入：两侧都空且未选来源 = 不声明配额；只填一侧 = 另一侧记 0
   * （写盘时无来源且上限为 0 的整条丢弃）。 */
  const patchQuota = (index: number, side: 'windowSecs' | 'maxTokens', raw: string) => {
    const current = credentials[index];
    const quota = current.quota ?? { windowSecs: 0, maxTokens: 0, checkVia: null };
    const next = { ...quota, [side]: raw.trim() === '' ? 0 : Math.max(0, Math.floor(Number(raw) || 0)) };
    const allEmpty = next.windowSecs === 0 && next.maxTokens === 0 && next.checkVia == null;
    patchAt(index, { quota: allEmpty ? null : next });
  };

  /** check_via 下拉：无配额声明时选择来源 → 以窗口默认值立起 quota 子表。 */
  const patchCheckVia = (index: number, raw: string) => {
    const current = credentials[index];
    if (raw === '') {
      // 清空来源:无窗口/上限则整条撤掉,否则仅去 check_via。
      const quota = current.quota;
      const next =
        quota && (quota.windowSecs > 0 || quota.maxTokens > 0)
          ? { ...quota, checkVia: null }
          : null;
      patchAt(index, { quota: next });
      return;
    }
    const quota = current.quota ?? { windowSecs: 86400, maxTokens: 0, checkVia: null };
    patchAt(index, { quota: { ...quota, checkVia: raw } });
  };

  return (
    <div className={s.providerFields} data-testid="group-credentials">
      <div className={s.gToolbar}>
        <Badge variant="neutral">
          {t('settings.groups.credentialCount', { count: credentials.length })}
        </Badge>
        <span className={s.gToolbarSpacer} />
        <Button variant="ghost" size="sm" onClick={addCredential} data-testid="group-credential-add">
          <Icon icon={Plus} size={12} /> {t('settings.groups.credentialAdd')}
        </Button>
        <Button variant="ghost" size="sm" onClick={() => setShowKey((v) => !v)}>
          {showKey ? t('settings.config.hide') : t('settings.config.show')}
        </Button>
      </div>
      {credentials.length === 0 && (
        <p className={s.sectionDesc}>{t('settings.groups.credentialsEmpty')}</p>
      )}
      {credentials.map((credential, index) => {
        const quota = credential.quota;
        // v1.12:选了余额来源时 maxTokens 可为 0(钱包判定走余额 API)。
        const quotaIncomplete =
          quota != null &&
          (quota.windowSecs <= 0 || (quota.checkVia == null && quota.maxTokens <= 0));
        return (
          <div key={index} className={s.providerCard} data-testid={`group-credential-${index}`}>
            <div className={s.providerHeader}>
              <span className={s.providerName}>
                {credential.label.trim() || `#${index + 1}`}
              </span>
              {quota && <Badge variant="warning">{t('settings.groups.quotaBadge')}</Badge>}
              <Button
                variant="ghost"
                size="sm"
                onClick={() => removeAt(index)}
                data-testid={`group-credential-delete-${index}`}
              >
                <Icon icon={Trash2} size={12} /> {t('settings.groups.delete')}
              </Button>
            </div>
            <div className={s.providerFields}>
              <div className={s.fieldRow}>
                <label className={s.fieldLabel}>{t('settings.groups.credentialLabel')}</label>
                <Input
                  value={credential.label}
                  onChange={(e) => patchAt(index, { label: e.target.value })}
                  placeholder={t('settings.groups.credentialLabelPlaceholder')}
                  aria-label={t('settings.groups.credentialLabel')}
                  aria-invalid={credential.label.trim() ? undefined : true}
                />
              </div>
              {!credential.label.trim() && (
                <p className={s.fetchHint} data-failed>
                  {t('settings.groups.credentialLabelRequired')}
                </p>
              )}
              <div className={s.fieldRow}>
                <label className={s.fieldLabel}>{t('settings.groups.credentialApiKey')}</label>
                <Input
                  type={showKey ? 'text' : 'password'}
                  value={credential.apiKey}
                  onChange={(e) => patchAt(index, { apiKey: e.target.value })}
                  placeholder="sk-…"
                  aria-label={t('settings.groups.credentialApiKey')}
                />
              </div>
              <div className={s.fieldRow}>
                <label className={s.fieldLabel}>{t('settings.groups.credentialBaseUrl')}</label>
                <Input
                  value={credential.baseUrl}
                  onChange={(e) => patchAt(index, { baseUrl: e.target.value })}
                  placeholder="https://open.bigmodel.cn/api/paas/v4"
                  aria-label={t('settings.groups.credentialBaseUrl')}
                />
              </div>
              <div className={s.fieldRow}>
                <label className={s.fieldLabel}>{t('settings.groups.credentialModel')}</label>
                <Input
                  value={credential.model}
                  onChange={(e) => patchAt(index, { model: e.target.value })}
                  placeholder="GLM-5.3-Flash"
                  aria-label={t('settings.groups.credentialModel')}
                />
              </div>
              <div className={s.fieldRow}>
                <label className={s.fieldLabel}>{t('settings.groups.credentialWeight')}</label>
                <Input
                  value={String(credential.weight)}
                  onChange={(e) => {
                    const raw = e.target.value.trim();
                    patchAt(index, { weight: raw === '' ? 1 : Math.max(0, Math.floor(Number(raw) || 0)) });
                  }}
                  inputMode="numeric"
                  aria-label={t('settings.groups.credentialWeight')}
                />
              </div>
              <div className={s.fieldRow}>
                <label className={s.fieldLabel}>{t('settings.groups.quotaCheckVia')}</label>
                <span className={s.modelFetchRow}>
                  <Select
                    value={quota?.checkVia ?? ''}
                    onChange={(e) => patchCheckVia(index, e.target.value)}
                    aria-label={t('settings.groups.quotaCheckVia')}
                    data-testid={`credential-check-via-${index}`}
                  >
                    <option value="">{t('settings.groups.quotaCheckViaNone')}</option>
                    {QUOTA_SOURCES.map((source) => (
                      <option key={source.value} value={source.value}>
                        {source.label}
                      </option>
                    ))}
                  </Select>
                  <BalanceChip
                    baseUrl={credential.baseUrl.trim()}
                    apiKey={credential.apiKey.trim()}
                    checkVia={quota?.checkVia ?? ''}
                  />
                </span>
              </div>
              {quota?.checkVia && (
                <p className={s.fetchHint}>{t('settings.groups.quotaCheckViaHint')}</p>
              )}
              <div className={s.fieldRow}>
                <label className={s.fieldLabel}>{t('settings.groups.credentialQuota')}</label>
                <span className={s.modelFetchRow}>
                  <Input
                    value={quota ? String(quota.windowSecs) : ''}
                    onChange={(e) => patchQuota(index, 'windowSecs', e.target.value)}
                    placeholder={quota?.checkVia ? '86400' : '18000'}
                    inputMode="numeric"
                    aria-label={t('settings.groups.quotaWindowSecs')}
                  />
                  <Input
                    value={quota ? String(quota.maxTokens) : ''}
                    onChange={(e) => patchQuota(index, 'maxTokens', e.target.value)}
                    placeholder={quota?.checkVia ? '0' : '100000'}
                    inputMode="numeric"
                    aria-label={t('settings.groups.quotaMaxTokens')}
                  />
                </span>
              </div>
              {quotaIncomplete && (
                <p className={s.fetchHint} data-failed>
                  {t('settings.groups.quotaIncomplete')}
                </p>
              )}
            </div>
          </div>
        );
      })}
    </div>
  );
}

export interface GroupCredentialsEditorProps {
  credentials: GroupCredentialEntry[];
  onChange: (next: GroupCredentialEntry[]) => void;
}
