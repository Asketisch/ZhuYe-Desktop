//! Composer 顶部上下文条与底栏选择器胶囊行状态实体。

use std::collections::BTreeSet;

use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{Disableable as _, Icon, IconName};
use gpui_kit::{
    Anchor, AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::effort::EffortCapability;
use zhuye_desktop_host::services::git::{BranchInfo, GitStatus, WorktreeInfo};
use zhuye_desktop_host::services::prompts::PromptCatalogSnapshot;
use zhuye_desktop_host::services::workspaces::WorkspaceInfo;
use zhuye_protocol::{ApprovalPolicy, PromptSelection};

use crate::app::HostRuntime;
use crate::stores::policy::read_approval_policy;
use crate::stores::types::WorktreeIntent;
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::theme::tokens::{RADIUS_XS, ZhuyeTheme};
use crate::ui::input::picker_popups::{render_footer_picker, render_picker_popover};
use crate::ui::input::prompt_picker_state::{
    current_prompt_selection, effective_prompt_catalog, group_id_for_profile, prompt_pill_label,
};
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
    pub prompt_catalog: PromptCatalogSnapshot,
    pub auto_prompt_preview: Option<String>,
    pub expanded_prompt_groups: BTreeSet<String>,
    pub active_prompt_group: Option<String>,
    pub test_catalog_path: Option<std::path::PathBuf>,
    last_workspace_rev: u64,
}

impl ComposerPickersState {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let nav = crate::ui::nav::NavController::entity(cx);
        let initial_rev = nav.read(cx).workspace_rev;
        let mut this = Self {
            active_picker: None,
            workspaces: Vec::new(),
            git_status: None,
            branches: Vec::new(),
            worktrees: Vec::new(),
            effort: None,
            model_targets: Vec::new(),
            current_model_spec: String::new(),
            prompt_catalog: PromptCatalogSnapshot::default(),
            auto_prompt_preview: None,
            expanded_prompt_groups: BTreeSet::new(),
            active_prompt_group: None,
            test_catalog_path: None,
            last_workspace_rev: initial_rev,
        };
        cx.observe(&nav, |this, nav, cx| {
            let rev = nav.read(cx).workspace_rev;
            if rev != this.last_workspace_rev {
                this.last_workspace_rev = rev;
                this.refresh_all(cx);
            }
        })
        .detach();
        this.refresh_all(cx);
        this
    }

    /// 打开指定选择器并拉取最新选项数据；提示词浮层打开时自动选中当前所在厂商组。
    pub fn open(&mut self, picker: ActivePicker, cx: &mut Context<Self>) {
        self.active_picker = Some(picker);
        self.refresh_all(cx);
        if picker == ActivePicker::Prompt {
            self.active_prompt_group = None;
            if let PromptSelection::Manual { profile } = current_prompt_selection(self, cx) {
                let (groups, _, _) = effective_prompt_catalog(self, cx);
                if let Some(gid) = group_id_for_profile(&groups, &profile) {
                    self.expanded_prompt_groups.insert(gid.to_string());
                    self.active_prompt_group = Some(gid.to_string());
                }
            }
        }
        cx.notify();
    }

    /// 在右侧二级面板中激活指定厂商分组（悬浮或点击一级厂商行时触发）。
    pub fn select_prompt_group(&mut self, group_id: &str, cx: &mut Context<Self>) {
        self.expanded_prompt_groups.insert(group_id.to_string());
        if self.active_prompt_group.as_deref() != Some(group_id) {
            self.active_prompt_group = Some(group_id.to_string());
            cx.notify();
        }
    }

    /// 展开或收起提示词菜单中的多模型厂商分组（不关闭弹出菜单）。
    pub fn toggle_prompt_group(&mut self, group_id: &str, cx: &mut Context<Self>) {
        if !self.expanded_prompt_groups.remove(group_id) {
            self.expanded_prompt_groups.insert(group_id.to_string());
        }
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

    /// 并行刷新工作区列表、Git 状态/分支/Worktree、模型组列表、提示词目录与推理深度能力。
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
        let prompt_catalog = services::prompts::list_prompt_catalog(&host.agent);
        let (auto_profile, auto_fallback) =
            services::prompts::preview_prompt_selection(&host.agent, &PromptSelection::Auto);
        self.prompt_catalog = prompt_catalog;
        self.auto_prompt_preview = auto_fallback.is_none().then_some(auto_profile);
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
}

/// 渲染输入卡顶栏（工作区名字 + 非非 Git 仓库隐藏的分支胶囊与 Worktree 复选框）。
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
    let is_git_repo = st.git_status.as_ref().is_some_and(|g| g.is_repo);
    let branch_label = st
        .git_status
        .as_ref()
        .filter(|g| g.is_repo)
        .and_then(|g| g.branch.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let (turns_empty, worktree_intent) = cx
        .try_global::<AgentStoreHandle>()
        .map(|h| {
            let state = &h.0.read(cx).state;
            (state.turns.is_empty(), state.worktree_intent.clone())
        })
        .unwrap_or((true, None));
    let in_worktree = !current_ws.is_empty()
        && st.worktrees.iter().any(|w| {
            w.isolated && w.path.trim_end_matches('/') == current_ws.trim_end_matches('/')
        });

    let (ent_ws, ent_br) = (pickers.clone(), pickers.clone());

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
                }),
        )
        .when(is_git_repo && (turns_empty || in_worktree), |bar| {
            bar.child(
                div()
                    .id("top-worktree-toggle")
                    .debug_selector(|| "top-worktree-toggle".into())
                    .flex()
                    .items_center()
                    .px(px(4.0))
                    .py(px(1.5))
                    .rounded(px(RADIUS_XS))
                    .text_size(px(t.fs_xs))
                    .text_color(if in_worktree || worktree_intent.is_some() {
                        t.accent
                    } else {
                        t.fg_3
                    })
                    .child(
                        Checkbox::new("top-worktree-checkbox")
                            .checked(in_worktree || worktree_intent.is_some())
                            .disabled(in_worktree)
                            .label(tr("composer.worktree.label", cx))
                            .on_change(move |checked, _, cx| {
                                if in_worktree {
                                    return;
                                }
                                if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                                    h.0.update(cx, |store, cx| {
                                        store.state.worktree_intent = if *checked {
                                            Some(WorktreeIntent::Auto)
                                        } else {
                                            None
                                        };
                                        cx.notify();
                                    });
                                }
                            }),
                    ),
            )
        })
        .into_any_element()
}

/// 计算底部权限胶囊显示文案：仅展示权限档位（询问 / 自动 / 完全访问），绝不替换为「计划」。
pub(crate) fn permission_pill_label(
    permission_mode: &str,
    approval_policy: ApprovalPolicy,
    cx: &App,
) -> String {
    match approval_policy {
        ApprovalPolicy::FullAccess => tr("composer.controls.perm.full", cx),
        ApprovalPolicy::Prompt | ApprovalPolicy::Deny => tr("composer.controls.perm.ask", cx),
        ApprovalPolicy::AutoApprove => tr("composer.controls.perm.auto", cx),
        ApprovalPolicy::Auto if permission_mode == "prompt" => tr("composer.controls.perm.ask", cx),
        ApprovalPolicy::Auto => tr("composer.controls.perm.auto", cx),
    }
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
    let approval_policy = cx
        .try_global::<PreferencesStore>()
        .map(|p| read_approval_policy(p, agent_state.loaded_session_id.as_deref()))
        .unwrap_or(ApprovalPolicy::Auto);
    let perm_label = permission_pill_label(&agent_state.permission_mode, approval_policy, cx);
    let model_label = if st.current_model_spec.is_empty() {
        tr("shell.noModel", cx)
    } else {
        st.current_model_spec
            .split_once('/')
            .map_or(st.current_model_spec.as_str(), |(_, m)| m)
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
                prompt_pill_label(st, cx),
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
        .debug_selector(move || id.to_string())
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
