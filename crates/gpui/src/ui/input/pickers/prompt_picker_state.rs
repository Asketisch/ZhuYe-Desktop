//! Composer 提示词选择器的状态读取、目录聚合、层去重与选中派发逻辑。

use std::collections::HashSet;

use gpui_kit::{App, Entity};
use zhuye_desktop_host::services;
use zhuye_protocol::{PermissionMode, PromptAction, PromptGroup, PromptSelection};

use crate::app::HostRuntime;
use crate::stores::policy::{
    read_prompt_selection, write_last_prompt_selection, write_permission_preference,
    write_prompt_selection,
};
use crate::stores::types::PromptState;
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::ui::input::pickers::ComposerPickersState;
use crate::ui::primitives::tr;

/// 解析当前 Composer 应回显的提示词选择策略（未发送首条消息前优先读 `'new'` 偏好）。
pub(crate) fn current_prompt_selection(
    pickers: &ComposerPickersState,
    cx: &App,
) -> PromptSelection {
    let (sid, state_prompt) = cx
        .try_global::<AgentStoreHandle>()
        .map(|h| {
            let st = h.0.read(cx).state();
            (
                st.loaded_session_id().map(str::to_owned),
                st.prompt().cloned(),
            )
        })
        .unwrap_or((None, None));
    if let Some(prefs) = cx.try_global::<PreferencesStore>()
        && let Some(sel) = read_prompt_selection(prefs, sid.as_deref())
    {
        return sel;
    }
    state_prompt
        .map(|p| p.selection)
        .unwrap_or_else(|| pickers.prompt_catalog.selection.clone())
}

/// 合成有效的提示词目录数据（优先会话实时快照，缺省由 `ComposerPickersState.prompt_catalog` 兜底）。
pub(crate) fn effective_prompt_catalog(
    pickers: &ComposerPickersState,
    cx: &App,
) -> (Vec<PromptGroup>, Vec<String>, Option<String>) {
    let state_prompt = cx
        .try_global::<AgentStoreHandle>()
        .and_then(|h| h.0.read(cx).state().prompt().cloned());
    let groups = state_prompt
        .as_ref()
        .map(|p| p.groups.clone())
        .filter(|g| !g.is_empty())
        .unwrap_or_else(|| pickers.prompt_catalog.groups.clone());
    let available = state_prompt
        .as_ref()
        .map(|p| p.available.clone())
        .filter(|a| !a.is_empty())
        .unwrap_or_else(|| pickers.prompt_catalog.available.clone());
    let fallback = state_prompt
        .and_then(|p| p.fallback_reason)
        .or_else(|| pickers.prompt_catalog.fallback_reason.clone());
    (groups, available, fallback)
}

/// 计算未被两级目录覆盖的自定义用户层（过滤 `default`、家族层与变体 id）。
pub(crate) fn extra_prompt_layers(available: &[String], groups: &[PromptGroup]) -> Vec<String> {
    if groups.is_empty() {
        return available
            .iter()
            .filter(|l| l.as_str() != "default")
            .cloned()
            .collect();
    }
    let mut covered: HashSet<&str> = HashSet::new();
    for g in groups {
        covered.insert(g.family_layer.as_str());
        for v in &g.variants {
            covered.insert(v.id.as_str());
        }
    }
    available
        .iter()
        .filter(|l| l.as_str() != "default" && !covered.contains(l.as_str()))
        .cloned()
        .collect()
}

/// 返回底栏提示词胶囊上展示的当前选择文案（如 `提示词 · 默认` / `提示词 · Opus 4.6`）。
pub(crate) fn prompt_pill_label(pickers: &ComposerPickersState, cx: &App) -> String {
    let prefix = tr("composer.controls.prompt", cx);
    let sel = current_prompt_selection(pickers, cx);
    let (groups, _, _) = effective_prompt_catalog(pickers, cx);
    let suffix = match sel {
        PromptSelection::Default => tr("composer.controls.prompt.defaultTag", cx),
        PromptSelection::Auto => tr("composer.controls.prompt.autoTag", cx),
        PromptSelection::Manual { ref profile } => find_variant_label(&groups, profile)
            .map(|(_, v)| v.to_string())
            .unwrap_or_else(|| profile.clone()),
    };
    format!("{prefix} · {suffix}")
}

pub(crate) fn find_variant_label<'a>(
    groups: &'a [PromptGroup],
    profile: &str,
) -> Option<(&'a str, &'a str)> {
    for g in groups {
        for v in &g.variants {
            if v.id == profile {
                return Some((g.label.as_str(), v.label.as_str()));
            }
        }
    }
    None
}

/// 统一格式化提示词方案的友好展示名（单变体叶项去重，避免 `GLM · GLM`）。
pub(crate) fn format_prompt_profile_label(groups: &[PromptGroup], profile: &str) -> String {
    services::prompts::format_profile_display_label(groups, profile)
}

pub(crate) fn group_id_for_profile<'a>(
    groups: &'a [PromptGroup],
    profile: &str,
) -> Option<&'a str> {
    groups
        .iter()
        .find(|g| g.variants.iter().any(|v| v.id == profile))
        .map(|g| g.id.as_str())
}

/// 保存并应用提示词选择（同步更新偏好、Store 状态与后台宿主机策略）。
pub(crate) fn apply_prompt_pick(
    session_id: Option<&str>,
    selection: PromptSelection,
    ent: &Entity<ComposerPickersState>,
    cx: &mut App,
) {
    let profile_str = match &selection {
        PromptSelection::Default => "default".to_string(),
        PromptSelection::Auto => "auto".to_string(),
        PromptSelection::Manual { profile } => profile.clone(),
    };
    let switch_to_plan = matches!(
        &selection,
        PromptSelection::Manual { profile } if profile == "plan"
    );
    if let Some(prefs) = cx.try_global::<PreferencesStore>() {
        write_prompt_selection(prefs, session_id, selection.clone());
        write_last_prompt_selection(prefs, selection.clone());
        if switch_to_plan {
            write_permission_preference(prefs, session_id, "plan");
        }
    }
    let catalog = ent.read(cx).prompt_catalog.clone();
    let fallback = PromptState {
        available: catalog.available,
        current_spec: catalog.current_spec,
        active_layers: catalog.active_layers,
        selection: selection.clone(),
        profile: profile_str.clone(),
        fallback_reason: None,
        groups: catalog.groups,
    };
    if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
        h.0.update(cx, |store, cx| {
            store.update_prompt_selection(
                selection.clone(),
                profile_str,
                fallback,
                switch_to_plan,
                cx,
            );
        });
    }
    ent.update(cx, |s, cx| {
        s.prompt_catalog.selection = selection.clone();
        s.close(cx);
    });
    if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
        let sel_c = selection;
        cx.spawn(async move |_| {
            let _ = host
                .spawn_agent(|agent| async move {
                    let _ = services::prompts::prompt_command(
                        &agent,
                        PromptAction::Select {
                            selection: Some(sel_c),
                        },
                    )
                    .await;
                    if switch_to_plan {
                        let _ = services::agent::set_permission_mode_typed(
                            &agent,
                            PermissionMode::Plan,
                        )
                        .await;
                    }
                })
                .await;
        })
        .detach();
    }
}
