//! 各提供商浏览器授权协议流程分发与内部共享结构。

pub mod copilot;
pub mod cursor;
pub mod mimo;
mod mimo_session;
pub mod minimax;
pub mod openai_oauth;
pub mod openrouter;
pub mod stepfun;
pub mod zhipu;
mod zhipu_api;

use crate::services::auth::commit::AuthorizedCredentialWrite;

/// 流程探测产出的单个可导入账号方案（内部持有待提交凭据，对 UI 仅投影脱敏摘要）。
#[derive(Debug, Clone)]
pub struct CandidateCredential {
    pub candidate_id: String,
    pub label: String,
    pub plan_name: String,
    pub base_url: String,
    pub is_coding_plan: bool,
    pub is_team_plan: bool,
    pub selected_by_default: bool,
    pub write: AuthorizedCredentialWrite,
}
