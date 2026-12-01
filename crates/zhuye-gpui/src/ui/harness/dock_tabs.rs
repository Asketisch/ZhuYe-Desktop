//! 右侧 Dock 子面板渲染（Agents / Usage / Files / Launcher）。

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::files::DirEntry;

use crate::app::HostRuntime;
use crate::stores::{AgentStoreHandle, DockTabKind};
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::nav::ShellActions;
use crate::ui::primitives::{badge_pill, format_compact_tokens, pill_btn, tr, tr_vars};
use crate::widgets::code_diff::CodeViewerView;

/// 渲染「子代理」标签页内容。
pub(crate) fn render_agents_tab(t: &ZhuyeTheme, cx: &App) -> AnyElement {
    let state = cx
        .try_global::<AgentStoreHandle>()
        .map(|h| h.0.read(cx).state.clone())
        .unwrap_or_default();
    let last_status = state.subagents.last_status.unwrap_or_default();
    let feed = state.subagents.feed;

    div()
        .id("dock-agents-scroll")
        .size_full()
        .overflow_y_scrollbar()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .p(px(12.0))
        .when(last_status.is_empty() && feed.is_empty(), |this| {
            this.child(
                div()
                    .py(px(24.0))
                    .flex()
                    .justify_center()
                    .text_size(px(t.fs_sm))
                    .text_color(t.fg_4)
                    .child(tr("common.none", cx)),
            )
        })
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
                                .child(badge_pill(
                                    tr(
                                        if is_running {
                                            "common.running"
                                        } else {
                                            "common.done"
                                        },
                                        cx,
                                    ),
                                    if is_running { t.accent_bg } else { t.ok_bg },
                                    if is_running { t.accent } else { t.ok },
                                    t,
                                )),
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

/// 渲染「用量」标签页内容。
pub(crate) fn render_usage_tab(t: &ZhuyeTheme, cx: &App) -> AnyElement {
    let tokens = cx
        .try_global::<AgentStoreHandle>()
        .and_then(|h| h.0.read(cx).state.tokens.clone());

    div()
        .id("dock-usage-scroll")
        .size_full()
        .overflow_y_scrollbar()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .p(px(12.0))
        .child(match tokens {
            None => div()
                .py(px(24.0))
                .flex()
                .justify_center()
                .text_size(px(t.fs_sm))
                .text_color(t.fg_4)
                .child(tr("common.none", cx))
                .into_any_element(),
            Some(tk) => div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .p(px(10.0))
                .rounded(px(RADIUS_MD))
                .bg(t.surface)
                .border_1()
                .border_color(t.line)
                .child(usage_row(
                    tr("harness.usage.total", cx),
                    format_compact_tokens(tk.session_total),
                    t,
                ))
                .child(usage_row(
                    tr("usage.cost", cx),
                    format!("${:.4}", tk.session_cost),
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
                .children(tk.by_model.iter().map(|(model, bucket)| {
                    usage_row(
                        model,
                        tr_vars(
                            "dock.usage.calls",
                            &[
                                ("total", format_compact_tokens(bucket.total)),
                                ("cost", format!("{:.4}", bucket.cost_usd)),
                                ("calls", bucket.calls.to_string()),
                            ],
                            cx,
                        ),
                        t,
                    )
                }))
                .into_any_element(),
        })
        .into_any_element()
}

/// 渲染工作区快览「文件」列表。
pub(crate) fn render_files_list<F>(
    entries: &[DirEntry],
    code_preview: Option<Entity<CodeViewerView>>,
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
        .overflow_y_scrollbar()
        .flex()
        .flex_col()
        .children(entries.iter().take(60).map(|entry| {
            let is_dir = entry.kind == "dir";
            let path = entry.path.clone();
            let cb = on_pick.clone();
            div()
                .id(gpui_kit::SharedString::from(format!(
                    "dock-file-{}",
                    entry.path
                )))
                .flex()
                .items_center()
                .gap(px(6.0))
                .pl(px(12.0 + (entry.depth as f32) * 12.0))
                .pr(px(10.0))
                .py(px(4.0))
                .cursor_pointer()
                .hover(move |s| s.bg(fill))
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
                    .text_color(if is_dir { t.accent } else { t.fg_3 }),
                )
                .child(
                    div()
                        .flex_1()
                        .overflow_hidden()
                        .text_size(px(t.fs_sm))
                        .text_color(t.fg_2)
                        .child(entry.name.clone()),
                )
        }))
        .when_some(code_preview, |this, preview| {
            this.child(
                div()
                    .h(px(220.0))
                    .border_t_1()
                    .border_color(t.line)
                    .child(preview),
            )
        })
        .into_any_element()
}

/// 渲染 `+ 新建标签页` 启动器网格。
pub(crate) fn render_dock_launcher(t: &ZhuyeTheme, cx: &App) -> AnyElement {
    let items = [
        (DockTabKind::Inspector, tr("inspector.title", cx)),
        (DockTabKind::Review, tr("inspector.tab.diff", cx)),
        (DockTabKind::Files, tr("nav.files", cx)),
        (DockTabKind::Browser, tr("bottom.browser", cx)),
        (
            DockTabKind::Agents,
            tr("harness.corner.subagents.title", cx),
        ),
        (DockTabKind::Usage, tr("nav.usage", cx)),
        (DockTabKind::Plan, tr("plan.title", cx)),
    ];
    div()
        .p(px(16.0))
        .flex()
        .flex_wrap()
        .gap(px(8.0))
        .children(items.into_iter().map(|(kind, label)| {
            pill_btn(
                gpui_kit::SharedString::from(format!("launcher-{}", kind.as_wire())),
                label,
                false,
                t,
            )
            .on_click(move |_, _, cx| ShellActions::open_dock_tab(kind, cx))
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
