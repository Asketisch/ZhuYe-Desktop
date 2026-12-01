//! Composer 顶部上下文条与底栏选择器胶囊行状态实体。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    Anchor, AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::effort::EffortCapability;
use zhuye_desktop_host::services::git::{BranchInfo, GitStatus, WorktreeInfo};
use zhuye_desktop_host::services::workspaces::WorkspaceInfo;

use crate::app::HostRuntime;
use crate::os::dialogs::pick_directory;
use crate::stores::AgentStoreHandle;
use crate::stores::types::WorktreeIntent;
use crate::theme::tokens::{RADIUS_XS, ZhuyeTheme};
use crate::ui::input::picker_popups::{render_footer_picker, render_picker_popover};
use crate::ui::nav::NavController;
use crate::ui::primitives::tr;

/// 当前打开的选择器弹层。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivePicker {
    Workspace,
    Branch,
    Permission,
    Model,
    Effort,
    Prompt,
}

#[derive(Debug, Clone)]
pub struct ModelPickTarget {
    pub group: String,
    pub model: String,
    pub credential: Option<String>,
    pub display: String,
}

/// Composer 上下控制条与选择器状态实体。
pub struct ComposerPickersState {
    pub active_picker: Option<ActivePicker>,
    pub workspaces: Vec<WorkspaceInfo>,
    pub git_status: Option<GitStatus>,
    pub branches: Vec<BranchInfo>,
    pub worktrees: Vec<WorktreeInfo>,
    pub effort: Option<EffortCapability>,
    pub model_targets: Vec<ModelPickTarget>,
    pub current_model_spec: String,
    pub test_catalog_path: Option<std::path::PathBuf>,
}

impl ComposerPickersState {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            active_picker: None,
            workspaces: Vec::new(),
            git_status: None,
            branches: Vec::new(),
            worktrees: Vec::new(),
            effort: None,
            model_targets: Vec::new(),
            current_model_spec: String::new(),
            test_catalog_path: None,
        };
        this.refresh_all(cx);
        this
    }

    /// 打开指定选择器并拉取最新选项数据。
    pub fn open(&mut self, picker: ActivePicker, cx: &mut Context<Self>) {
        self.active_picker = Some(picker);
        self.refresh_all(cx);
        cx.notify();
    }

    /// 仅当当前打开的选择器仍为 `picker` 时关闭（防止切到另一选择器时被旧浮层关掉）。
    pub fn close_if(&mut self, picker: ActivePicker, cx: &mut Context<Self>) {
        if self.active_picker == Some(picker) {
            self.active_picker = None;
            cx.notify();
        }
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.active_picker.take().is_some() {
            cx.notify();
        }
    }

    /// 并行刷新工作区列表、Git 状态/分支/Worktree、模型组列表与推理深度能力。
    pub fn refresh_all(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let status = services::config::agent_status(&host.agent);
        let cur_spec = if status.has_model {
            status.model
        } else {
            String::new()
        };
        let effort = services::effort::effort_capability(&host.agent);
        let mut catalog = if let Some(path) = &self.test_catalog_path {
            services::models::ModelProvidersUiCatalog::load_from(path)
        } else if cfg!(test) {
            services::models::ModelProvidersUiCatalog::default()
        } else {
            services::models::ModelProvidersUiCatalog::load_default()
        };
        let targets = {
            let cfg_lock = host.agent.cfg();
            let cfg = cfg_lock.read();
            catalog.reconcile_with_config(&cfg);
            services::models::collect_chat_model_targets(&cfg, &catalog)
                .into_iter()
                .map(|entry| {
                    let display = match (entry.model.is_empty(), entry.credential_label.as_deref())
                    {
                        (true, _) => entry.group_label,
                        (false, Some(cred)) => {
                            format!("{} · {} ({cred})", entry.group_label, entry.model)
                        }
                        (false, None) => format!("{} · {}", entry.group_label, entry.model),
                    };
                    ModelPickTarget {
                        group: entry.group_id,
                        model: entry.model,
                        credential: entry.credential_label,
                        display,
                    }
                })
                .collect()
        };
        self.current_model_spec = cur_spec;
        self.effort = Some(effort);
        self.model_targets = targets;

        cx.spawn(async move |weak, cx| {
            let (ws, st, br, wt) = host
                .tokio
                .spawn(async move {
                    let ws = services::workspaces::list_workspaces().unwrap_or_default();
                    let st = services::git::git_status().ok();
                    let br = services::git::git_branches().unwrap_or_default();
                    let wt = services::git::list_worktrees().unwrap_or_default();
                    (ws, st, br, wt)
                })
                .await
                .unwrap_or_default();
            let _ = weak.update(cx, |this, cx| {
                this.workspaces = ws;
                this.git_status = st;
                this.branches = br;
                this.worktrees = wt;
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn pick_new_workspace(&mut self, cx: &mut Context<Self>) {
        let prompt = tr("composer.topBar.addWorkspace", cx);
        let task = pick_directory(prompt, cx);
        cx.spawn(async move |weak, cx| {
            let Some(path) = task.await else {
                return;
            };
            let path_str = path.display().to_string();
            let Some(host) = cx.update(|cx| cx.try_global::<HostRuntime>().cloned()) else {
                return;
            };
            let res = host
                .tokio
                .spawn(async move {
                    services::workspaces::set_workspace(&host.agent, path_str, Some(true)).await
                })
                .await;
            if let Ok(Ok(())) = res {
                let _ = weak.update(cx, |this, cx| {
                    this.active_picker = None;
                    this.refresh_all(cx);
                    NavController::trigger_session_refresh(cx);
                });
            }
        })
        .detach();
    }
}

/// 渲染输入卡顶栏（工作区胶囊 / Git 分支或 worktree 起点 / + 添加工作区 / Worktree 隔离开关）。
pub(crate) fn render_composer_top_bar(
    pickers: &gpui_kit::Entity<ComposerPickersState>,
    t: &ZhuyeTheme,
    cx: &App,
) -> AnyElement {
    let st = pickers.read(cx);
    let current_ws = cx
        .try_global::<HostRuntime>()
        .map(|rt| rt.agent.workspace().display().to_string())
        .unwrap_or_default();
    let ws_name = current_ws
        .rsplit(['/', '\\'])
        .find(|s| !s.is_empty())
        .unwrap_or(&current_ws)
        .to_string();
    let branch_label = st
        .git_status
        .as_ref()
        .filter(|g| g.is_repo)
        .and_then(|g| g.branch.clone());
    let worktree_intent = cx
        .try_global::<AgentStoreHandle>()
        .and_then(|h| h.0.read(cx).state.worktree_intent.clone());
    let in_worktree = !current_ws.is_empty()
        && st.worktrees.iter().any(|w| {
            w.isolated && w.path.trim_end_matches('/') == current_ws.trim_end_matches('/')
        });

    let (ent_ws, ent_add, ent_br) = (pickers.clone(), pickers.clone(), pickers.clone());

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
                            tr("composer.topBar.workspace", cx)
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
                })
                .child(
                    top_pill(
                        "top-add-ws",
                        IconName::Plus,
                        tr("composer.topBar.addWorkspace", cx),
                        false,
                        t,
                    )
                    .on_click(move |_, _, cx| {
                        ent_add.update(cx, |s, cx| s.pick_new_workspace(cx));
                    }),
                ),
        )
        .child(
            div()
                .id("top-worktree-toggle")
                .px(px(7.0))
                .py(px(2.5))
                .rounded(px(RADIUS_XS))
                .bg(if in_worktree || worktree_intent.is_some() {
                    t.accent_soft
                } else {
                    t.surface_2
                })
                .border_1()
                .border_color(if in_worktree || worktree_intent.is_some() {
                    t.accent_line
                } else {
                    t.line
                })
                .text_size(px(t.fs_xs))
                .text_color(if in_worktree || worktree_intent.is_some() {
                    t.accent
                } else {
                    t.fg_3
                })
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    if in_worktree {
                        return;
                    }
                    if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                        h.0.update(cx, |store, cx| {
                            store.state.worktree_intent = if store.state.worktree_intent.is_some() {
                                None
                            } else {
                                Some(WorktreeIntent::Auto)
                            };
                            cx.notify();
                        });
                    }
                })
                .child(if in_worktree {
                    "Worktree ●"
                } else {
                    "Worktree"
                }),
        )
        .into_any_element()
}

/// 渲染输入卡底栏四联选择器触发胶囊（权限 / Prompt / 模型 / 思考强度）。
pub(crate) fn render_bottom_picker_pills(
    pickers: &gpui_kit::Entity<ComposerPickersState>,
    t: &ZhuyeTheme,
    cx: &App,
) -> (AnyElement, AnyElement) {
    let st = pickers.read(cx);
    let agent_state = cx
        .try_global::<AgentStoreHandle>()
        .map(|h| h.0.read(cx).state.clone())
        .unwrap_or_default();
    let turns_empty = agent_state.turns.is_empty();
    let perm_label = match agent_state.permission_mode.as_str() {
        "auto" => tr("composer.controls.perm.auto", cx),
        "prompt" => tr("composer.controls.perm.ask", cx),
        "plan" => tr("composer.controls.perm.plan", cx),
        other => other.to_string(),
    };
    let model_label = if st.current_model_spec.is_empty() {
        tr("shell.noModel", cx)
    } else {
        st.current_model_spec
            .rsplit('/')
            .next()
            .unwrap_or(&st.current_model_spec)
            .to_string()
    };
    let effort_label = st
        .effort
        .as_ref()
        .and_then(|e| e.effective.clone())
        .unwrap_or_else(|| "low".to_string());

    let (p_perm, p_prompt, p_model, p_eff) = (
        pickers.clone(),
        pickers.clone(),
        pickers.clone(),
        pickers.clone(),
    );

    let left = div()
        .flex()
        .items_center()
        .gap(px(4.0))
        .child(render_footer_picker(
            "pick-perm",
            perm_label,
            ActivePicker::Permission,
            Anchor::BottomLeft,
            &p_perm,
            t,
            cx,
        ))
        .when(turns_empty, |row| {
            row.child(render_footer_picker(
                "pick-prompt",
                tr("composer.controls.prompt", cx),
                ActivePicker::Prompt,
                Anchor::BottomLeft,
                &p_prompt,
                t,
                cx,
            ))
        })
        .into_any_element();

    let right = div()
        .flex()
        .items_center()
        .gap(px(4.0))
        .child(render_footer_picker(
            "pick-model",
            model_label,
            ActivePicker::Model,
            Anchor::BottomRight,
            &p_model,
            t,
            cx,
        ))
        .child(render_footer_picker(
            "pick-effort",
            effort_label,
            ActivePicker::Effort,
            Anchor::BottomRight,
            &p_eff,
            t,
            cx,
        ))
        .into_any_element();

    (left, right)
}

fn top_pill(
    id: &'static str,
    icon: IconName,
    label: String,
    active: bool,
    t: &ZhuyeTheme,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let hover = t.fill;
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(4.0))
        .px(px(7.0))
        .py(px(2.5))
        .rounded(px(RADIUS_XS))
        .bg(if active { t.accent_soft } else { t.surface_2 })
        .border_1()
        .border_color(if active { t.accent_line } else { t.line })
        .text_size(px(t.fs_xs))
        .text_color(if active { t.accent } else { t.fg_2 })
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(Icon::new(icon).size(px(11.0)).text_color(t.fg_3))
        .child(label)
}
