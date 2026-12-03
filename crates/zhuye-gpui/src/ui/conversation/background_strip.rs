//! 聊天底栏上方的后台命令与进程状态条（查看实时状态、折叠/展开、主动终止与清除已结束项）。

use gpui_kit::{
    AnyElement, App, Entity, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled, div, prelude::FluentBuilder as _, px,
};
use zhuye_protocol::BackgroundTaskStatusMirror;

use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::stores::aux_types::{BackgroundTaskMirror, is_background_task_active};
use crate::theme::tokens::{RADIUS_MD, RADIUS_XS, ZhuyeTheme};
use crate::ui::conversation::ChatView;
use crate::ui::primitives::{badge_pill, named_debug_selector, pill_btn, status_dot, tr, tr_vars};

/// 渲染紧凑可折叠后台进程条；仅在 `tasks` 非空时显示。
pub(crate) fn render_background_strip(
    tasks: &[BackgroundTaskMirror],
    collapsed: bool,
    chat_view: Entity<ChatView>,
    t: &ZhuyeTheme,
    cx: &App,
) -> AnyElement {
    if tasks.is_empty() {
        return div().into_any_element();
    }
    let active_count = tasks
        .iter()
        .filter(|task| is_background_task_active(task.status))
        .count();
    let finished_count = tasks.len().saturating_sub(active_count);
    let has_running = active_count > 0;
    let dot_color = if has_running {
        t.accent
    } else if tasks
        .iter()
        .any(|task| task.status == BackgroundTaskStatusMirror::Failed)
    {
        t.danger
    } else {
        t.ok
    };
    let header_label = if has_running {
        tr_vars(
            "bgTask.headerRunning",
            &[("active", active_count.to_string())],
            cx,
        )
    } else {
        tr_vars(
            "bgTask.headerIdle",
            &[("total", tasks.len().to_string())],
            cx,
        )
    };
    let toggle_label = if collapsed {
        tr("bgTask.expand", cx)
    } else {
        tr("bgTask.collapse", cx)
    };

    let strip = div()
        .id("bg-tasks-strip")
        .mx(px(16.0))
        .mb(px(8.0))
        .p(px(10.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(if has_running { t.accent_line } else { t.line })
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(status_dot("bg-strip-dot", 7.0, dot_color, has_running))
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(t.fg_2)
                                .child(header_label),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .when(finished_count > 0, |row| {
                            row.child(
                                pill_btn(
                                    "bg-strip-clear",
                                    tr("bgTask.clearFinished", cx),
                                    false,
                                    t,
                                )
                                .on_click(|_, _, cx| {
                                    if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                                        h.0.update(cx, |s, cx| {
                                            s.dismiss_finished_background_tasks(None, cx);
                                        });
                                    }
                                }),
                            )
                        })
                        .child(
                            pill_btn("bg-strip-toggle", toggle_label, false, t).on_click(
                                move |_, _, cx| {
                                    chat_view.update(cx, |this, cx| {
                                        this.bg_strip_collapsed = !this.bg_strip_collapsed;
                                        cx.notify();
                                    });
                                },
                            ),
                        ),
                ),
        )
        .when(!collapsed, |col| {
            col.children(tasks.iter().map(|task| render_task_row(task, t, cx)))
        });

    named_debug_selector(strip, &"bg-tasks-strip".into()).into_any_element()
}

fn render_task_row(task: &BackgroundTaskMirror, t: &ZhuyeTheme, cx: &App) -> AnyElement {
    let row_id =
        gpui_kit::ElementId::Name(SharedString::from(format!("bg-task-row-{}", task.task_id)));
    let (status_label, status_bg, status_fg) = status_badge_style(task.status, t, cx);
    let elapsed_text = format_elapsed(task.elapsed_ms);
    let exit_badge = task
        .exit_code
        .map(|code| tr_vars("bgTask.exitCode", &[("code", code.to_string())], cx));
    let is_active = is_background_task_active(task.status);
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
        .px(px(8.0))
        .py(px(6.0))
        .rounded(px(RADIUS_XS))
        .bg(t.surface_2)
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .flex_1()
                        .overflow_hidden()
                        .child(badge_pill(status_label, status_bg, status_fg, t))
                        .child(
                            div()
                                .flex_1()
                                .overflow_hidden()
                                .text_size(px(t.fs_xs))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(t.fg)
                                .child(truncate_preview(&task.command, 88)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .flex_shrink_0()
                        .when(task.auto_wake && is_active, |meta| {
                            meta.child(badge_pill(
                                tr("bgTask.autoWake", cx),
                                t.accent_soft,
                                t.accent,
                                t,
                            ))
                        })
                        .children(exit_badge.map(|txt| badge_pill(txt, t.fill, t.fg_3, t)))
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_4)
                                .child(elapsed_text),
                        )
                        .child(action_btn),
                ),
        )
        .children(
            task.output_preview
                .as_deref()
                .filter(|p| !p.trim().is_empty())
                .map(|preview| {
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_3)
                        .overflow_hidden()
                        .child(truncate_preview(preview, 120))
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
