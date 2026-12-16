//! 检查器 `Render` 实现：顶部 Overview / Git 页签条与内容区切换。

use std::rc::Rc;

use gpui_kit::{
    Context, IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled,
    Window, div, px,
};

use super::InspectorView;
use crate::stores::{InspectorTab, ShellUiHandle};
use crate::ui::harness::inspector_git::{
    InspectorGitCallbacks, render_inspector_git_panel, tab_chip,
};
use crate::ui::nav::ShellActions;
use crate::ui::primitives::{theme, tr};

impl Render for InspectorView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let tab = cx
            .try_global::<ShellUiHandle>()
            .map(|h| h.0.read(cx).inspector_tab)
            .unwrap_or(InspectorTab::Overview);

        let weak = cx.entity().downgrade();
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .px(px(12.0))
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(t.line)
                    .child(
                        tab_chip(
                            "insp-tab-overview",
                            tr("inspector.tab.overview", cx),
                            tab == InspectorTab::Overview,
                            &t,
                        )
                        .on_click(|_, _, cx| {
                            ShellActions::set_inspector_tab(InspectorTab::Overview, cx)
                        }),
                    )
                    .child(
                        tab_chip(
                            "insp-tab-git",
                            tr("inspector.tab.git", cx),
                            tab == InspectorTab::Changes,
                            &t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            ShellActions::set_inspector_tab(InspectorTab::Changes, cx);
                            this.refresh_git(cx);
                        })),
                    ),
            )
            .child(div().flex_1().overflow_hidden().child(match tab {
                InspectorTab::Changes => {
                    let expanded_diffs = self.prepare_git_diff_states(cx);
                    let w2 = cx.entity().downgrade();
                    render_inspector_git_panel(
                        self.git_status.as_ref(),
                        &self.git_log,
                        &self.git_diff_sections,
                        &self.expanded_git_files,
                        &expanded_diffs,
                        self.git_loading,
                        self.git_error.as_deref(),
                        &t,
                        cx,
                        InspectorGitCallbacks {
                            on_refresh: Box::new(move |_, cx| {
                                let _ = weak.update(cx, |this, cx| this.refresh_git(cx));
                            }),
                            on_toggle_file: Rc::new(move |path, _, cx| {
                                let _ = w2.update(cx, |this, cx| this.toggle_git_file(&path, cx));
                            }),
                        },
                    )
                }
                InspectorTab::Overview => self.render_overview(&t, cx).into_any_element(),
            }))
    }
}
