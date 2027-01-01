//! 检查器 Git 摘要标签页渲染辅助函数。

use std::collections::{HashMap, HashSet};

use gpui_kit::component::diff::DiffState;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::git::{GitLogEntry, GitStatus};

use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::primitives::{TargetUiCallback, UnitUiCallback, badge_pill, pill_btn, tr, tr_vars};
use crate::widgets::code_diff::{DiffFileSection, build_gpui_diff_element, parse_patch_files};

/// 检查器 Git 面板事件回调。
pub(crate) struct InspectorGitCallbacks {
    pub on_refresh: UnitUiCallback,
    pub on_toggle_file: TargetUiCallback,
}

/// 触发检查器 Git 状态、日志与默认折叠 diff 分段异步刷新（无工作区时保持为空）。
pub(super) fn spawn_refresh_git(
    view: &mut super::InspectorView,
    cx: &mut gpui_kit::Context<super::InspectorView>,
) {
    let Some(host) = cx.try_global::<crate::app::HostRuntime>().cloned() else {
        return;
    };
    let expected_ws = crate::ui::workspace_tokens::active_workspace_path(cx);
    if expected_ws.is_none() {
        view.git_loading = false;
        view.git_status = None;
        view.git_log.clear();
        view.git_diff_sections.clear();
        view.expanded_git_files.clear();
        view.git_error = None;
        cx.notify();
        return;
    }
    view.git_loading = true;
    cx.notify();
    cx.spawn(async move |weak, cx| {
        let agent = host.agent.clone();
        let res = host
            .spawn(async move {
                let status = zhuye_desktop_host::services::git::git_status_async(&agent).await?;
                let (diff, log) = if status.is_repo {
                    let d = zhuye_desktop_host::services::git::git_working_tree_diff_async(
                        &agent,
                        &status.entries,
                    )
                    .await
                    .unwrap_or_default();
                    let l = zhuye_desktop_host::services::git::git_log_async(&agent, Some(10))
                        .await
                        .unwrap_or_default();
                    (d, l)
                } else {
                    (String::new(), Vec::new())
                };
                Ok::<_, zhuye_desktop_host::error::HostError>((status, diff, log))
            })
            .await;
        let _ = weak.update(cx, |this, cx| {
            let current_ws = crate::ui::workspace_tokens::active_workspace_path(cx);
            let same_ws = match (current_ws.as_deref(), expected_ws.as_deref()) {
                (Some(current), Some(expected)) => {
                    current == expected
                        || crate::ui::workspace_tokens::path_str_eq(current, expected)
                }
                (None, None) => true,
                _ => false,
            };
            if !same_ws {
                // 路径已切换：丢弃过期结果，并在检查器仍可见时按新路径重拉，避免 git_loading 卡住。
                this.git_loading = false;
                if super::is_inspector_visible(cx) {
                    spawn_refresh_git(this, cx);
                } else {
                    cx.notify();
                }
                return;
            }
            this.git_loading = false;
            match res {
                Ok(Ok((status, diff, log))) => {
                    let sections = build_diff_sections_map(&diff);
                    this.expanded_git_files
                        .retain(|p| status.entries.iter().any(|e| &e.path == p));
                    this.git_diff_sections = sections;
                    this.git_status = Some(status);
                    this.git_log = log;
                    this.git_error = None;
                }
                Ok(Err(e)) => this.git_error = Some(e.msg),
                Err(e) => this.git_error = Some(e.to_string()),
            }
            cx.notify();
        });
    })
    .detach();
}

/// 解析 unified patch 为按归一化路径索引的 `DiffFileSection` 映射。
pub(crate) fn build_diff_sections_map(patch: &str) -> HashMap<String, DiffFileSection> {
    let Ok(files) = parse_patch_files(patch, None) else {
        return HashMap::new();
    };
    DiffFileSection::from_diff_files(files)
        .into_iter()
        .map(|sec| (DiffFileSection::match_key(&sec.path).to_string(), sec))
        .collect()
}

/// 为当前展开的文件懒创建 `DiffState` 与视口高度。
pub(crate) fn prepare_expanded_diffs(
    sections: &mut HashMap<String, DiffFileSection>,
    expanded: &HashSet<String>,
    cx: &mut App,
) -> HashMap<String, (Entity<DiffState>, f32)> {
    let mut out = HashMap::new();
    for path in expanded {
        let key = DiffFileSection::match_key(path);
        if let Some(sec) = sections.get_mut(key) {
            let st = sec.ensure_state(false, cx);
            out.insert(path.clone(), (st, sec.viewport_height(260.0)));
        }
    }
    out
}

/// 渲染检查器内部「Git」分栏内容（分支 / 默认折叠的变更文件红删绿增列表 / 最近提交）。
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_inspector_git_panel(
    status: Option<&GitStatus>,
    log: &[GitLogEntry],
    diff_sections: &HashMap<String, DiffFileSection>,
    expanded_files: &HashSet<String>,
    expanded_diffs: &HashMap<String, (Entity<DiffState>, f32)>,
    loading: bool,
    error: Option<&str>,
    t: &ZhuyeTheme,
    cx: &App,
    cb: InspectorGitCallbacks,
) -> AnyElement {
    let InspectorGitCallbacks {
        on_refresh,
        on_toggle_file,
    } = cb;
    div()
        .id("insp-git-scroll")
        .size_full()
        .overflow_y_scrollbar()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .p(px(12.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(t.fs_sm))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(t.fg)
                        .child(match status {
                            Some(st) if st.is_repo => format!(
                                "{}{}",
                                st.branch.clone().unwrap_or_else(|| "HEAD".to_string()),
                                if st.ahead + st.behind > 0 {
                                    format!("  ↑{} ↓{}", st.ahead, st.behind)
                                } else {
                                    String::new()
                                }
                            ),
                            _ => tr("git.notRepo", cx),
                        }),
                )
                .child(
                    pill_btn(
                        "inspector-git-refresh",
                        if loading { "..." } else { "↻" },
                        false,
                        t,
                    )
                    .on_click(move |_, window, cx| on_refresh(window, cx)),
                ),
        )
        .when_some(error.map(str::to_string), |this, err| {
            this.child(div().text_size(px(t.fs_sm)).text_color(t.danger).child(err))
        })
        .when_some(status.cloned(), |this, st| {
            this.when(st.is_repo, |el| {
                el.child(
                    inspector_card(
                        tr_vars(
                            "inspector.git.changesCount",
                            &[("count", st.entries.len().to_string())],
                            cx,
                        ),
                        t,
                    )
                    .child(if st.entries.is_empty() {
                        div()
                            .text_size(px(t.fs_sm))
                            .text_color(t.fg_4)
                            .child(tr("git.clean", cx))
                            .into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .children(st.entries.iter().take(200).enumerate().map(
                                |(idx, entry)| {
                                    let match_key = DiffFileSection::match_key(&entry.path);
                                    let sec = diff_sections.get(match_key);
                                    let added = if entry.added > 0 || entry.removed > 0 {
                                        entry.added
                                    } else {
                                        sec.map_or(0, |s| s.added)
                                    };
                                    let removed = if entry.added > 0 || entry.removed > 0 {
                                        entry.removed
                                    } else {
                                        sec.map_or(0, |s| s.removed)
                                    };
                                    let can_expand = sec.is_some();
                                    let is_open =
                                        can_expand && expanded_files.contains(&entry.path);
                                    let row_diff = is_open
                                        .then(|| expanded_diffs.get(&entry.path).cloned())
                                        .flatten();
                                    let click_path = entry.path.clone();
                                    let toggle_cb = on_toggle_file.clone();
                                    let hover = t.fill;
                                    let row_id = format!("insp-chg-row-{idx}");
                                    let row_dbg = row_id.clone();

                                    div()
                                        .rounded(px(RADIUS_XS))
                                        .border_1()
                                        .border_color(if is_open { t.accent_line } else { t.line })
                                        .bg(t.bg_2)
                                        .overflow_hidden()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .id(gpui_kit::SharedString::from(row_id))
                                                .debug_selector(move || row_dbg.clone())
                                                .px(px(6.0))
                                                .py(px(4.0))
                                                .flex()
                                                .items_center()
                                                .gap(px(5.0))
                                                .text_size(px(t.fs_xs))
                                                .when(can_expand, |row| {
                                                    row.cursor_pointer()
                                                        .hover(move |s| s.bg(hover))
                                                        .on_click(move |_, w, cx| {
                                                            toggle_cb(click_path.clone(), w, cx);
                                                        })
                                                })
                                                .child(if can_expand {
                                                    Icon::new(if is_open {
                                                        IconName::ChevronDown
                                                    } else {
                                                        IconName::ChevronRight
                                                    })
                                                    .size(px(11.0))
                                                    .text_color(t.fg_3)
                                                    .into_any_element()
                                                } else {
                                                    div().w(px(11.0)).into_any_element()
                                                })
                                                .child(badge_pill(
                                                    entry.status.clone(),
                                                    if entry.staged { t.ok_bg } else { t.fill },
                                                    if entry.staged { t.ok } else { t.fg_2 },
                                                    t,
                                                ))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_color(t.fg_2)
                                                        .child(entry.path.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .px(px(4.0))
                                                        .py(px(1.0))
                                                        .rounded(px(RADIUS_XS))
                                                        .bg(t.diff_add_bg)
                                                        .text_color(t.diff_add_fg)
                                                        .child(format!("+{added}")),
                                                )
                                                .child(
                                                    div()
                                                        .px(px(4.0))
                                                        .py(px(1.0))
                                                        .rounded(px(RADIUS_XS))
                                                        .bg(t.diff_del_bg)
                                                        .text_color(t.diff_del_fg)
                                                        .child(format!("−{removed}")),
                                                ),
                                        )
                                        .when_some(row_diff, |card, (diff_st, vh)| {
                                            card.child(
                                                div()
                                                    .w_full()
                                                    .h(px(vh))
                                                    .border_t_1()
                                                    .border_color(t.line)
                                                    .child(
                                                        build_gpui_diff_element(
                                                            &diff_st, false, true,
                                                        )
                                                        .size_full(),
                                                    ),
                                            )
                                        })
                                },
                            ))
                            .into_any_element()
                    }),
                )
            })
        })
        .when(!log.is_empty(), |this| {
            this.child(
                inspector_card(tr("inspector.git.recentCommits", cx), t).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .children(log.iter().map(|entry| {
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(px(t.fs_xs))
                                .child(badge_pill(entry.short_hash.clone(), t.fill, t.accent, t))
                                .child(
                                    div()
                                        .flex_1()
                                        .overflow_hidden()
                                        .text_color(t.fg_2)
                                        .child(entry.subject.clone()),
                                )
                        })),
                ),
            )
        })
        .into_any_element()
}

pub(crate) fn inspector_card(title: impl Into<String>, t: &ZhuyeTheme) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .p(px(10.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .child(
            div()
                .text_size(px(t.fs_xs))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(t.fg_3)
                .child(title.into()),
        )
}

/// 渲染检查器 MCP/LSP 服务状态摘要行。
pub(crate) fn server_row(name: &str, ok: bool, count: usize, t: &ZhuyeTheme) -> gpui_kit::Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .text_size(px(t.fs_sm))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(div().w(px(6.0)).h(px(6.0)).rounded(px(99.0)).bg(if ok {
                    t.ok
                } else {
                    t.danger
                }))
                .child(div().text_color(t.fg_2).child(name.to_string())),
        )
        .child(badge_pill(count.to_string(), t.fill, t.fg_3, t))
}

/// 渲染检查器顶部紧凑分栏标签按钮。
pub(crate) fn tab_chip(
    id: &'static str,
    label: String,
    active: bool,
    t: &ZhuyeTheme,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let hover = t.fill;
    div()
        .id(id)
        .px(px(8.0))
        .py(px(3.0))
        .rounded(px(RADIUS_SM))
        .bg(if active {
            t.accent_soft
        } else {
            t.bg.opacity(0.0)
        })
        .text_color(if active { t.accent } else { t.fg_3 })
        .text_size(px(t.fs_sm))
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(label)
}
