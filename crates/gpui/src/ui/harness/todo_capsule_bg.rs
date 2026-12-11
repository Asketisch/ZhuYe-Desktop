//! 悬浮胶囊顶部「后台进程」胶囊按钮与面板内紧凑任务清单分节（替代底部大横条，运行态附带外圈发光呼吸环）。

use gpui_kit::{
    AnyElement, App, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled, WeakEntity, div, prelude::FluentBuilder as _, px,
};
use zhuye_protocol::BackgroundTaskStatusMirror;

use super::sections::{
    CapsuleSection, apply_capsule_open, render_collapsible_section, set_capsule_open_with_prefs,
};
use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::stores::aux_types::{BackgroundTaskMirror, is_background_task_active};
use crate::stores::types::AgentState;
use crate::theme::tokens::{RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::conversation::ChatView;
use crate::ui::primitives::{
    badge_pill, named_debug_selector, pill_btn, status_dot, tr, tr_vars, with_running_capsule_glow,
    with_tooltip,
};

/// 统计后台进程列表中的运行中任务数、是否存在失败任务及胶囊视觉状态色。
fn summarize_bg_tasks(
    tasks: &[BackgroundTaskMirror],
    focused: bool,
    t: &ZhuyeTheme,
) -> (usize, usize, bool, Hsla, Hsla, Hsla, Hsla) {
    let active_count = tasks
        .iter()
        .filter(|task| is_background_task_active(task.status))
        .count();
    let finished_count = tasks.len().saturating_sub(active_count);
    let has_running = active_count > 0;
    let has_failed = !has_running
        && tasks
            .iter()
            .any(|task| task.status == BackgroundTaskStatusMirror::Failed);
    let (bg, border, fg, dot) = if has_running {
        (
            if focused { t.accent_soft } else { t.accent_bg },
            t.accent_line,
            t.accent,
            t.accent,
        )
    } else if has_failed {
        (t.danger_bg, t.danger, t.danger, t.danger)
    } else {
        (
            if focused { t.accent_bg } else { t.surface_2 },
            if focused { t.accent_line } else { t.line },
            if focused { t.accent } else { t.ok },
            t.ok,
        )
    };
    (
        active_count,
        finished_count,
        has_running,
        bg,
        border,
        fg,
        dot,
    )
}

/// 渲染会话顶部右上角「后台进程」胶囊；存在运行中进程时点亮外圈柔光呼吸灯，点击直达胶囊内后台分节。
pub(crate) fn render_chat_bg_capsule(
    state: &AgentState,
    open: bool,
    bg_section_open: bool,
    t: &ZhuyeTheme,
    cx: &App,
    chat: WeakEntity<ChatView>,
) -> Option<AnyElement> {
    let tasks = state.background_tasks();
    if tasks.is_empty() {
        return None;
    }
    let focused = open && bg_section_open;
    let (active_count, _, has_running, bg, border, fg, dot_color) =
        summarize_bg_tasks(tasks, focused, t);
    let hover = if has_running || focused {
        t.accent_soft
    } else {
        t.fill
    };
    let label = if has_running {
        tr_vars(
            "bgTask.capsuleRunning",
            &[("active", active_count.to_string())],
            cx,
        )
    } else {
        tr_vars(
            "bgTask.capsuleIdle",
            &[("total", tasks.len().to_string())],
            cx,
        )
    };

    let pill = div()
        .id("chat-bg-capsule")
        .debug_selector(|| "chat-bg-capsule".into())
        .flex()
        .items_center()
        .gap(px(5.0))
        .px(px(9.0))
        .py(px(3.0))
        .rounded(px(999.0))
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_size(px(t.fs_xs))
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .text_color(fg)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(move |_, window, cx| {
            let _ = chat.update(cx, |this, cx| {
                let next = !(this.todo_pop_open && this.capsule_sections.background_open);
                this.capsule_sections.background_open = true;
                apply_capsule_open(this, next, cx);
                if next {
                    this.focus_handle.focus(window, cx);
                }
            });
        })
        .child(status_dot(
            "chat-bg-capsule-dot",
            5.5,
            dot_color,
            has_running,
        ))
        .child(label);

    Some(with_running_capsule_glow(
        with_tooltip(pill, tr("bgTask.sectionTitle", cx)),
        "chat-bg-capsule-glow",
        t.accent,
        has_running,
    ))
}

/// 渲染悬浮工作区胶囊面板内的「后台进程」可折叠分节。
#[allow(clippy::too_many_arguments)]
pub(super) fn render_background_popover_section(
    state: &AgentState,
    expanded: bool,
    divider: bool,
    chat: WeakEntity<ChatView>,
    t: &ZhuyeTheme,
    cx: &App,
) -> Option<AnyElement> {
    let tasks = state.background_tasks();
    if tasks.is_empty() {
        return None;
    }
    let (active_count, finished_count, has_running, _, _, _, _) =
        summarize_bg_tasks(tasks, false, t);
    let badge = if has_running {
        (
            tr_vars(
                "bgTask.capsuleRunning",
                &[("active", active_count.to_string())],
                cx,
            ),
            t.accent_bg,
            t.accent,
        )
    } else if tasks
        .iter()
        .any(|task| task.status == BackgroundTaskStatusMirror::Failed)
    {
        (tasks.len().to_string(), t.danger_bg, t.danger)
    } else {
        (tasks.len().to_string(), t.ok_bg, t.ok)
    };

    let chat_clear = chat.clone();
    let body = div()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .when(finished_count > 0, |col| {
            col.child(div().flex().justify_end().child(
                pill_btn("bg-strip-clear", tr("bgTask.clearFinished", cx), false, t).on_click(
                    move |_, _, cx| {
                        let remaining_active =
                            if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                                h.0.update(cx, |s, cx| {
                                    s.dismiss_finished_background_tasks(None, cx);
                                    s.state().background_tasks().len()
                                })
                            } else {
                                0
                            };
                        if remaining_active == 0 {
                            set_capsule_open_with_prefs(&chat_clear, false, cx);
                        }
                    },
                ),
            ))
        })
        .children(
            tasks
                .iter()
                .map(|task| render_compact_task_row(task, t, cx)),
        )
        .into_any_element();

    Some(render_collapsible_section(
        CapsuleSection::Background,
        "chat-pop-bg-section",
        "chat-pop-bg-toggle",
        tr("bgTask.sectionTitle", cx),
        None,
        Some(badge),
        expanded,
        divider,
        chat,
        t,
        cx,
        body,
    ))
}

/// 渲染胶囊宽度（~316px）适配的紧凑单条后台进程卡片。
fn render_compact_task_row(task: &BackgroundTaskMirror, t: &ZhuyeTheme, cx: &App) -> AnyElement {
    let row_id =
        gpui_kit::ElementId::Name(SharedString::from(format!("bg-task-row-{}", task.task_id)));
    let dot_id = SharedString::from(format!("bg-row-dot-{}", task.task_id));
    let (status_label, status_bg, status_fg) = status_badge_style(task.status, t, cx);
    let dot_color = match task.status {
        BackgroundTaskStatusMirror::Pending | BackgroundTaskStatusMirror::Running => t.accent,
        BackgroundTaskStatusMirror::Completed => t.ok,
        BackgroundTaskStatusMirror::Failed => t.danger,
        BackgroundTaskStatusMirror::Killed => t.warn,
    };
    let is_active = is_background_task_active(task.status);
    let elapsed_text = format_elapsed(task.elapsed_ms);
    let exit_badge = task
        .exit_code
        .map(|code| tr_vars("bgTask.exitCode", &[("code", code.to_string())], cx));
    let task_id_action = task.task_id.clone();

    let action_btn = if is_active {
        let kill_id = SharedString::from(format!("bg-kill-{}", task.task_id));
        pill_btn(kill_id, tr("bgTask.stop", cx), false, t).on_click(move |_, _, cx| {
            if let (Some(host), Some(h)) = (
                cx.try_global::<HostRuntime>().cloned(),
                cx.try_global::<AgentStoreHandle>().cloned(),
            ) {
                let tid = task_id_action.clone();
                h.0.update(cx, |s, _| {
                    s.kill_background_task(tid, host.agent.clone());
                });
            }
        })
    } else {
        let dismiss_id = SharedString::from(format!("bg-dismiss-{}", task.task_id));
        pill_btn(dismiss_id, "×", false, t).on_click(move |_, _, cx| {
            if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                let tid = task_id_action.clone();
                h.0.update(cx, |s, cx| {
                    s.dismiss_finished_background_tasks(Some(&tid), cx);
                });
            }
        })
    };

    let row = div()
        .id(row_id.clone())
        .px(px(7.0))
        .py(px(5.0))
        .rounded(px(RADIUS_SM))
        .bg(t.surface)
        .border_1()
        .border_color(if is_active { t.accent_line } else { t.line })
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .flex_1()
                        .min_w(px(0.0))
                        .overflow_hidden()
                        .child(status_dot(dot_id, 5.0, dot_color, is_active))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_size(px(t.fs_xs))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(t.fg)
                                .child(truncate_preview(&task.command, 36)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .flex_shrink_0()
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_4)
                                .child(elapsed_text),
                        )
                        .child(action_btn),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(4.0))
                .child(badge_pill(status_label, status_bg, status_fg, t))
                .when(task.auto_wake && is_active, |meta| {
                    meta.child(badge_pill(
                        tr("bgTask.autoWake", cx),
                        t.accent_soft,
                        t.accent,
                        t,
                    ))
                })
                .children(exit_badge.map(|txt| badge_pill(txt, t.fill, t.fg_3, t))),
        )
        .children(
            task.output_preview
                .as_deref()
                .filter(|p| !p.trim().is_empty())
                .map(|preview| {
                    div()
                        .px(px(5.0))
                        .py(px(2.0))
                        .rounded(px(RADIUS_XS))
                        .bg(t.surface_2)
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_3)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(truncate_preview(preview, 54))
                }),
        );

    named_debug_selector(row, &row_id).into_any_element()
}

fn status_badge_style(
    status: BackgroundTaskStatusMirror,
    t: &ZhuyeTheme,
    cx: &App,
) -> (String, Hsla, Hsla) {
    match status {
        BackgroundTaskStatusMirror::Pending => (tr("bgTask.status.pending", cx), t.fill, t.fg_3),
        BackgroundTaskStatusMirror::Running => {
            (tr("bgTask.status.running", cx), t.accent_bg, t.accent)
        }
        BackgroundTaskStatusMirror::Completed => (tr("bgTask.status.completed", cx), t.ok_bg, t.ok),
        BackgroundTaskStatusMirror::Failed => {
            (tr("bgTask.status.failed", cx), t.danger_bg, t.danger)
        }
        BackgroundTaskStatusMirror::Killed => (tr("bgTask.status.killed", cx), t.warn_bg, t.warn),
    }
}

fn format_elapsed(ms: u64) -> String {
    if ms < 1_000 {
        format!("{ms}ms")
    } else if ms < 60_000 {
        format!("{:.1}s", ms as f64 / 1000.0)
    } else {
        let secs = ms / 1000;
        format!("{}m{}s", secs / 60, secs % 60)
    }
}

fn truncate_preview(raw: &str, max_chars: usize) -> String {
    let single_line = raw.lines().last().unwrap_or(raw).trim();
    if single_line.chars().count() <= max_chars {
        return single_line.to_string();
    }
    let prefix: String = single_line
        .chars()
        .take(max_chars.saturating_sub(1))
        .collect();
    format!("{prefix}…")
}
