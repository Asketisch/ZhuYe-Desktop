//! 右侧 Dock 子面板渲染（Agents / Usage / Files / Launcher）。

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::files::DirEntry;

use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::nav::NavController;
use crate::ui::primitives::{
    format_compact_tokens, icon_btn_tip, pill_btn, subagent_state_badge, tr, tr_vars,
};
use crate::widgets::code_diff::CodeViewerView;

/// 渲染「子代理」标签页内容（顶部置顶嵌入式浏览器实时预览卡）。
pub(crate) fn render_agents_tab(t: &ZhuyeTheme, cx: &App) -> AnyElement {
    let live_browser = crate::widgets::browser::live_preview::render_browser_live_preview_card(
        "dock-agents",
        164.0,
        t,
        cx,
    );
    let has_live = live_browser.is_some();
    let (last_status, feed) = cx
        .try_global::<AgentStoreHandle>()
        .map(|h| {
            let sub = h.0.read(cx).state().subagents();
            (
                sub.last_status.clone().unwrap_or_default(),
                sub.feed.clone(),
            )
        })
        .unwrap_or_default();

    div()
        .id("dock-agents-scroll")
        .size_full()
        .overflow_y_scrollbar()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .p(px(12.0))
        .when_some(live_browser, |this, card| this.child(card))
        .when(
            !has_live && last_status.is_empty() && feed.is_empty(),
            |this| {
                this.child(
                    div()
                        .py(px(24.0))
                        .flex()
                        .justify_center()
                        .text_size(px(t.fs_sm))
                        .text_color(t.fg_4)
                        .child(tr("common.none", cx)),
                )
            },
        )
        .children(last_status.into_iter().map(|child| {
            let is_running = matches!(
                child.state,
                zhuye_protocol::event_msg::SubagentRunStateMirror::Running
            );
            let child_id = child.child_id.clone();
            div()
                .p(px(8.0))
                .rounded(px(RADIUS_MD))
                .bg(t.surface)
                .border_1()
                .border_color(t.line)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(px(t.fs_sm))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(t.fg)
                                .child(child.role)
                                .child(subagent_state_badge(child.state, false, t, cx)),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_4)
                                .child(tr_vars(
                                    "dock.agents.iter",
                                    &[
                                        ("id", child.child_id.clone()),
                                        ("iter", child.iteration.to_string()),
                                    ],
                                    cx,
                                )),
                        ),
                )
                .when(is_running, |this| {
                    this.child(
                        pill_btn(
                            gpui_kit::SharedString::from(format!("stop-child-{child_id}")),
                            tr("composer.stop", cx),
                            false,
                            t,
                        )
                        .on_click(move |_, _, cx| {
                            if let (Some(host), Some(h)) = (
                                cx.try_global::<HostRuntime>().cloned(),
                                cx.try_global::<AgentStoreHandle>().cloned(),
                            ) {
                                h.0.update(cx, |s, _| {
                                    s.interrupt(Some(child_id.clone()), host.agent.clone());
                                });
                            }
                        }),
                    )
                })
        }))
        .children(feed.into_iter().rev().take(20).map(|entry| {
            div()
                .p(px(8.0))
                .rounded(px(RADIUS_SM))
                .bg(t.surface_2)
                .border_1()
                .border_color(t.line)
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.accent)
                        .child(format!("{} ({})", entry.role, entry.child_id)),
                )
                .child(
                    div()
                        .text_size(px(t.fs_sm))
                        .text_color(t.fg_2)
                        .child(entry.text),
                )
        }))
        .into_any_element()
}

/// 渲染当前会话「用量」摘要卡（已合入检查器概览面板）。
pub(crate) fn render_usage_summary_card(t: &ZhuyeTheme, cx: &App) -> AnyElement {
    let tokens = cx
        .try_global::<AgentStoreHandle>()
        .and_then(|h| h.0.read(cx).state().tokens().cloned());

    match tokens {
        None => div()
            .py(px(4.0))
            .text_size(px(t.fs_sm))
            .text_color(t.fg_4)
            .child(tr("common.none", cx))
            .into_any_element(),
        Some(tk) => div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(usage_row(
                tr("harness.usage.total", cx),
                format_compact_tokens(tk.session_total),
                t,
            ))
            .child(usage_row(
                tr("usage.cost", cx),
                tk.display_cost()
                    .map_or_else(|| "—".to_string(), |c| format!("${c:.4}")),
                t,
            ))
            .child(usage_row(
                format!(
                    "{} / {}",
                    tr("inspector.tokenInput", cx),
                    tr("inspector.tokenOutput", cx)
                ),
                format!("{} / {}", tk.turn.input, tk.turn.output),
                t,
            ))
            .child(usage_row(
                tr("harness.usage.cached", cx),
                tr_vars(
                    "dock.usage.cacheWrite",
                    &[
                        ("cached", tk.turn.cached.to_string()),
                        ("write", tk.turn.cache_write.to_string()),
                    ],
                    cx,
                ),
                t,
            ))
            .when_some(
                {
                    let session_in: u64 = tk.by_model.values().map(|b| b.input).sum();
                    let session_cached: u64 = tk.by_model.values().map(|b| b.cached).sum();
                    (session_in > 0).then(|| {
                        let pct = (session_cached as f64 / session_in as f64) * 100.0;
                        format!(
                            "{pct:.1}% ({} / {})",
                            format_compact_tokens(session_cached),
                            format_compact_tokens(session_in)
                        )
                    })
                },
                |col, hit| col.child(usage_row(tr("usage.cachedHitCol", cx), hit, t)),
            )
            .children(tk.by_model.iter().map(|(model, bucket)| {
                let value = match bucket.display_cost() {
                    Some(cost) => tr_vars(
                        "dock.usage.calls",
                        &[
                            ("total", format_compact_tokens(bucket.total)),
                            ("cost", format!("{cost:.4}")),
                            ("calls", bucket.calls.to_string()),
                        ],
                        cx,
                    ),
                    None => tr_vars(
                        "dock.usage.callsUnpriced",
                        &[
                            ("total", format_compact_tokens(bucket.total)),
                            ("calls", bucket.calls.to_string()),
                        ],
                        cx,
                    ),
                };
                usage_row(model, value, t)
            }))
            .into_any_element(),
    }
}

/// 渲染工作区快览「文件」左右分栏：左侧文件树，点击文件后在右侧展开代码预览窗格。
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_files_split<FPick, FClose>(
    entries: &[DirEntry],
    preview_path: Option<&str>,
    code_preview: Option<Entity<CodeViewerView>>,
    t: &ZhuyeTheme,
    cx: &App,
    on_pick: FPick,
    on_close_preview: FClose,
) -> AnyElement
where
    FPick: Fn(String, &mut Window, &mut App) + Clone + 'static,
    FClose: Fn(&mut Window, &mut App) + 'static,
{
    let has_preview = code_preview.is_some();
    let tree_list = render_files_list(entries, preview_path, t, on_pick);
    let preview_label = preview_path.unwrap_or_default().to_string();
    let open_ws_path = preview_label.clone();

    div()
        .id("dock-files-split")
        .debug_selector(|| "dock-files-split".into())
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .flex()
        .flex_row()
        .overflow_hidden()
        .child(if has_preview {
            div()
                .id("dock-files-tree-pane")
                .debug_selector(|| "dock-files-tree-pane".into())
                .w(px(210.0))
                .flex_shrink_0()
                .h_full()
                .min_h(px(0.0))
                .border_r_1()
                .border_color(t.line)
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(tree_list)
                .into_any_element()
        } else {
            div()
                .id("dock-files-tree-pane")
                .debug_selector(|| "dock-files-tree-pane".into())
                .flex_1()
                .min_w(px(0.0))
                .h_full()
                .min_h(px(0.0))
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(tree_list)
                .into_any_element()
        })
        .when_some(code_preview, |row, preview| {
            row.child(
                div()
                    .id("dock-file-preview-pane")
                    .debug_selector(|| "dock-file-preview-pane".into())
                    .flex_1()
                    .min_w(px(0.0))
                    .h_full()
                    .min_h(px(0.0))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .bg(t.bg)
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(6.0))
                            .border_b_1()
                            .border_color(t.line)
                            .bg(t.surface)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .overflow_hidden()
                                    .text_size(px(t.fs_xs))
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .text_color(t.fg_2)
                                    .child(preview_label),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(
                                        icon_btn_tip(
                                            "dock-preview-open-ws",
                                            IconName::Maximize,
                                            false,
                                            tr("nav.files", cx),
                                            t,
                                        )
                                        .on_click(
                                            move |_, _, cx| {
                                                NavController::open_workspace_file(
                                                    open_ws_path.clone(),
                                                    cx,
                                                );
                                            },
                                        ),
                                    )
                                    .child(
                                        icon_btn_tip(
                                            "dock-preview-close",
                                            IconName::Close,
                                            false,
                                            tr("common.close", cx),
                                            t,
                                        )
                                        .on_click(move |_, w, cx| on_close_preview(w, cx)),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h(px(0.0))
                            .w_full()
                            .overflow_hidden()
                            .child(preview),
                    ),
            )
        })
        .into_any_element()
}

/// 渲染工作区快览「文件」列表（高亮当前选中文件，配合右侧分栏展开预览）。
fn render_files_list<F>(
    entries: &[DirEntry],
    selected_path: Option<&str>,
    t: &ZhuyeTheme,
    on_pick: F,
) -> AnyElement
where
    F: Fn(String, &mut Window, &mut App) + Clone + 'static,
{
    let fill = t.fill;
    div()
        .id("dock-files-scroll")
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .overflow_y_scrollbar()
        .flex()
        .flex_col()
        .children(entries.iter().take(200).map(|entry| {
            let is_dir = entry.kind == "dir";
            let is_sel = selected_path == Some(entry.path.as_str());
            let path = entry.path.clone();
            let cb = on_pick.clone();
            let row_sel = gpui_kit::SharedString::from(format!("dock-file-{}", entry.path));
            let debug_name = row_sel.clone();
            div()
                .id(row_sel)
                .debug_selector(move || debug_name.to_string())
                .w_full()
                .flex()
                .items_center()
                .gap(px(6.0))
                .pl(px(12.0 + (entry.depth as f32) * 12.0))
                .pr(px(10.0))
                .py(px(4.0))
                .bg(if is_sel {
                    t.accent_bg
                } else {
                    t.bg.opacity(0.0)
                })
                .cursor_pointer()
                .hover(move |s| if is_sel { s } else { s.bg(fill) })
                .on_click(move |_, window, cx| {
                    if !is_dir {
                        cb(path.clone(), window, cx);
                    }
                })
                .child(
                    Icon::new(if is_dir {
                        IconName::Folder
                    } else {
                        IconName::FileText
                    })
                    .size(px(13.0))
                    .text_color(if is_dir || is_sel {
                        t.accent
                    } else {
                        t.fg_3
                    }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .overflow_hidden()
                        .text_size(px(t.fs_sm))
                        .text_color(if is_sel { t.fg } else { t.fg_2 })
                        .child(entry.name.clone()),
                )
        }))
        .into_any_element()
}

fn usage_row(label: impl AsRef<str>, value: String, t: &ZhuyeTheme) -> gpui_kit::Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .text_size(px(t.fs_sm))
        .child(div().text_color(t.fg_3).child(label.as_ref().to_string()))
        .child(div().text_color(t.fg).child(value))
}

/// PlanDock 增量刷新签名（过滤纯文本/工具流增量，仅在计划与权限状态改变时重绘）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PlanDockKey {
    plan_id_and_len: Option<(String, usize)>,
    draft_id_and_len: Option<(String, usize)>,
    pending_id: Option<(String, bool)>,
    permission_mode: String,
    running: bool,
}

pub(crate) fn read_plan_dock_key(st: &crate::stores::types::AgentState) -> PlanDockKey {
    PlanDockKey {
        plan_id_and_len: st.plan().map(|p| (p.plan_id.clone(), p.markdown.len())),
        draft_id_and_len: st
            .plan_draft()
            .map(|d| (d.draft_id.clone(), d.markdown.len())),
        pending_id: st.pending_plan().map(|p| {
            (
                p.id.clone(),
                p.kind == crate::stores::types::PendingPlanKind::Request,
            )
        }),
        permission_mode: st.permission_mode().to_string(),
        running: st
            .turns()
            .last()
            .is_some_and(|tn| tn.status == crate::stores::TurnRunStatus::Streaming),
    }
}
