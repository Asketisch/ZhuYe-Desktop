/**
 * ProviderAvatar —— 模型组头像：内置第一方 provider 图标（离线可用）。
 *
 * v1.12 本地化后无网络失败路径,失败只剩「登记表未收录」一种:
 * 彩色 SVG（-color）走 <img> 直出;单色 SVG 走 CSS mask 跟随主题色
 * （避免暗色主题黑块）;未识别回退字母 monogram。
 */
import { Badge } from '@/features/harness/design-system';
import { providerIconMeta, providerKeyOf } from '@/logic/harness/settings/config/providerIcon';
import s from '@/render/harness/settings/SettingsView.module.css';

export interface ProviderAvatarProps {
  group: { id: string; label: string; endpoint: string; baseUrl: string };
  /** 展示名首字（回退 monogram）。 */
  letter: string;
}

export function ProviderAvatar({ group, letter }: ProviderAvatarProps) {
  const meta = providerIconMeta(group);
  if (!meta) {
    return <span className={s.gNavAvatar}>{letter}</span>;
  }
  const url = `/icons/providers/${meta.file}`;
  return (
    <span className={s.gNavAvatar}>
      {meta.mono ? (
        // 单色品牌标:mask 跟随 currentColor（按钮文字色随主题）。
        <span
          aria-hidden
          data-testid="provider-icon"
          style={{
            display: 'block',
            width: 18,
            height: 18,
            backgroundColor: 'currentColor',
            maskImage: `url(${url})`,
            WebkitMaskImage: `url(${url})`,
            maskSize: 'contain',
            WebkitMaskSize: 'contain',
            maskRepeat: 'no-repeat',
            WebkitMaskRepeat: 'no-repeat',
            maskPosition: 'center',
            WebkitMaskPosition: 'center',
          }}
        />
      ) : (
        <img
          src={url}
          alt=""
          width={18}
          height={18}
          loading="lazy"
          data-testid="provider-icon"
          style={{ display: 'block', width: 18, height: 18 }}
        />
      )}
    </span>
  );
}

export interface ProviderDetectedChipProps {
  id: string;
  label: string;
  endpoint: string;
  baseUrl: string;
}

/** 识别徽标 —— 按表单当前值实时识别 provider（「填入模型组时有图标」
 * 的编辑面；未识别不渲染）。GroupDetail 的 base_url 行内消费。 */
export function ProviderDetectedChip({ id, label, endpoint, baseUrl }: ProviderDetectedChipProps) {
  const key = providerKeyOf({ id, label, endpoint, baseUrl });
  if (!key) return null;
  return (
    <Badge variant="info" data-testid="group-provider-detected">
      {key}
    </Badge>
  );
}
