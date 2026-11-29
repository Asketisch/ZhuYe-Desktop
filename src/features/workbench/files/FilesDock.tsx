/**
 * FilesDock —— 右 dock「文件」面板入口（DockPanel 的 files 档）。
 *
 * 组合：逻辑（useFilesDockController）→ 展示（FilesDockView）。
 * 展示层按仓库分层约定不感知逻辑层类型，这里做一次显式的 props 映射；
 * 文案已全部在 controller 内翻译完成。预览正文渲染器（CodeMirror 6 只读
 * 查看器）同样只能在 features 层引用，经 previewSlot 注入视图。
 */
import { useFilesDockController } from '@/logic/workbench/files/useFilesDockController';
import { FilesDockView } from '@/render/workbench/files/FilesDockView';
import { CodeViewer } from './CodeViewer';

export function FilesDock() {
  const ctrl = useFilesDockController();
  // 正文节点：ready 分支挂 CodeMirror 只读查看器（绝对路径供语言解析）。
  const previewSlot =
    ctrl.preview.kind === 'ready' ? (
      <CodeViewer path={ctrl.selectedPath ?? ctrl.preview.path} text={ctrl.preview.text} />
    ) : null;
  return (
    <FilesDockView
      title={ctrl.title}
      subtitle={ctrl.subtitle}
      refreshLabel={ctrl.refreshLabel}
      toggleLabel={ctrl.toggleLabel}
      treeCollapsed={ctrl.treeCollapsed}
      treeHint={ctrl.treeHint}
      nodes={ctrl.tree}
      filters={ctrl.filters}
      activeFilter={ctrl.filter}
      selectedPath={ctrl.selectedPath}
      preview={ctrl.preview}
      previewSlot={previewSlot}
      onToggleTree={ctrl.toggleTree}
      onRefresh={ctrl.refresh}
      onFilterChange={ctrl.setFilter}
      onOpenFile={ctrl.selectFile}
      onToggleDir={ctrl.toggleDir}
    />
  );
}
