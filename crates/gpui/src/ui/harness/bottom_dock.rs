//! 底部可折叠多标签原生终端面板（支持新建多终端 Tab、切换与关闭）。

use std::path::PathBuf;

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    App, AppContext as _, Context, ElementId, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled,
    Window, div, px,
};

use crate::app::HostRuntime;
use crate::stores::{ShellUiHandle, ShellUiStore};
use crate::theme::tokens::{RADIUS_XS, ZhuyeTheme};
use crate::ui::nav::{NavController, ShellActions};
use crate::ui::primitives::{icon_btn_tip, named_debug_selector, theme, tr, with_tooltip};
use crate::widgets::terminal::TerminalView;

/// 终端标签页绑定的运行位置目标（本地工作区目录或前台 SSH 远程主机 + 目录）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TerminalTarget {
    Local(PathBuf),
    Remote { host: String, cwd: String },
}

/// 根据当前宿主机状态解析新建终端标签页应落入的本地或远程 SSH 目标位置。
pub(crate) fn resolve_terminal_target(cx: &App) -> TerminalTarget {
    if let Some(rt) = cx.try_global::<HostRuntime>() {
        if let Some((host, cwd)) = rt.agent.foreground_remote_workspace() {
            return TerminalTarget::Remote { host, cwd };
        }
        let ws = rt.agent.workspace();
        if !ws.as_os_str().is_empty() {
            return TerminalTarget::Local(ws);
        }
    }
    TerminalTarget::Local(PathBuf::from("."))
}

struct TerminalTab {
    id: String,
    seq: usize,
    target: TerminalTarget,
    entity: Entity<TerminalView>,
}

/// 底部可折叠多标签交互式终端工作区。
pub struct BottomTerminalDock {
    tabs: Vec<TerminalTab>,
    active_tab_id: Option<String>,
    next_seq: usize,
    last_focus_seq: u64,
    last_workspace_rev: u64,
    last_target: Option<TerminalTarget>,
}

impl BottomTerminalDock {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let nav = NavController::entity(cx);
        let initial_rev = nav.read(cx).workspace_rev;
        cx.observe(&nav, |this, nav_ent, cx| {
            let rev = nav_ent.read(cx).workspace_rev;
            if rev != this.last_workspace_rev {
                this.last_workspace_rev = rev;
                this.sync_workspace_terminal(cx);
            }
        })
        .detach();
        Self {
            tabs: Vec::new(),
            active_tab_id: None,
            next_seq: 1,
            last_focus_seq: 0,
            last_workspace_rev: initial_rev,
            last_target: None,
        }
    }

    fn sync_workspace_terminal(&mut self, cx: &mut Context<Self>) {
        if self.tabs.is_empty() {
            return;
        }
        let next = resolve_terminal_target(cx);
        if self.last_target.as_ref() == Some(&next) {
            return;
        }
        if let Some(existing) = self
            .tabs
            .iter()
            .find(|t| t.target == next)
            .map(|t| t.id.clone())
        {
            self.last_target = Some(next);
            self.active_tab_id = Some(existing);
            cx.notify();
            return;
        }
        self.spawn_terminal_tab(cx);
    }

    fn ensure_first_terminal(&mut self, cx: &mut Context<Self>) {
        if self.tabs.is_empty() {
            self.spawn_terminal_tab(cx);
        }
    }

    /// 新建一个绑定当前工作区的独立 PTY 终端标签页并切为激活态（SSH 远程会话自动直连远端目录）。
    pub fn spawn_terminal_tab(&mut self, cx: &mut Context<Self>) {
        let target = resolve_terminal_target(cx);
        self.last_target = Some(target.clone());
        // 单测期走确定性无头终端：i686 Windows CI 上真实 ConPTY（portable-pty）
        // 在测试进程内会确定性 STATUS_ACCESS_VIOLATION（run 48393940235 /
        // 48416881929 实证），且单测本就不应拉起真实 shell 子进程。
        #[cfg(test)]
        {
            let term = cx.new(|cx| TerminalView::new_headless(80, 24, cx));
            self.push_tab(term, target, cx);
        }
        #[cfg(not(test))]
        {
            let term = match (&target, cx.try_global::<HostRuntime>().cloned()) {
                (TerminalTarget::Remote { host, cwd }, Some(rt)) => {
                    let h = host.clone();
                    let d = cwd.clone();
                    let a = rt.agent.clone();
                    let th = rt.tokio_handle();
                    cx.new(|cx| TerminalView::new_remote_pty(a, h, d, th, cx))
                }
                (TerminalTarget::Local(ws), _) => {
                    let p = ws.clone();
                    cx.new(|cx| TerminalView::new_pty(p, cx))
                }
                (TerminalTarget::Remote { .. }, None) => {
                    cx.new(|cx| TerminalView::new_pty(PathBuf::from("."), cx))
                }
            };
            self.push_tab(term, target, cx);
        }
    }

    /// 测试期专用的无头终端标签页构造方法（不拉起真实 shell 子进程）。
    #[cfg(test)]
    pub(crate) fn spawn_headless_tab_for_test(&mut self, cx: &mut Context<Self>) -> String {
        let target = resolve_terminal_target(cx);
        self.last_target = Some(target.clone());
        let term = cx.new(|cx| TerminalView::new_headless(80, 24, cx));
        self.push_tab(term, target, cx)
    }

    #[cfg(all(test, feature = "test-support"))]
    pub(crate) fn tab_targets(&self) -> Vec<(String, TerminalTarget)> {
        self.tabs
            .iter()
            .map(|t| (t.id.clone(), t.target.clone()))
            .collect()
    }

    fn push_tab(
        &mut self,
        entity: Entity<TerminalView>,
        target: TerminalTarget,
        cx: &mut Context<Self>,
    ) -> String {
        let seq = self.next_seq;
        self.next_seq += 1;
        let id = format!("term-{seq}");
        self.tabs.push(TerminalTab {
            id: id.clone(),
            seq,
            target,
            entity,
        });
        self.active_tab_id = Some(id.clone());
        cx.notify();
        id
    }

    /// 切换激活的终端标签页。
    pub fn activate_tab(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.tabs.iter().any(|t| t.id == id) {
            self.active_tab_id = Some(id.to_string());
            cx.notify();
        }
    }

    /// 关闭指定终端标签页（若已全部关闭则自动收起底部终端栏）。
    pub fn close_tab(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(pos) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        self.tabs.remove(pos);
        if self.tabs.is_empty() {
            self.active_tab_id = None;
            ShellActions::toggle_term(cx);
        } else if self.active_tab_id.as_deref() == Some(id) {
            let next_idx = pos.min(self.tabs.len().saturating_sub(1));
            self.active_tab_id = Some(self.tabs[next_idx].id.clone());
        }
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn tab_ids(&self) -> Vec<String> {
        self.tabs.iter().map(|t| t.id.clone()).collect()
    }

    #[cfg(test)]
    pub(crate) fn active_tab_id(&self) -> Option<&str> {
        self.active_tab_id.as_deref()
    }
}

impl Render for BottomTerminalDock {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let shell = cx
            .try_global::<ShellUiHandle>()
            .map(|h| h.0.read(cx).clone())
            .unwrap_or_else(|| ShellUiStore::from_persisted(&Default::default()));
        if !shell.term_open {
            return div().into_any_element();
        }
        self.ensure_first_terminal(cx);

        let active_id = self
            .active_tab_id
            .clone()
            .or_else(|| self.tabs.first().map(|tab| tab.id.clone()));
        let active_entity = active_id
            .as_deref()
            .and_then(|aid| self.tabs.iter().find(|tab| tab.id == aid))
            .map(|tab| tab.entity.clone());
        if shell.focus_term_seq != self.last_focus_seq {
            self.last_focus_seq = shell.focus_term_seq;
            if let Some(term) = active_entity.as_ref() {
                term.read(cx).focus_handle(cx).focus(window, cx);
            }
        }

        let base_label = tr("bottom.terminal", cx);
        let close_tip = tr("harness.dock.closeTab", cx);
        let height = shell.term_height.clamp(140, 480) as f32;

        let tab_pills = self.tabs.iter().map(|tab| {
            let is_active = active_id.as_deref() == Some(tab.id.as_str());
            let title = tab
                .entity
                .read(cx)
                .title()
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("{base_label} {}", tab.seq));
            render_term_tab_pill(
                &tab.id,
                title,
                is_active,
                &close_tip,
                &t,
                cx.entity().downgrade(),
            )
        });

        div()
            .id("zhuye-bottom-dock")
            .debug_selector(|| "zhuye-bottom-dock".into())
            .h(px(height))
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(t.bg_2)
            .border_t_1()
            .border_color(t.line)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(10.0))
                    .py(px(4.0))
                    .border_b_1()
                    .border_color(t.line)
                    .bg(t.surface)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .overflow_hidden()
                            .children(tab_pills)
                            .child(
                                icon_btn_tip(
                                    "bottom-term-new",
                                    IconName::Plus,
                                    false,
                                    tr("bottom.newTerminal", cx),
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.spawn_terminal_tab(cx);
                                    },
                                )),
                            ),
                    )
                    .child(
                        icon_btn_tip(
                            "bottom-close",
                            IconName::Close,
                            false,
                            tr("harness.dock.collapse", cx),
                            &t,
                        )
                        .on_click(|_, _, cx| ShellActions::toggle_term(cx)),
                    ),
            )
            .child(div().flex_1().overflow_hidden().child(match active_entity {
                Some(term) => term.into_any_element(),
                None => div().into_any_element(),
            }))
            .into_any_element()
    }
}

fn render_term_tab_pill(
    id: &str,
    label: String,
    active: bool,
    close_tip: &str,
    t: &ZhuyeTheme,
    weak_dock: gpui_kit::WeakEntity<BottomTerminalDock>,
) -> gpui_kit::Div {
    let hover = t.fill;
    let tab_elem_id = ElementId::from(SharedString::from(format!("bottom-tab-{id}")));
    let close_elem_id = ElementId::from(SharedString::from(format!("bottom-term-close-{id}")));
    let id_act = id.to_string();
    let id_cls = id.to_string();
    let weak_act = weak_dock.clone();
    let weak_cls = weak_dock;

    div()
        .flex()
        .items_center()
        .gap(px(2.0))
        .px(px(6.0))
        .py(px(2.0))
        .rounded(px(RADIUS_XS))
        .bg(if active {
            t.accent_soft
        } else {
            t.bg.opacity(0.0)
        })
        .border_1()
        .border_color(if active {
            t.accent_line
        } else {
            t.bg.opacity(0.0)
        })
        .child(named_debug_selector(
            div()
                .id(tab_elem_id.clone())
                .flex()
                .items_center()
                .gap(px(4.0))
                .text_color(if active { t.accent } else { t.fg_3 })
                .text_size(px(t.fs_xs))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(move |_, _, cx| {
                    let _ = weak_act.update(cx, |this, cx| this.activate_tab(&id_act, cx));
                })
                .child(
                    Icon::new(IconName::SquareTerminal)
                        .size(px(11.0))
                        .text_color(if active { t.accent } else { t.fg_4 }),
                )
                .child(label),
            &tab_elem_id,
        ))
        .child(with_tooltip(
            named_debug_selector(
                div()
                    .id(close_elem_id.clone())
                    .p(px(2.0))
                    .rounded(px(RADIUS_XS))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(move |_, _, cx| {
                        let _ = weak_cls.update(cx, |this, cx| this.close_tab(&id_cls, cx));
                    })
                    .child(Icon::new(IconName::Close).size(px(10.0)).text_color(t.fg_4)),
                &close_elem_id,
            ),
            close_tip.to_string(),
        ))
}
