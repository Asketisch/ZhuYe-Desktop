//! 右栏「计划」页签（含 Request / Ready 审批动作、草稿提交与 Markdown 正文）。

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_protocol::PlanApprovalChoice;

use crate::app::HostRuntime;
use crate::stores::types::{AgentState, PendingPlanKind, ToastKind};
use crate::stores::{
    AgentStoreHandle, DockTabKind, PreferencesStore, ShellUiHandle, TurnRunStatus,
};
use crate::theme::tokens::{RADIUS_MD, ZhuyeTheme};
use crate::ui::nav::ShellActions;
use crate::ui::primitives::{
    pill_btn, status_dot, theme, tr, with_running_capsule_glow, with_tooltip,
};
use crate::widgets::markdown::{ImageLightbox, MessageMarkdownView};

use crate::ui::harness::dock_tabs::{PlanDockKey, read_plan_dock_key};

/// 右栏「计划」页签。
pub struct PlanDockView {
    md_view: Option<Entity<MessageMarkdownView>>,
    rendered_key: String,
    lightbox: Entity<ImageLightbox>,
    last_key: PlanDockKey,
}

impl PlanDockView {
    pub fn new(lightbox: Entity<ImageLightbox>, cx: &mut Context<Self>) -> Self {
        let initial_key =
            if let Some(agent_store) = cx.try_global::<AgentStoreHandle>().map(|h| h.0.clone()) {
                let init = read_plan_dock_key(agent_store.read(cx).state());
                cx.observe(&agent_store, |this, store, cx| {
                    let next = read_plan_dock_key(store.read(cx).state());
                    if next != this.last_key {
                        this.last_key = next;
                        cx.notify();
                    }
                })
                .detach();
                init
            } else {
                PlanDockKey::default()
            };
        if let Some(shell) = cx.try_global::<ShellUiHandle>().map(|h| h.0.clone()) {
            cx.observe(&shell, |_, _, cx| cx.notify()).detach();
        }
        Self {
            md_view: None,
            rendered_key: String::new(),
            lightbox,
            last_key: initial_key,
        }
    }

    fn sync_markdown(&mut self, id: &str, markdown: &str, cx: &mut Context<Self>) {
        let next_key = format!("{id}:{}", markdown.len());
        if self.rendered_key == next_key && self.md_view.is_some() {
            return;
        }
        self.rendered_key = next_key;
        let md = markdown.to_string();
        let lb = Some(self.lightbox.clone());
        match &self.md_view {
            Some(ent) => ent.update(cx, |v, cx| {
                v.set_markdown(&md, false, cx);
            }),
            None => {
                let ent = cx.new(|_| MessageMarkdownView::new("plan-dock-md", md, false, lb));
                self.md_view = Some(ent);
            }
        }
    }
}

impl Render for PlanDockView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let (pending, draft, plan, permission_mode, running) = cx
            .try_global::<AgentStoreHandle>()
            .map(|h| {
                let st = h.0.read(cx).state();
                let running = st
                    .turns()
                    .iter()
                    .any(|tn| tn.status == TurnRunStatus::Streaming);
                (
                    st.pending_plan().cloned(),
                    st.plan_draft().cloned(),
                    st.plan().cloned(),
                    st.permission_mode().to_string(),
                    running,
                )
            })
            .unwrap_or_default();
        let show_request = pending
            .as_ref()
            .is_some_and(|p| p.kind == PendingPlanKind::Request && permission_mode != "plan");
        let show_ready = pending
            .as_ref()
            .is_some_and(|p| p.kind != PendingPlanKind::Request);
        let show_draft_submit = permission_mode == "plan"
            && plan.is_none()
            && draft.is_some()
            && pending.is_none()
            && !running;

        if let Some(p) = &plan {
            self.sync_markdown(&p.plan_id, &p.markdown, cx);
        } else if let Some(d) = &draft {
            self.sync_markdown(&d.draft_id, &d.markdown, cx);
        } else {
            self.md_view = None;
            self.rendered_key.clear();
        }

        div()
            .id("plan-dock-scroll")
            .size_full()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .p(px(12.0))
            .when(show_request, |this| {
                let p = pending.clone().expect("checked");
                let id_ok = p.id.clone();
                let id_no = p.id.clone();
                this.child(
                    plan_card(tr("plan.card.pendingTitle", cx), &t)
                        .child(
                            div()
                                .text_size(px(t.fs_sm))
                                .text_color(t.fg_2)
                                .child(p.content),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    pill_btn(
                                        "plan-dock-enter",
                                        tr("plan.card.enter", cx),
                                        true,
                                        &t,
                                    )
                                    .on_click(
                                        move |_, _, cx| {
                                            approve_plan_global(
                                                id_ok.clone(),
                                                PlanApprovalChoice::ManualApprove,
                                                cx,
                                            );
                                        },
                                    ),
                                )
                                .child(
                                    pill_btn(
                                        "plan-dock-decline",
                                        tr("plan.card.decline", cx),
                                        false,
                                        &t,
                                    )
                                    .on_click(
                                        move |_, _, cx| {
                                            approve_plan_global(
                                                id_no.clone(),
                                                PlanApprovalChoice::Revise,
                                                cx,
                                            );
                                        },
                                    ),
                                ),
                        ),
                )
            })
            .when(show_ready, |this| {
                let p = pending.clone().expect("checked");
                let id_auto = p.id.clone();
                let id_manual = p.id.clone();
                let id_revise = p.id.clone();
                this.child(
                    plan_card(tr("plan.card.pendingTitle", cx), &t).child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(6.0))
                            .child(
                                pill_btn(
                                    "plan-dock-approve",
                                    tr("plan.card.approveExecution", cx),
                                    true,
                                    &t,
                                )
                                .on_click(move |_, _, cx| {
                                    approve_plan_global(
                                        id_auto.clone(),
                                        PlanApprovalChoice::AutoMode,
                                        cx,
                                    );
                                }),
                            )
                            .child(
                                pill_btn(
                                    "plan-dock-manual",
                                    tr("plan.card.manualApprove", cx),
                                    false,
                                    &t,
                                )
                                .on_click(move |_, _, cx| {
                                    approve_plan_global(
                                        id_manual.clone(),
                                        PlanApprovalChoice::ManualApprove,
                                        cx,
                                    );
                                }),
                            )
                            .child(
                                pill_btn("plan-dock-revise", tr("plan.card.revise", cx), false, &t)
                                    .on_click(move |_, _, cx| {
                                        approve_plan_global(
                                            id_revise.clone(),
                                            PlanApprovalChoice::Revise,
                                            cx,
                                        );
                                    }),
                            ),
                    ),
                )
            })
            .when(show_draft_submit, |this| {
                this.child(
                    plan_card(tr("inspector.plan.draft", cx), &t).child(
                        pill_btn(
                            "plan-dock-submit",
                            tr("plan.dock.submitAndRun", cx),
                            true,
                            &t,
                        )
                        .on_click(|_, _, cx| {
                            let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
                                return;
                            };
                            let store_h = cx.try_global::<AgentStoreHandle>().cloned();
                            cx.spawn(async move |cx| {
                                let res = host
                                    .spawn_agent(|agent| async move {
                                        services::agent::exit_plan_mode(&agent).await
                                    })
                                    .await;
                                let err_msg = match res {
                                    Ok(Ok(_)) => return,
                                    Ok(Err(e)) => e.msg,
                                    Err(je) => format!("退出计划模式任务异常终止: {je}"),
                                };
                                tracing::warn!(error = %err_msg, "plan dock submit_and_run failed");
                                if let Some(store_h) = store_h {
                                    // 修复依据：cx.update 返回 unit，`let _ =` 绑定触发
                                    // clippy::let_unit_value（清单级 clippy::all = "deny"）。
                                    cx.update(|cx| {
                                        store_h.0.update(cx, |store, cx| {
                                            store.push_toast(
                                                ToastKind::Error,
                                                format!("提交计划失败：{err_msg}"),
                                                cx,
                                            );
                                        });
                                    });
                                }
                            })
                            .detach();
                        }),
                    ),
                )
            })
            .when(
                permission_mode == "plan" && !show_request && !show_ready && !show_draft_submit,
                |this| {
                    this.child(plan_card(tr("plan.title", cx), &t).child(
                        pill_btn("plan-dock-exit", tr("plan.exit", cx), false, &t).on_click(
                            |_, _, cx| {
                                crate::stores::session_effects::exit_plan_mode_effect(cx);
                            },
                        ),
                    ))
                },
            )
            .child(match &self.md_view {
                Some(view) => div().w_full().child(view.clone()).into_any_element(),
                None => div()
                    .py(px(24.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(t.fs_sm))
                    .text_color(t.fg_4)
                    .child(tr("inspector.plan.empty", cx))
                    .into_any_element(),
            })
    }
}

/// 在任意视图内响应计划审批并清空对应挂起项。
pub(crate) fn approve_plan_global(id: String, choice: PlanApprovalChoice, cx: &mut App) {
    let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
        return;
    };
    let Some(store_h) = cx.try_global::<AgentStoreHandle>().cloned() else {
        return;
    };
    store_h.0.update(cx, |store, cx| {
        store.approve_plan(id, choice, host.agent.clone(), cx);
    });
}

/// 当输入框提交修订意见时，若当前存在挂起的 Plan 审批则同步以 `Revise` 放行，返回是否命中。
pub(crate) fn revise_pending_plan_if_any(cx: &mut App) -> bool {
    let pending_id = cx
        .try_global::<AgentStoreHandle>()
        .and_then(|h| h.0.read(cx).state().pending_plan().map(|p| p.id.clone()));
    let Some(id) = pending_id else {
        return false;
    };
    approve_plan_global(id, PlanApprovalChoice::Revise, cx);
    true
}

/// 计划自动浮出状态跟踪器（避免同草稿/同计划重复抢焦点，新终稿到达时再次自动展开）。
#[derive(Debug, Default)]
pub(crate) struct PlanSurfacingTracker {
    pub(crate) last_key: Option<String>,
    pub(crate) last_session_id: Option<String>,
    pub(crate) auto_approved_req_id: Option<String>,
}

/// 从只读 `AgentState` 提取计划浮出判断所需的轻量快照（及时释放实体借用）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PlanSurfaceSnapshot {
    pub(crate) session_id: Option<String>,
    pub(crate) permission_mode: String,
    pub(crate) pending_id_and_kind: Option<(String, PendingPlanKind)>,
    pub(crate) plan_id: Option<String>,
    pub(crate) draft_path: Option<String>,
}

impl PlanSurfaceSnapshot {
    pub(crate) fn from_state(state: &AgentState) -> Self {
        Self {
            session_id: state.loaded_session_id().map(str::to_owned),
            permission_mode: state.permission_mode().to_owned(),
            pending_id_and_kind: state.pending_plan().map(|p| (p.id.clone(), p.kind)),
            plan_id: state.plan().map(|p| p.plan_id.clone()),
            draft_path: state
                .plan_draft()
                .map(|d| d.path.clone().unwrap_or_else(|| d.draft_id.clone())),
        }
    }
}

/// 根据计划草稿/终稿/审批门的变化自动在右侧 Dock 展开「计划模式」标签页（对齐 Tauri `usePlanSurfacing`）。
pub(crate) fn sync_plan_surfacing(
    tracker: &mut PlanSurfacingTracker,
    snap: PlanSurfaceSnapshot,
    cx: &mut App,
) {
    if snap.permission_mode == "plan"
        && let Some((ref req_id, PendingPlanKind::Request)) = snap.pending_id_and_kind
    {
        if tracker.auto_approved_req_id.as_deref() != Some(req_id.as_str()) {
            tracker.auto_approved_req_id = Some(req_id.clone());
            let approve_id = req_id.clone();
            cx.defer(move |cx| {
                approve_plan_global(approve_id, PlanApprovalChoice::ManualApprove, cx);
            });
        }
    } else {
        tracker.auto_approved_req_id = None;
    }

    let next_key = match &snap.pending_id_and_kind {
        Some((id, PendingPlanKind::Ready)) => Some(format!("ready-gate:{id}")),
        _ => snap
            .plan_id
            .as_ref()
            .map(|id| format!("plan:{id}"))
            .or_else(|| snap.draft_path.as_ref().map(|path| format!("draft:{path}"))),
    };

    let session_changed = snap.session_id != tracker.last_session_id;
    tracker.last_session_id = snap.session_id;

    if next_key != tracker.last_key {
        tracker.last_key = next_key.clone();
        if next_key.is_some() {
            ShellActions::open_dock_tab(DockTabKind::Plan, cx);
        } else if session_changed
            && snap.permission_mode != "plan"
            && let Some(sh) = cx.try_global::<ShellUiHandle>().cloned()
            && let Some(prefs) = cx.try_global::<PreferencesStore>().cloned()
            && sh
                .0
                .read(cx)
                .open_tabs
                .iter()
                .any(|t| t.kind == DockTabKind::Plan)
        {
            sh.0.update(cx, |s, cx| s.close_dock_tab("tab-plan", &prefs, cx));
        }
    }
}

fn plan_card(title: impl Into<String>, t: &ZhuyeTheme) -> gpui_kit::Div {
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

/// 渲染会话区域右上角计划状态胶囊（运行态附带外圈柔光呼吸灯，点击打开右栏计划面板）。
pub(crate) fn render_chat_plan_capsule(
    state: &AgentState,
    running: bool,
    t: &ZhuyeTheme,
    cx: &App,
) -> Option<AnyElement> {
    let active = state.permission_mode() == "plan"
        || state.plan().is_some()
        || state.plan_draft().is_some()
        || state.pending_plan().is_some();
    if !active {
        return None;
    }
    let label = if state.pending_plan().is_some() || state.plan().is_some() {
        format!(
            "{} · {}",
            tr("statusPanel.plan", cx),
            tr("statusPanel.plan_ready", cx)
        )
    } else if state.plan_draft().is_some() {
        format!(
            "{} · {}",
            tr("statusPanel.plan", cx),
            tr("statusPanel.plan_draft", cx)
        )
    } else {
        tr("plan.title", cx)
    };
    let hover = t.accent_soft;
    let plan_running = running && state.permission_mode() == "plan";
    let pill = div()
        .id("chat-plan-capsule")
        .debug_selector(|| "chat-plan-capsule".into())
        .flex()
        .items_center()
        .gap(px(5.0))
        .px(px(9.0))
        .py(px(3.0))
        .rounded(px(999.0))
        .bg(t.accent_bg)
        .border_1()
        .border_color(t.accent_line)
        .text_size(px(t.fs_xs))
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .text_color(t.accent)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(|_, _, cx| ShellActions::open_dock_tab(DockTabKind::Plan, cx))
        .child(if plan_running {
            status_dot("chat-plan-capsule-dot", 5.5, t.accent, true)
        } else {
            Icon::new(IconName::File)
                .size(px(12.0))
                .text_color(t.accent)
                .into_any_element()
        })
        .child(label);

    Some(with_running_capsule_glow(
        with_tooltip(pill, tr("plan.title", cx)),
        "chat-plan-capsule-glow",
        t.accent,
        plan_running,
    ))
}
