//! 提示词列表与切换事件归约器（含右下角 Toast 匹配方案文案构造）。

use zhuye_desktop_host::services::prompts::resolve_profile_display_label;
use zhuye_protocol::event_msg::{PromptListEvent, PromptSwitchedEvent};
use zhuye_protocol::{PromptGroup, PromptSelection};

use super::{PendingToast, ReduceEffects};
use crate::stores::types::{AgentState, PromptState, ToastKind};

pub(super) fn apply_prompt_list(state: &mut AgentState, ev: &PromptListEvent) {
    state.prompt = Some(PromptState {
        available: ev.available.clone(),
        current_spec: ev.current_spec.clone(),
        active_layers: ev.active_layers.clone(),
        selection: ev.selection.clone(),
        profile: ev.profile.clone(),
        fallback_reason: ev.fallback_reason.clone(),
        groups: ev.groups.clone(),
    });
}

pub(super) fn apply_prompt_switched(
    state: &mut AgentState,
    ev: &PromptSwitchedEvent,
    effects: &mut ReduceEffects,
) {
    let toast_needed = should_toast_prompt_switched(state.prompt.as_ref(), ev);
    let next = match state.prompt.take() {
        Some(mut prev) => {
            prev.active_layers = ev.active_layers.clone();
            prev.selection = ev.selection.clone();
            prev.profile = ev.profile.clone();
            prev.fallback_reason = ev.fallback_reason.clone();
            prev
        }
        None => PromptState {
            available: Vec::new(),
            current_spec: String::new(),
            active_layers: ev.active_layers.clone(),
            selection: ev.selection.clone(),
            profile: ev.profile.clone(),
            fallback_reason: ev.fallback_reason.clone(),
            groups: Vec::new(),
        },
    };
    let toast = toast_needed.then(|| build_prompt_switched_toast(&next.groups, ev));
    state.prompt = Some(next);
    if let Some(item) = toast {
        effects.toasts.push(item);
    }
}

/// 比较 `prompt_switched` 前后实际生效结果是否真的变化（避免切会话或重复事件误弹 toast）。
pub(super) fn should_toast_prompt_switched(
    prev: Option<&PromptState>,
    ev: &PromptSwitchedEvent,
) -> bool {
    let Some(prev) = prev else {
        return true;
    };
    prev.active_layers != ev.active_layers
        || prev.selection != ev.selection
        || prev.profile != ev.profile
        || prev.fallback_reason != ev.fallback_reason
}

/// 按提示词选择模式与实际命中方案构造右下角 Toast 提示内容。
fn build_prompt_switched_toast(groups: &[PromptGroup], ev: &PromptSwitchedEvent) -> PendingToast {
    let label = resolve_profile_display_label(groups, &ev.profile);
    match &ev.selection {
        PromptSelection::Auto => {
            if ev.fallback_reason.is_some() {
                PendingToast::key(ToastKind::Warn, "toast.promptAutoFallback", vec![])
            } else if ev.action == "auto_model_switch" {
                PendingToast::key(
                    ToastKind::Info,
                    "toast.promptAutoModelSwitched",
                    vec![("label", label)],
                )
            } else {
                PendingToast::key(
                    ToastKind::Info,
                    "toast.promptAutoMatched",
                    vec![("label", label)],
                )
            }
        }
        PromptSelection::Manual { .. } => {
            if ev.fallback_reason.is_some() {
                PendingToast::key(ToastKind::Warn, "toast.promptAutoFallback", vec![])
            } else {
                PendingToast::key(
                    ToastKind::Info,
                    "toast.promptSelected",
                    vec![("label", label)],
                )
            }
        }
        PromptSelection::Default => {
            PendingToast::key(ToastKind::Info, "toast.promptSelectedDefault", vec![])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zhuye_protocol::{Event, EventMsg};

    use crate::stores::reducer::reduce_event;

    #[test]
    fn prompt_switched_emits_matched_profile_label_in_toast_for_auto_and_model_switch() {
        let mut state = AgentState::default();

        // 1. 选择智能提示词并命中 glm：右下角 Toast 展示具体方案名 GLM（不重复 GLM · GLM）。
        let ev1 = Event::new(
            "p-1",
            EventMsg::PromptSwitched(PromptSwitchedEvent {
                action: "select".into(),
                active_layers: vec![],
                selection: PromptSelection::Auto,
                profile: "glm".into(),
                fallback_reason: None,
            }),
        );
        let eff1 = reduce_event(&mut state, &ev1);
        assert_eq!(eff1.toasts.len(), 1);
        assert_eq!(eff1.toasts[0].kind, ToastKind::Info);
        assert_eq!(eff1.toasts[0].i18n_key, Some("toast.promptAutoMatched"));
        assert_eq!(eff1.toasts[0].vars, vec![("label", "GLM".to_string())]);

        // 2. 相同结果再次下发：不重复弹 Toast。
        let eff_dup = reduce_event(&mut state, &ev1);
        assert!(eff_dup.toasts.is_empty());

        // 3. 切换模型触发智能提示词自动切换为 qwen3.8-max：展示厂商 · 变体名。
        let ev2 = Event::new(
            "p-2",
            EventMsg::PromptSwitched(PromptSwitchedEvent {
                action: "auto_model_switch".into(),
                active_layers: vec![],
                selection: PromptSelection::Auto,
                profile: "qwen3.8-max".into(),
                fallback_reason: None,
            }),
        );
        let eff2 = reduce_event(&mut state, &ev2);
        assert_eq!(eff2.toasts.len(), 1);
        assert_eq!(
            eff2.toasts[0].i18n_key,
            Some("toast.promptAutoModelSwitched")
        );
        assert_eq!(
            eff2.toasts[0].vars,
            vec![("label", "Qwen · Qwen3.8-Max".to_string())]
        );

        // 4. 切换模型未命中任何专属方案：展示回落默认提示词告警。
        let ev3 = Event::new(
            "p-3",
            EventMsg::PromptSwitched(PromptSwitchedEvent {
                action: "auto_model_switch".into(),
                active_layers: vec![],
                selection: PromptSelection::Auto,
                profile: "default".into(),
                fallback_reason: Some("模型 mystery/x 暂无匹配的提示词方案".into()),
            }),
        );
        let eff3 = reduce_event(&mut state, &ev3);
        assert_eq!(eff3.toasts.len(), 1);
        assert_eq!(eff3.toasts[0].kind, ToastKind::Warn);
        assert_eq!(eff3.toasts[0].i18n_key, Some("toast.promptAutoFallback"));

        // 5. 手动切换至默认层：展示跟随默认提示。
        let ev4 = Event::new(
            "p-4",
            EventMsg::PromptSwitched(PromptSwitchedEvent {
                action: "select".into(),
                active_layers: vec![],
                selection: PromptSelection::Default,
                profile: "default".into(),
                fallback_reason: None,
            }),
        );
        let eff4 = reduce_event(&mut state, &ev4);
        assert_eq!(eff4.toasts.len(), 1);
        assert_eq!(eff4.toasts[0].i18n_key, Some("toast.promptSelectedDefault"));
    }
}
