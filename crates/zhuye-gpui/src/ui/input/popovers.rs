//! Composer 浮层弹窗与内联状态卡（`/` 斜杠命令 / `@` 文件引用 / `+` 附件菜单 / `!` Shell 面板 / 计划审批条）。

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::files::DirEntry;
use zhuye_protocol::PlanApprovalChoice;

use crate::app::HostRuntime;
use crate::stores::types::PendingPlanKind;
use crate::stores::{AgentStoreHandle, DockTabKind};
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::harness::plan_dock::approve_plan_global;
use crate::ui::input::slash::filter_slash_commands;
use crate::ui::nav::ShellActions;
use crate::ui::primitives::{badge_pill, fuzzy_score, pill_btn, tr, tr_vars};

/// 本地 `!` bang Shell 面板的一条运行记录。
#[derive(Debug, Clone)]
pub struct BangRunEntry {
    pub id: String,
    pub command: String,
    pub output: String,
    pub exit_code: Option<i32>,
    pub running: bool,
}

/// 计划审批快捷横条（置于输入卡内上方，取代全屏弹窗）。
pub(crate) fn render_plan_approval_bar(t: &ZhuyeTheme, cx: &App) -> AnyElement {
    let state = cx
        .try_global::<AgentStoreHandle>()
        .map(|h| h.0.read(cx).state.clone())
        .unwrap_or_default();
    let Some(pending) = state.pending_plan else {
        return div().into_any_element();
    };
    let is_request = pending.kind == PendingPlanKind::Request;
    if is_request && state.permission_mode == "plan" {
        return div().into_any_element();
    }

    let id_req_enter = pending.id.clone();
    let id_req_decline = pending.id.clone();
    let id_auto = pending.id.clone();
    let id_manual = pending.id.clone();
    let id_revise = pending.id.clone();

    let first_line = pending
        .content
        .lines()
        .find(|line| !line.trim().is_empty())
        .map(|line| line.trim().trim_start_matches('#').trim())
        .unwrap_or("");
    let title_snippet = (!first_line.is_empty()).then(|| truncate_single_line(first_line, 44));
    let sub_hint = if !is_request {
        Some(tr("plan.bar.readyHint", cx))
    } else if !pending.content.trim().is_empty() {
        Some(truncate_single_line(pending.content.trim(), 140))
    } else {
        None
    };

    div()
        .id("comp-plan-approval-bar")
        .debug_selector(|| "comp-plan-approval-bar".into())
        .w_full()
        .min_w(px(0.0))
        .overflow_hidden()
        .p(px(10.0))
        .rounded(px(RADIUS_SM))
        .bg(t.accent_bg)
        .border_1()
        .border_color(t.accent_line)
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .w_full()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .w(px(7.0))
                                .h(px(7.0))
                                .rounded(px(99.0))
                                .flex_shrink_0()
                                .bg(t.warn),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(t.fs_xs))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(t.accent)
                                .child(tr(
                                    if is_request {
                                        "plan.bar.requestTitle"
                                    } else {
                                        "plan.bar.readyTitle"
                                    },
                                    cx,
                                )),
                        )
                        .when_some(title_snippet, |row, snippet| {
                            row.child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .overflow_hidden()
                                    .text_size(px(t.fs_xs))
                                    .text_color(t.fg_3)
                                    .child(snippet),
                            )
                        }),
                )
                .when(!is_request, |row| {
                    row.child(div().flex_shrink_0().child(
                        pill_btn("plan-bar-view", tr("plan.bar.viewPlan", cx), false, t).on_click(
                            |_, _, cx| {
                                ShellActions::open_dock_tab(DockTabKind::Plan, cx);
                            },
                        ),
                    ))
                }),
        )
        .when_some(sub_hint, |col, text| {
            col.child(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .overflow_hidden()
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_2)
                    .child(text),
            )
        })
        .child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .when(is_request, |row| {
                    row.child(plan_choice_pill(
                        "plan-bar-enter",
                        "plan.bar.requestEnter",
                        true,
                        id_req_enter.clone(),
                        PlanApprovalChoice::ManualApprove,
                        t,
                        cx,
                    ))
                    .child(plan_choice_pill(
                        "plan-bar-decline",
                        "plan.bar.requestDecline",
                        false,
                        id_req_decline.clone(),
                        PlanApprovalChoice::Revise,
                        t,
                        cx,
                    ))
                })
                .when(!is_request, |row| {
                    row.child(plan_choice_pill(
                        "plan-bar-approve",
                        "plan.bar.approveExecution",
                        true,
                        id_auto.clone(),
                        PlanApprovalChoice::AutoMode,
                        t,
                        cx,
                    ))
                    .child(plan_choice_pill(
                        "plan-bar-manual",
                        "plan.bar.manualApprove",
                        false,
                        id_manual.clone(),
                        PlanApprovalChoice::ManualApprove,
                        t,
                        cx,
                    ))
                    .child(plan_choice_pill(
                        "plan-bar-revise",
                        "plan.card.revise",
                        false,
                        id_revise.clone(),
                        PlanApprovalChoice::Revise,
                        t,
                        cx,
                    ))
                }),
        )
        .into_any_element()
}

fn plan_choice_pill(
    id: &'static str,
    label_key: &str,
    primary: bool,
    pending_id: String,
    choice: PlanApprovalChoice,
    t: &ZhuyeTheme,
    cx: &App,
) -> AnyElement {
    pill_btn(id, tr(label_key, cx), primary, t)
        .on_click(move |_, _, cx| approve_plan_global(pending_id.clone(), choice, cx))
        .into_any_element()
}

fn truncate_single_line(text: &str, max_chars: usize) -> String {
    let single = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if single.chars().count() <= max_chars {
        single
    } else {
        let mut out: String = single.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

/// `!command` 本地 Shell 实时输出条列表。
pub(crate) fn render_bang_runs_panel<F>(
    runs: &[BangRunEntry],
    t: &ZhuyeTheme,
    cx: &App,
    on_dismiss: F,
) -> AnyElement
where
    F: Fn(String, &mut Window, &mut App) + Clone + 'static,
{
    if runs.is_empty() {
        return div().into_any_element();
    }
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .children(runs.iter().map(|run| {
            let rid = run.id.clone();
            let cb = on_dismiss.clone();
            div()
                .p(px(8.0))
                .rounded(px(RADIUS_SM))
                .bg(t.bg_2)
                .border_1()
                .border_color(t.line)
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(badge_pill(
                                    format!("! {}", run.command),
                                    t.fill,
                                    t.accent,
                                    t,
                                ))
                                .when(run.running, |el| {
                                    el.child(badge_pill(
                                        tr("composer.bang.running", cx),
                                        t.accent_bg,
                                        t.accent,
                                        t,
                                    ))
                                })
                                .when_some(run.exit_code, |el, code| {
                                    el.child(badge_pill(
                                        tr_vars(
                                            "composer.bang.exit",
                                            &[("code", code.to_string())],
                                            cx,
                                        ),
                                        if code == 0 { t.ok_bg } else { t.danger_bg },
                                        if code == 0 { t.ok } else { t.danger },
                                        t,
                                    ))
                                }),
                        )
                        .child(
                            div()
                                .id(gpui_kit::SharedString::from(format!("bang-rm-{}", run.id)))
                                .px(px(5.0))
                                .cursor_pointer()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_4)
                                .on_click(move |_, window, cx| cb(rid.clone(), window, cx))
                                .child("×"),
                        ),
                )
                .when(!run.output.trim().is_empty(), |el| {
                    el.child(
                        div()
                            .max_h(px(120.0))
                            .overflow_hidden()
                            .p(px(6.0))
                            .rounded(px(RADIUS_XS))
                            .bg(t.bg)
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_2)
                            .child(run.output.clone()),
                    )
                })
        }))
        .into_any_element()
}

/// `/` 斜杠命令补全浮层。
pub(crate) fn render_slash_popup<F>(
    query: &str,
    active_idx: usize,
    t: &ZhuyeTheme,
    cx: &App,
    on_pick: F,
) -> AnyElement
where
    F: Fn(&'static str, &mut Window, &mut App) + Clone + 'static,
{
    let cmds = filter_slash_commands(query);
    if cmds.is_empty() {
        return div().into_any_element();
    }
    let fill = t.fill;
    div()
        .id("composer-slash-popup")
        .max_h(px(210.0))
        .overflow_y_scrollbar()
        .p(px(4.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface_2)
        .border_1()
        .border_color(t.line_2)
        .flex()
        .flex_col()
        .gap(px(2.0))
        .children(cmds.into_iter().enumerate().map(|(idx, cmd)| {
            let selected = idx == active_idx;
            let cb = on_pick.clone();
            let name = cmd.name;
            div()
                .id(gpui_kit::SharedString::from(format!("slash-opt-{name}")))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .px(px(8.0))
                .py(px(5.0))
                .rounded(px(RADIUS_XS))
                .bg(if selected {
                    t.accent_soft
                } else {
                    t.bg.opacity(0.0)
                })
                .cursor_pointer()
                .hover(move |s| s.bg(fill))
                .on_click(move |_, window, cx| cb(name, window, cx))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(t.fs_sm))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(t.accent)
                                .child(format!("/{name}")),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_3)
                                .child(tr(cmd.summary_key, cx)),
                        ),
                )
                .child(badge_pill(cmd.category, t.fill, t.fg_4, t))
        }))
        .into_any_element()
}

/// `@` 工作区文件模糊检索补全浮层。
pub(crate) fn render_mention_popup<F>(
    query: &str,
    entries: &[DirEntry],
    root: &str,
    t: &ZhuyeTheme,
    on_pick: F,
) -> AnyElement
where
    F: Fn(String, &mut Window, &mut App) + Clone + 'static,
{
    let mut hits: Vec<(i32, String)> = entries
        .iter()
        .filter(|e| e.kind != "dir")
        .filter_map(|e| {
            let rel = e
                .path
                .strip_prefix(root)
                .map(|s| s.trim_start_matches(['/', '\\']))
                .unwrap_or(&e.path)
                .to_string();
            fuzzy_score(query, &rel).map(|s| (s, rel))
        })
        .collect();
    if !query.trim().is_empty() {
        hits.sort_by_key(|a| std::cmp::Reverse(a.0));
    }
    hits.truncate(15);
    if hits.is_empty() {
        return div().into_any_element();
    }
    let fill = t.fill;
    div()
        .id("composer-mention-popup")
        .max_h(px(210.0))
        .overflow_y_scrollbar()
        .p(px(4.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface_2)
        .border_1()
        .border_color(t.line_2)
        .flex()
        .flex_col()
        .gap(px(2.0))
        .children(hits.into_iter().enumerate().map(|(idx, (_, rel))| {
            let rel_pick = rel.clone();
            let cb = on_pick.clone();
            div()
                .id(gpui_kit::SharedString::from(format!("mention-opt-{idx}")))
                .flex()
                .items_center()
                .gap(px(6.0))
                .px(px(8.0))
                .py(px(4.0))
                .rounded(px(RADIUS_XS))
                .cursor_pointer()
                .hover(move |s| s.bg(fill))
                .on_click(move |_, window, cx| cb(rel_pick.clone(), window, cx))
                .child(Icon::new(IconName::File).size(px(12.0)).text_color(t.fg_3))
                .child(div().text_size(px(t.fs_xs)).text_color(t.fg_2).child(rel))
        }))
        .into_any_element()
}

/// 启动一条本地 `!cmd` Shell 命令并通过 `AgentStore` / 回调更新输出。
pub(crate) fn launch_bang_shell(
    cmd: String,
    run_id: String,
    on_output: std::sync::Arc<dyn Fn(String, String, Option<i32>) + Send + Sync>,
    cx: &App,
) {
    let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
        return;
    };
    let rid = run_id.clone();
    let buf = std::sync::Arc::new(parking_lot::Mutex::new(String::new()));
    let buf_cb = std::sync::Arc::clone(&buf);
    let cb: services::shell::ShellOutputCallback = std::sync::Arc::new(move |chunk| {
        let mut guard = buf_cb.lock();
        if chunk.stream == "exit" {
            let code = chunk.data.trim().parse::<i32>().ok();
            on_output(rid.clone(), guard.clone(), code);
        } else {
            if !guard.is_empty() {
                guard.push('\n');
            }
            guard.push_str(&chunk.data);
            on_output(rid.clone(), guard.clone(), None);
        }
    });
    let _ = services::shell::run_shell(&host.agent, &cmd, None, cb);
}
