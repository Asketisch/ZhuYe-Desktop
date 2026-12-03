//! 单模型能力查询服务 —— models.dev 社区目录的只读查询。

use serde::Serialize;

use crate::error::{HostError, HostResult};

/// 单模型能力查询结果，字段全可选（`null` = 未知）。
#[derive(Debug, Clone, Serialize)]
pub struct ModelAbilitiesResult {
    pub context_window: Option<u32>,
    pub max_output_tokens: Option<u32>,
    pub supports_vision: Option<bool>,
    pub supports_reasoning: Option<bool>,
    pub effort_levels: Option<Vec<String>>,
}

/// 查单个模型的能力（窗口 / 输出上限 / 视觉 / 思考），纯目录查询，不发网络请求。
pub fn lookup_model_abilities(model_id: &str) -> HostResult<ModelAbilitiesResult> {
    let id = model_id.trim();
    if id.is_empty() {
        return Err(HostError {
            msg: "model_id is empty".into(),
        });
    }
    let abilities = zhuye_llm::abilities_for(id);
    Ok(ModelAbilitiesResult {
        context_window: abilities.context_window,
        max_output_tokens: abilities.max_output_tokens,
        supports_vision: abilities.supports_vision,
        supports_reasoning: abilities.supports_reasoning,
        effort_levels: abilities.effort_levels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_rejects_empty_id() {
        assert!(lookup_model_abilities("").is_err(), "空 id 必须报错");
    }

    #[test]
    fn lookup_known_model_returns_abilities() {
        zhuye_llm::with_snapshot_catalog(|| {
            let result = lookup_model_abilities("gpt-4o").expect("查询不应失败");
            assert!(
                result.context_window.is_some()
                    || result.max_output_tokens.is_some()
                    || result.supports_vision.is_some(),
                "gpt-4o 至少有一个能力维度来自目录"
            );
        });
    }
}
