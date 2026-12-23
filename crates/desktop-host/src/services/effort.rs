//! 推理强度（effort）服务 —— `Op::SetEffort` 桥接、当前档位回读与模型能力快照。

use serde::Serialize;

use zhuye_protocol::{Op, ReasoningEffortMirror};

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

/// 思考强度能力快照 —— 「当前模型能选哪些档」「用户选的档实际生效为什么」。
///
/// 能力来源：静态能力表（上游 `reasoning_effort` 模块）；
/// 用户偏好始终保留，切换模型后按新模型能力自动重算。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EffortCapability {
    /// 当前模型 spec（`<模型组id>/<model>`）；未配置模型时为空串。
    pub model: String,
    /// 已知支持的档位；`known = false` 时为空数组（能力未知）。
    pub supported: Vec<String>,
    /// 能力是否已知。`false` = 未知（不等于不支持）。
    pub known: bool,
    /// 用户选择的档位（会话槽位里的原始偏好）。
    pub requested: String,
    /// 按当前模型算出的生效档位；`None` = 完全不发思考参数。
    pub effective: Option<String>,
    /// 生效档位与用户选择不一致（被模型能力钳制过）。
    pub adjusted: bool,
}

/// 设置 reasoning effort（通过字符串档位名称）。
pub async fn set_effort(agent: &MinimalAgent, level: &str) -> HostResult<String> {
    let effort = parse_effort(level)?;
    set_effort_typed(agent, effort).await
}

/// 设置 reasoning effort（强类型直连版）：先同步写入固定槽与存活线程，再投递 `Op::SetEffort` 失效前缀缓存。
pub async fn set_effort_typed(
    agent: &MinimalAgent,
    effort: ReasoningEffortMirror,
) -> HostResult<String> {
    agent.set_pinned_effort(agent.bound_session_id(), effort);
    if agent.current_thread().is_none() {
        return Ok(String::new());
    }
    agent
        .submit_op(Op::SetEffort { effort })
        .await
        .map_err(HostError::from)
}

/// 读回当前 reasoning effort（优先存活 `AgentConfig::current_effort`，否则回退每会话/未建绑固定槽，再默认 `"low"`）。
pub fn get_effort(agent: &MinimalAgent) -> String {
    let effort = agent
        .current_thread()
        .map(|thread| thread.config().current_effort())
        .or_else(|| agent.effective_pinned_effort(agent.bound_session_id()))
        .unwrap_or(ReasoningEffortMirror::Low);
    effort_name(effort).to_string()
}

/// 读取当前会话的思考强度能力快照。
pub fn effort_capability(agent: &MinimalAgent) -> EffortCapability {
    let model = agent.read_cfg(|cfg| cfg.resolved_model_spec().unwrap_or_default());

    let requested = agent
        .current_thread()
        .map(|thread| thread.config().current_effort())
        .or_else(|| agent.effective_pinned_effort(agent.bound_session_id()))
        .unwrap_or(ReasoningEffortMirror::Low);
    let desired = zhuye_llm::ReasoningEffort::from(requested);

    let supported: Vec<String> = zhuye_llm::reasoning_effort::effort_menu_for_model(&model)
        .iter()
        .map(|level| zhuye_llm::reasoning_effort::effort_wire_str(*level).to_string())
        .collect();
    let effective = zhuye_llm::reasoning_effort::clamp_effort_for_model(desired, &model);

    EffortCapability {
        supported,
        known: true,
        requested: effort_name(requested).to_string(),
        effective: Some(zhuye_llm::reasoning_effort::effort_wire_str(effective).to_string()),
        adjusted: effective != desired,
        model,
    }
}

/// `"low"|"medium"|"high"|"xhigh"|"max"|"ultra"` → `ReasoningEffortMirror`。
pub fn parse_effort(s: &str) -> HostResult<ReasoningEffortMirror> {
    Ok(match s.to_ascii_lowercase().as_str() {
        "low" => ReasoningEffortMirror::Low,
        "medium" => ReasoningEffortMirror::Medium,
        "high" => ReasoningEffortMirror::High,
        "xhigh" => ReasoningEffortMirror::XHigh,
        "max" => ReasoningEffortMirror::Max,
        "ultra" => ReasoningEffortMirror::Ultra,
        other => {
            return Err(HostError {
                msg: format!("invalid effort '{other}'; expected low|medium|high|xhigh|max|ultra"),
            });
        }
    })
}

/// 协议档位 → wire 字符串。
pub fn effort_name(effort: ReasoningEffortMirror) -> &'static str {
    match effort {
        ReasoningEffortMirror::Low => "low",
        ReasoningEffortMirror::Medium => "medium",
        ReasoningEffortMirror::High => "high",
        ReasoningEffortMirror::XHigh => "xhigh",
        ReasoningEffortMirror::Max => "max",
        ReasoningEffortMirror::Ultra => "ultra",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_effort_round_trip() {
        assert_eq!(parse_effort("low").unwrap(), ReasoningEffortMirror::Low);
        assert_eq!(
            parse_effort("Medium").unwrap(),
            ReasoningEffortMirror::Medium
        );
        assert_eq!(parse_effort("HIGH").unwrap(), ReasoningEffortMirror::High);
        assert_eq!(parse_effort("xhigh").unwrap(), ReasoningEffortMirror::XHigh);
        assert_eq!(parse_effort("XHIGH").unwrap(), ReasoningEffortMirror::XHigh);
        assert_eq!(parse_effort("max").unwrap(), ReasoningEffortMirror::Max);
        assert_eq!(parse_effort("ULTRA").unwrap(), ReasoningEffortMirror::Ultra);
        assert!(parse_effort("nope").is_err());
    }

    #[tokio::test]
    async fn set_effort_typed_updates_pinned_slot_without_thread() {
        let agent = MinimalAgent::new_empty_isolated();
        assert_eq!(get_effort(&agent), "low");
        set_effort_typed(&agent, ReasoningEffortMirror::High)
            .await
            .expect("pre-install set_effort_typed succeeds");
        assert_eq!(get_effort(&agent), "high");
        assert_eq!(effort_capability(&agent).requested, "high");
    }
}
