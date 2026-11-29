/**
 * CodeViewer —— CodeMirror 6 只读查看器（右 dock 文件预览用）。
 *
 * 与 CodeMirrorEditor（可编辑 + hunk 装饰）共用 `languageForPath`：
 * `@codemirror/language-data` 按扩展名懒加载约 140 种语言，提供行号 +
 * 语法高亮，无编辑 / 历史 / 键位机器 —— 取代旧 Prism 预览（静态注册
 * 约 40 种扩展名，超限或未注册语言退回纯文本）。
 *
 * 正文上限（约 200KB 截断）由 useFilesDockController 负责后传入；
 * 本组件不读 store / IPC（数据边界同 CodeMirrorEditor）。
 */
import { useEffect, useRef } from 'react';
import { Compartment, EditorState } from '@codemirror/state';
import { EditorView, lineNumbers } from '@codemirror/view';
import { languageForPath } from './CodeMirrorEditor';
import s from '@/render/workbench/files/CodeMirrorEditor.module.css';

export interface CodeViewerProps {
  /** 文件路径（仅用于按扩展名选语法）。 */
  path: string;
  /** 预览正文（已截断）。 */
  text: string;
}

export function CodeViewer({ path, text }: CodeViewerProps) {
  const hostRef = useRef<HTMLDivElement | null>(null);
  const viewRef = useRef<EditorView | null>(null);
  const langCompartment = useRef(new Compartment());

  // 创建视图（一次）；卸载销毁。
  useEffect(() => {
    if (!hostRef.current || viewRef.current) return;
    const view = new EditorView({
      parent: hostRef.current,
      state: EditorState.create({
        doc: text,
        extensions: [
          lineNumbers(),
          EditorState.readOnly.of(true),
          EditorView.editable.of(false),
          langCompartment.current.of([]),
          EditorView.theme({
            '&': { fontSize: '12px', backgroundColor: 'transparent', color: 'var(--fg)' },
            '.cm-content': { fontFamily: 'var(--font-mono)', paddingBottom: '24px', caretColor: 'transparent' },
            '.cm-gutters': {
              backgroundColor: 'transparent',
              color: 'var(--fg-3)',
              border: 'none',
              borderRight: '1px solid var(--line)',
            },
            '.cm-activeLine': { backgroundColor: 'transparent' },
          }),
        ],
      }),
    });
    viewRef.current = view;
    return () => {
      view.destroy();
      viewRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // path → 语言懒加载（stale 守卫同 CodeMirrorEditor：快速切文件时旧
  // desc.load() 的 resolve 不得把新文件语言覆盖回旧语言）。
  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    const desc = languageForPath(path);
    let stale = false;
    if (desc) {
      void desc.load().then((support) => {
        if (stale || viewRef.current !== view) return;
        view.dispatch({ effects: langCompartment.current.reconfigure(support) });
      });
    } else {
      view.dispatch({ effects: langCompartment.current.reconfigure([]) });
    }
    return () => {
      stale = true;
    };
  }, [path]);

  // text 变化整体替换缓冲（切文件 / 刷新）。
  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    if (view.state.doc.toString() !== text) {
      view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: text } });
    }
  }, [text]);

  return (
    // 沿用旧 <pre> 的 testid，测试与 e2e 断言不因渲染器替换而断裂。
    <div className={s.root} data-testid="files-dock-code">
      <div ref={hostRef} className={s.host} />
    </div>
  );
}
