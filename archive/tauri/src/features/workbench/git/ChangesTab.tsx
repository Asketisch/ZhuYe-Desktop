/**
 * ChangesTab —— 工作区 git diff（右 dock「审查」标签本体）。
 *
 * 自 Inspector.tsx 抽出：检查器去重后「改动」子页签移除（与审查标签
 * 重复），本组件成为审查标签的独立实现。testid 保持 `inspector-changes`
 * 不变，既有测试断言不断链。
 */
import { useEffect, useState } from 'react';
import { useI18n } from '@/utils/i18n';
import { zhuye_git_diff } from '@/utils/commands/workbench/git';
import { DiffViewer } from './DiffViewer';
import s from '@/render/workbench/git/ChangesTab.module.css';

export function ChangesTab() {
  const { t } = useI18n();
  const [diff, setDiff] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    zhuye_git_diff(false)
      .then((d) => {
        if (!cancelled) setDiff(d);
      })
      .catch(() => {
        if (!cancelled) setDiff('');
      });
    return () => {
      cancelled = true;
    };
  }, []);

  return (
    <div className={s.wrap} data-testid="inspector-changes">
      <pre className={s.pre}>
        <DiffViewer diff={diff ?? ''} emptyMessage={t('chat.diffEmpty')} />
      </pre>
    </div>
  );
}
