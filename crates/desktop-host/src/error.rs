//! 纯 Rust 宿主服务层统一错误类型。
//!
//! 供 `desktop-host`（`zhuye_desktop_host::services`）、纯 Rust GPUI 前端与 Tauri 适配命令层共同使用，
//! 通过 `HostResult<T>` 统一返回可读错误消息，并在启用序列化时透传给兼容适配层。

use serde::Serialize;

/// 包装宿主协调与领域服务错误的统一类型。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HostError {
    /// 人类可读的错误描述。
    pub msg: String,
}

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.msg)
    }
}

impl std::error::Error for HostError {}

impl From<anyhow::Error> for HostError {
    fn from(e: anyhow::Error) -> Self {
        Self { msg: e.to_string() }
    }
}

impl From<String> for HostError {
    fn from(s: String) -> Self {
        Self { msg: s }
    }
}

impl From<&str> for HostError {
    fn from(s: &str) -> Self {
        Self { msg: s.to_string() }
    }
}

impl From<std::io::Error> for HostError {
    fn from(e: std::io::Error) -> Self {
        Self { msg: e.to_string() }
    }
}

impl From<zhuye_config::ConfigError> for HostError {
    fn from(e: zhuye_config::ConfigError) -> Self {
        Self { msg: e.to_string() }
    }
}

impl From<zhuye_task::TaskError> for HostError {
    fn from(e: zhuye_task::TaskError) -> Self {
        Self { msg: e.to_string() }
    }
}

impl From<zhuye_stream::cron::CronParseError> for HostError {
    fn from(e: zhuye_stream::cron::CronParseError) -> Self {
        Self { msg: e.to_string() }
    }
}

impl From<zhuye_agent_def::AgentDefError> for HostError {
    fn from(e: zhuye_agent_def::AgentDefError) -> Self {
        Self { msg: e.to_string() }
    }
}

impl From<crate::domain::discussion::DiscussionError> for HostError {
    fn from(e: crate::domain::discussion::DiscussionError) -> Self {
        Self { msg: e.to_string() }
    }
}

impl From<crate::domain::kms::KmsError> for HostError {
    fn from(e: crate::domain::kms::KmsError) -> Self {
        Self { msg: e.to_string() }
    }
}

impl From<crate::domain::media::MediaError> for HostError {
    fn from(e: crate::domain::media::MediaError) -> Self {
        Self { msg: e.to_string() }
    }
}

impl From<crate::domain::pipeline::PipelineRunError> for HostError {
    fn from(e: crate::domain::pipeline::PipelineRunError) -> Self {
        Self { msg: e.to_string() }
    }
}

impl From<zhuye_task::SquadError> for HostError {
    fn from(e: zhuye_task::SquadError) -> Self {
        Self { msg: e.to_string() }
    }
}

impl From<crate::domain::traces::TraceError> for HostError {
    fn from(e: crate::domain::traces::TraceError) -> Self {
        Self { msg: e.to_string() }
    }
}

/// 宿主服务层统一结果类型。
pub type HostResult<T> = Result<T, HostError>;
