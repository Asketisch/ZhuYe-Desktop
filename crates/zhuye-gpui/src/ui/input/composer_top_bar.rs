//! 输入卡顶栏上下文行（工作区切换 / 分支切换 / Worktree 隔离开关）。

use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{Disableable as _, Icon, IconName};
use gpui_kit::{
    Anchor, AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Styled, div,
    prelude::FluentBuilder as _, px,
};

use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::stores::types::WorktreeIntent;
use crate::theme::tokens::{RADIUS_XS, ZhuyeTheme};
use crate::ui::input::picker_popups::render_picker_popover;
use crate::ui::input::pickers::{ActivePicker, ComposerPickersState};
use crate::ui::primitives::tr;

/// 渲染输入卡顶栏（工作区名字 + 非 Git 仓库或无工作区时隐藏分支与 Worktree 开关）。
pub(crate) fn render_composer_top_bar(
    pickers: &gpui_kit::Entity<ComposerPickersState>,
    t: &ZhuyeTheme,
    cx: &App,
) -> AnyElement {
    let st = pickers.read(cx);
    let current_ws = cx
        .try_global::<HostRuntime>()
        .and_then(|rt| rt.agent.active_workspace())
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let ws_name = current_ws
        .rsplit(['/', '\\'])
        .find(|s| !s.is_empty())
        .unwrap_or(&current_ws)
        .to_string();
    let is_git_repo = !current_ws.is_empty() && st.git_status.as_ref().is_some_and(|g| g.is_repo);
    let branch_label = st
        .git_status
        .as_ref()
        .filter(|g| is_git_repo && g.is_repo)
        .and_then(|g| g.branch.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let (turns_empty, worktree_intent) = cx
        .try_global::<AgentStoreHandle>()
        .map(|h| {
            let state = &h.0.read(cx).state;
            (state.turns.is_empty(), state.worktree_intent.clone())
        })
        .unwrap_or((true, None));
    let in_worktree = !current_ws.is_empty()
        && st.worktrees.iter().any(|w| {
            w.isolated && w.path.trim_end_matches('/') == current_ws.trim_end_matches('/')
        });

    let (ent_ws, ent_br) = (pickers.clone(), pickers.clone());

    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .px(px(10.0))
        .py(px(5.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child({
                    let ws_pill = top_pill(
                        "top-ws-pill",
                        IconName::Folder,
                        if ws_name.is_empty() {
                            tr("composer.top.noWorkspace", cx)
                        } else {
                            ws_name
                        },
                        st.active_picker == Some(ActivePicker::Workspace),
                        t,
                    )
                    .into_any_element();
                    render_picker_popover(
                        "top-ws-popover",
                        ActivePicker::Workspace,
                        Anchor::BottomLeft,
                        &ent_ws,
                        move |_, _| ws_pill,
                        cx,
                    )
                })
                .when_some(branch_label, |row, br| {
                    let br_pill = top_pill(
                        "top-branch-pill",
                        IconName::Frame,
                        br,
                        st.active_picker == Some(ActivePicker::Branch),
                        t,
                    )
                    .into_any_element();
                    row.child(render_picker_popover(
                        "top-branch-popover",
                        ActivePicker::Branch,
                        Anchor::BottomLeft,
                        &ent_br,
                        move |_, _| br_pill,
                        cx,
                    ))
                }),
        )
        .when(is_git_repo && (turns_empty || in_worktree), |bar| {
            bar.child(
                div()
                    .id("top-worktree-toggle")
                    .debug_selector(|| "top-worktree-toggle".into())
                    .flex()
                    .items_center()
                    .px(px(4.0))
                    .py(px(1.5))
                    .rounded(px(RADIUS_XS))
                    .text_size(px(t.fs_xs))
                    .text_color(if in_worktree || worktree_intent.is_some() {
                        t.accent
                    } else {
                        t.fg_3
                    })
                    .child(
                        Checkbox::new("top-worktree-checkbox")
                            .checked(in_worktree || worktree_intent.is_some())
                            .disabled(in_worktree)
                            .label(tr("composer.worktree.label", cx))
                            .on_change(move |checked, _, cx| {
                                if in_worktree {
                                    return;
                                }
                                if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                                    h.0.update(cx, |store, cx| {
                                        store.state.worktree_intent = if *checked {
                                            Some(WorktreeIntent::Auto)
                                        } else {
                                            None
                                        };
                                        cx.notify();
                                    });
                                }
                            }),
                    ),
            )
        })
        .into_any_element()
}

fn top_pill(
    id: &'static str,
    icon: IconName,
    label: String,
    active: bool,
    t: &ZhuyeTheme,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let hover = t.fill;
    let (bg, border, fg) = if active {
        (t.accent_soft, t.accent_line, t.accent)
    } else {
        (t.surface_2, t.line, t.fg_2)
    };
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .flex()
        .items_center()
        .gap(px(4.0))
        .px(px(7.0))
        .py(px(2.5))
        .rounded(px(RADIUS_XS))
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_size(px(t.fs_xs))
        .text_color(fg)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(Icon::new(icon).size(px(11.0)).text_color(t.fg_3))
        .child(label)
}
