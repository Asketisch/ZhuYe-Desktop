//! Composer 顶部上下文条与底栏选择器胶囊行状态实体。

pub mod context_pill;
pub mod full_access_dialog;
pub mod picker_popups;
pub mod prompt_picker_popup;
pub mod prompt_picker_state;
pub(super) mod workspace_picker;

use std::collections::BTreeSet;

use gpui_kit::{
    Anchor, AnyElement, App, Context, IntoElement, ParentElement as _, Styled, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::effort::EffortCapability;
use zhuye_desktop_host::services::git::{BranchInfo, GitStatus, WorktreeInfo};
use zhuye_desktop_host::services::plugins::PluginCommandInfo;
use zhuye_desktop_host::services::prompts::PromptCatalogSnapshot;
use zhuye_desktop_host::services::workspaces::WorkspaceInfo;
use zhuye_protocol::{ApprovalPolicy, PromptSelection};

use crate::app::HostRuntime;
use crate::stores::policy::read_approval_policy;
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::theme::tokens::ZhuyeTheme;
use crate::ui::input::context_pill::render_context_remaining_pill;
use crate::ui::input::picker_popups::render_footer_picker;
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
    pub current_credential: Option<String>,
    pub prompt_catalog: PromptCatalogSnapshot,
    pub plugin_cmds: Vec<PluginCommandInfo>,
    pub auto_prompt_preview: Option<String>,
    pub auto_prompt_fallback: Option<String>,
    pub expanded_prompt_groups: BTreeSet<String>,
    pub active_prompt_group: Option<String>,
    last_workspace_rev: u64,
    last_model_config_rev: u64,
}

impl ComposerPickersState {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let nav = crate::ui::nav::NavController::entity(cx);
        let (initial_ws_rev, initial_model_rev) = {
            let st = nav.read(cx);
            (st.workspace_rev, st.model_config_rev)
        };
        let mut this = Self {
            active_picker: None,
            workspaces: Vec::new(),
            git_status: None,
            branches: Vec::new(),
            worktrees: Vec::new(),
            effort: None,
            model_targets: Vec::new(),
            current_model_spec: String::new(),
            current_credential: None,
            prompt_catalog: PromptCatalogSnapshot::default(),
            plugin_cmds: Vec::new(),
            auto_prompt_preview: None,
            auto_prompt_fallback: None,
            expanded_prompt_groups: BTreeSet::new(),
            active_prompt_group: None,
            last_workspace_rev: initial_ws_rev,
            last_model_config_rev: initial_model_rev,
        };
        cx.observe(&nav, |this, nav, cx| {
            let (ws_rev, model_rev) = {
                let st = nav.read(cx);
                (st.workspace_rev, st.model_config_rev)
            };
            if ws_rev != this.last_workspace_rev {
                this.last_workspace_rev = ws_rev;
                this.last_model_config_rev = model_rev;
                this.refresh_all(cx);
            } else if model_rev != this.last_model_config_rev {
                this.last_model_config_rev = model_rev;
                this.refresh_model_and_prompt_sync(cx);
                cx.notify();
            }
        })
        .detach();
        this.refresh_all(cx);
        this.sync_persisted_home_prompt_selection(cx);
        this
    }

    /// 启动期若持久化偏好已选定新会话提示词策略（如智能模式），等待占位线程就绪后静默同步到宿主。
    fn sync_persisted_home_prompt_selection(&self, cx: &mut Context<Self>) {
        let saved = cx
            .try_global::<PreferencesStore>()
            .and_then(|prefs| crate::stores::policy::read_prompt_selection(prefs, None));
        let Some(sel) = saved else {
            return;
        };
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        if !host.agent.model_registry_ready() && !host.agent.is_install_started() {
            return;
        }
        cx.spawn(async move |weak, cx| {
            let synced = host
                .spawn_agent(|agent| async move {
                    agent
                        .wait_until_installed(std::time::Duration::from_secs(25))
                        .await;
                    services::prompts::sync_unbound_prompt_selection(&agent, &sel)
                })
                .await
                .unwrap_or(false);
            if synced {
                let _ = weak.update(cx, |this, cx| {
                    this.refresh_model_and_prompt_sync(cx);
                    cx.notify();
                });
            }
        })
        .detach();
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

    /// 仅同步刷新模型目录、推理深度与提示词配置（模型切换/设置保存时调用，不重扫工作区与 Git）。
    pub fn refresh_model_and_prompt_sync(&mut self, cx: &App) {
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
        self.auto_prompt_fallback = auto_fallback;
        let active_sel = current_prompt_selection(self, cx);
        if active_sel == PromptSelection::Auto
            && self.prompt_catalog.selection != PromptSelection::Auto
            && host.agent.model_registry_ready()
        {
            // 补偿路径：前端已处于智能模式但宿主机线程尚未同步（如冷启动竞态），补派一次选择以校验并通知。
            let agent = host.agent.clone();
            host.agent.spawn_task(async move {
                let _ = services::prompts::prompt_command(
                    &agent,
                    zhuye_protocol::PromptAction::Select {
                        selection: Some(PromptSelection::Auto),
                    },
                )
                .await;
            });
        }
        let (cfg, catalog) = services::config::load_config_and_catalog(&host.agent);
        let targets = services::models::collect_chat_model_targets(&cfg, &catalog)
            .into_iter()
            .map(|entry| {
                let display = match (entry.model.is_empty(), entry.credential_label.as_deref()) {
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
            .collect();
        self.current_model_spec = cur_spec;
        self.current_credential = cfg.active.credential.clone();
        self.effort = Some(effort);
        self.model_targets = targets;
    }

    /// 并行刷新工作区列表、Git 状态/分支/Worktree、模型组列表、提示词目录与推理深度能力。
    pub fn refresh_all(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.refresh_model_and_prompt_sync(cx);

        let is_remote = host.agent.is_foreground_remote();
        let has_ws = host.agent.active_workspace().is_some() || is_remote;
        cx.spawn(async move |weak, cx| {
            let agent = host.agent.clone();
            let (ws, st, br, wt, cmds) = host
                .spawn(async move {
                    let cmds = services::plugins::list_plugin_commands(&agent).await;
                    let ws = services::workspaces::list_workspaces(&agent).unwrap_or_default();
                    if !has_ws {
                        return (ws, None, Vec::new(), Vec::new(), cmds);
                    }
                    if is_remote {
                        let (st_r, br_r, wt_r) = tokio::join!(
                            services::git::git_status_async(&agent),
                            services::git::git_branches_async(&agent),
                            services::git::list_worktrees_async(&agent),
                        );
                        return (
                            ws,
                            st_r.ok(),
                            br_r.unwrap_or_default(),
                            wt_r.unwrap_or_default(),
                            cmds,
                        );
                    }
                    let st = services::git::git_status(&agent).ok();
                    let br = services::git::git_branches(&agent).unwrap_or_default();
                    let wt = services::git::list_worktrees(&agent).unwrap_or_default();
                    (ws, st, br, wt, cmds)
                })
                .await
                .unwrap_or_default();
            let _ = weak.update(cx, |this, cx| {
                this.workspaces = ws;
                this.git_status = st;
                this.branches = br;
                this.worktrees = wt;
                this.plugin_cmds = cmds;
                cx.notify();
            });
        })
        .detach();
    }

    /// 异步刷新当前挂载的插件与用户自定义斜杠命令清单。
    pub fn refresh_plugin_commands(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let cmds = host
                .spawn_agent(|agent| async move {
                    services::plugins::list_plugin_commands(&agent).await
                })
                .await
                .unwrap_or_default();
            let _ = weak.update(cx, |this, cx| {
                if this.plugin_cmds != cmds {
                    this.plugin_cmds = cmds;
                    cx.notify();
                }
            });
        })
        .detach();
    }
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
    let (agent_state, turns_empty) = cx
        .try_global::<AgentStoreHandle>()
        .map(|h| {
            let st = h.0.read(cx).state();
            (st.clone_chrome(false), st.turns().is_empty())
        })
        .unwrap_or_else(|| (crate::stores::types::AgentState::default(), true));
    let approval_policy = cx
        .try_global::<PreferencesStore>()
        .map(|p| read_approval_policy(p, agent_state.loaded_session_id()))
        .unwrap_or(ApprovalPolicy::Auto);
    let perm_label = permission_pill_label(agent_state.permission_mode(), approval_policy, cx);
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
        .min_w(px(0.0))
        .flex()
        .flex_nowrap()
        .items_center()
        .gap(px(4.0))
        .flex_shrink_0()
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

    let ctx_rem = render_context_remaining_pill(&agent_state, &st.current_model_spec, t, cx);
    let right = div()
        .min_w(px(0.0))
        .flex_shrink(1.0)
        .flex()
        .flex_nowrap()
        .items_center()
        .gap(px(4.0))
        .when_some(ctx_rem, |row, el| row.child(el))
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
