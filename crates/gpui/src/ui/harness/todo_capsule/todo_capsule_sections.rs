//! 悬浮胶囊面板的状态模型、通用可折叠分节壳层以及「环境信息」分节渲染。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, WeakEntity, Window, div, prelude::FluentBuilder as _,
    px,
};
use zhuye_desktop_host::services;

use crate::app::HostRuntime;
use crate::stores::types::TokenState;
use crate::stores::{DockTabKind, PreferencesStore, ShellUiHandle};
use crate::theme::tokens::{RADIUS_SM, ZhuyeTheme};
use crate::ui::conversation::ChatView;
use crate::ui::conversation::activity::count_diff_lines;
use crate::ui::nav::{NavController, NavRoute, ShellActions};
use crate::ui::primitives::{
    badge_pill, icon_btn_tip, pill_btn, tr, with_running_capsule_glow, with_tooltip,
};

/// 悬浮胶囊面板内七个功能分节的唯一标识。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CapsuleSection {
    Env,
    Goal,
    Plan,
    Todo,
    Background,
    Subagents,
    Deliverables,
}

/// 悬浮胶囊面板内各分节展开/折叠状态（默认全部展开，支持逐节或一键折叠）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CapsulePanelState {
    pub env_open: bool,
    pub goal_open: bool,
    pub plan_open: bool,
    pub todo_open: bool,
    pub background_open: bool,
    pub subagents_open: bool,
    pub deliverables_open: bool,
}

impl Default for CapsulePanelState {
    fn default() -> Self {
        Self {
            env_open: true,
            goal_open: true,
            plan_open: true,
            todo_open: true,
            background_open: true,
            subagents_open: true,
            deliverables_open: true,
        }
    }
}

impl CapsulePanelState {
    pub(crate) fn toggle(&mut self, section: CapsuleSection) {
        let target = match section {
            CapsuleSection::Env => &mut self.env_open,
            CapsuleSection::Goal => &mut self.goal_open,
            CapsuleSection::Plan => &mut self.plan_open,
            CapsuleSection::Todo => &mut self.todo_open,
            CapsuleSection::Background => &mut self.background_open,
            CapsuleSection::Subagents => &mut self.subagents_open,
            CapsuleSection::Deliverables => &mut self.deliverables_open,
        };
        *target = !*target;
    }

    pub(crate) fn any_open(&self) -> bool {
        self.env_open
            || self.goal_open
            || self.plan_open
            || self.todo_open
            || self.background_open
            || self.subagents_open
            || self.deliverables_open
    }

    pub(crate) fn set_all(&mut self, open: bool) {
        self.env_open = open;
        self.goal_open = open;
        self.plan_open = open;
        self.todo_open = open;
        self.background_open = open;
        self.subagents_open = open;
        self.deliverables_open = open;
    }
}

/// 传给悬浮胶囊「环境信息」分节的轻量环境元数据快照。
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct CapsuleEnvMeta<'a> {
    pub branch: Option<&'a str>,
    pub git_summary: Option<(usize, usize)>,
    pub tokens: Option<&'a TokenState>,
    pub context_window_size: Option<u32>,
}

/// 在异步后台读取当前工作区（本地或前台远端 SSH）的 Git 分支与 diff 行数摘要。
pub(crate) async fn collect_workspace_git_meta_async(
    agent: &zhuye_desktop_host::state::MinimalAgent,
) -> (Option<String>, Option<(usize, usize)>) {
    let is_remote = agent.is_foreground_remote();
    if !is_remote && agent.is_unassigned_workspace() {
        return (None, None);
    }
    if !is_remote {
        let branch = services::git::git_status(agent)
            .ok()
            .filter(|s| s.is_repo)
            .and_then(|s| s.branch);
        let summary = services::git::git_diff(agent, Some(false))
            .ok()
            .map(|diff| count_diff_lines(&diff))
            .filter(|(a, d)| a + d > 0);
        return (branch, summary);
    }
    let (st_r, diff_r) = tokio::join!(
        services::git::git_status_async(agent),
        services::git::git_diff_async(agent, Some(false)),
    );
    let branch = st_r.ok().filter(|s| s.is_repo).and_then(|s| s.branch);
    let summary = diff_r
        .ok()
        .map(|diff| count_diff_lines(&diff))
        .filter(|(a, d)| a + d > 0);
    (branch, summary)
}

/// 异步刷新 `ChatView` 的工作区 Git 分支与差异统计。
pub(crate) fn spawn_git_meta_refresh(cx: &mut Context<ChatView>) {
    let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
        return;
    };
    let agent = host.agent.clone();
    cx.spawn(async move |weak, cx| {
        let meta = host
            .spawn(async move { collect_workspace_git_meta_async(&agent).await })
            .await
            .ok();
        if let Some((branch, summary)) = meta {
            let _ = weak.update(cx, |this, cx| {
                this.git_branch = branch;
                this.git_summary = summary;
                cx.notify();
            });
        }
    })
    .detach();
}

/// 在已有 `&mut ChatView` 上下文中直接同步并持久化悬浮胶囊显示/隐藏状态（避免 `cx.listener` 内重入更新）。
pub(crate) fn apply_capsule_open(view: &mut ChatView, open: bool, cx: &mut Context<ChatView>) {
    view.todo_pop_open = open;
    if let Some(shell) = cx.try_global::<ShellUiHandle>().cloned() {
        shell.0.update(cx, |s, _| {
            s.capsule_open = open;
        });
    }
    if let Some(prefs) = cx.try_global::<PreferencesStore>() {
        prefs.update(|d| d.shell_ui.capsule_open = open);
    }
    cx.notify();
}

/// 统一切换并持久化悬浮胶囊面板显示/隐藏状态。
pub(crate) fn set_capsule_open_with_prefs(chat: &WeakEntity<ChatView>, open: bool, cx: &mut App) {
    let _ = chat.update(cx, |this, cx| apply_capsule_open(this, open, cx));
}

/// 由触发按钮切换悬浮胶囊开关；展开时将焦点交给 `ChatView` 以支持按 `Esc` 立即收起。
pub(crate) fn toggle_capsule_from_trigger(
    chat: &WeakEntity<ChatView>,
    open: bool,
    window: &mut Window,
    cx: &mut App,
) {
    set_capsule_open_with_prefs(chat, open, cx);
    if open {
        let _ = chat.update(cx, |this, cx| {
            this.focus_handle.focus(window, cx);
        });
    }
}

/// 渲染会话顶栏右上角的「工作区面板」收起/展开开关按钮（始终可达，收起态如有进行中任务则亮起外圈柔光灯）。
pub(crate) fn render_capsule_toggle_btn(
    open: bool,
    has_running: bool,
    t: &ZhuyeTheme,
    cx: &App,
    chat: WeakEntity<ChatView>,
) -> AnyElement {
    let tip = if open {
        tr("harness.corner.hidePanel", cx)
    } else {
        tr("harness.corner.showPanel", cx)
    };
    let btn = icon_btn_tip(
        "chat-capsule-toggle",
        IconName::GalleryVerticalEnd,
        open,
        tip,
        t,
    )
    .border_1()
    .border_color(if !open && has_running {
        t.accent_line
    } else {
        t.bg.opacity(0.0)
    })
    .on_click(move |_, window, cx| {
        toggle_capsule_from_trigger(&chat, !open, window, cx);
    });

    with_running_capsule_glow(
        btn,
        "chat-capsule-toggle-glow",
        t.accent,
        !open && has_running,
    )
}

/// 通用可折叠分节容器：统一渲染标题、徽标、折起时保留的副标题及右侧 `>` / `v` 折叠箭头。
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_collapsible_section(
    section: CapsuleSection,
    section_id: &'static str,
    toggle_id: &'static str,
    title: String,
    subtitle: Option<String>,
    badge: Option<(String, gpui_kit::Hsla, gpui_kit::Hsla)>,
    expanded: bool,
    divider: bool,
    chat: WeakEntity<ChatView>,
    t: &ZhuyeTheme,
    cx: &App,
    body: AnyElement,
) -> AnyElement {
    let hover = t.fill;
    let tip = tr(
        if expanded {
            "harness.corner.collapse"
        } else {
            "harness.corner.expand"
        },
        cx,
    );
    let mut header = div()
        .id(toggle_id)
        .debug_selector(move || toggle_id.to_string())
        .w_full()
        .px(px(6.0))
        .py(px(5.0))
        .rounded(px(RADIUS_SM))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(move |_, _, cx| {
            let _ = chat.update(cx, |this, cx| {
                this.capsule_sections.toggle(section);
                cx.notify();
            });
        })
        .flex()
        .flex_col()
        .gap(px(2.0))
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
                        .gap(px(6.0))
                        .min_w(px(0.0))
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(t.fg)
                                .child(title),
                        )
                        .when_some(badge, |row, (lbl, bg, fg)| {
                            row.child(badge_pill(lbl, bg, fg, t))
                        }),
                )
                .child(
                    Icon::new(if expanded {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .size(px(13.0))
                    .text_color(t.fg_3),
                ),
        )
        .when_some(subtitle, |col, sub| {
            col.child(
                div()
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_3)
                    .overflow_hidden()
                    .child(sub),
            )
        });
    header = with_tooltip(header, tip);

    div()
        .id(section_id)
        .debug_selector(move || section_id.to_string())
        .flex()
        .flex_col()
        .pb(px(6.0))
        .when(divider, |d| d.border_b_1().border_color(t.line))
        .child(header)
        .when(expanded, |col| {
            col.child(
                div()
                    .px(px(6.0))
                    .pt(px(4.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(body),
            )
        })
        .into_any_element()
}

/// 渲染「环境信息」可折叠分节（展示分支/工作区名称、改动行数、上下文比例及快速跳转操作）。
pub(super) fn render_env_section(
    env: CapsuleEnvMeta<'_>,
    expanded: bool,
    divider: bool,
    chat: WeakEntity<ChatView>,
    t: &ZhuyeTheme,
    cx: &App,
) -> AnyElement {
    let ws_name = cx
        .try_global::<HostRuntime>()
        .and_then(|rt| rt.agent.active_workspace())
        .and_then(|ws| ws.file_name().and_then(|n| n.to_str()).map(str::to_string))
        .filter(|s| !s.is_empty());
    let subtitle = env.branch.map(str::to_string).or(ws_name);
    let ctx_pct = env
        .tokens
        .zip(env.context_window_size)
        .and_then(|(tk, win)| {
            (win > 0).then(|| {
                let used = tk.current_context_input();
                ((used as f64 / win as f64) * 100.0).min(100.0).round() as u32
            })
        });
    let chat_review = chat.clone();
    let chat_git = chat.clone();
    let hover = t.fill;

    let body = div()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .text_size(px(t.fs_xs))
                .child(div().text_color(t.fg_2).child(tr("git.changes", cx)))
                .child(match env.git_summary {
                    Some((a, d)) => div()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .child(div().text_color(t.diff_add_fg).child(format!("+{a}")))
                        .child(div().text_color(t.diff_del_fg).child(format!("−{d}")))
                        .into_any_element(),
                    None => div()
                        .text_color(t.fg_4)
                        .child(tr("git.clean", cx))
                        .into_any_element(),
                }),
        )
        .when_some(ctx_pct, |col, pct| {
            col.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(t.fs_xs))
                    .child(
                        div()
                            .text_color(t.fg_2)
                            .child(tr("statusPanel.context", cx)),
                    )
                    .child(
                        div()
                            .text_color(if pct >= 80 { t.warn } else { t.fg_2 })
                            .child(format!("{pct}%")),
                    ),
            )
        })
        .child(
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(6.0))
                .pt(px(2.0))
                .child(
                    pill_btn(
                        "todo-pop-review-diff",
                        tr("harness.corner.deliverables.openDiff", cx),
                        false,
                        t,
                    )
                    .on_click(move |_, _, cx| {
                        ShellActions::open_dock_tab(DockTabKind::Review, cx);
                        set_capsule_open_with_prefs(&chat_review, false, cx);
                    }),
                )
                .child(
                    div()
                        .id("todo-pop-open-git")
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded(px(RADIUS_SM))
                        .bg(t.surface)
                        .border_1()
                        .border_color(t.line)
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_2)
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(move |_, _, cx| {
                            NavController::navigate(NavRoute::Git, cx);
                            set_capsule_open_with_prefs(&chat_git, false, cx);
                        })
                        .child(tr("harness.corner.env.openGit", cx)),
                ),
        )
        .into_any_element();

    render_collapsible_section(
        CapsuleSection::Env,
        "chat-pop-env-section",
        "chat-pop-env-toggle",
        tr("harness.corner.env.title", cx),
        subtitle,
        None,
        expanded,
        divider,
        chat,
        t,
        cx,
        body,
    )
}
