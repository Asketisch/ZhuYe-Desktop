//! 纯 Rust 前端状态机核心领域类型（对齐 `src/stores/agent/types/`）。

use serde::{Deserialize, Serialize};
use zhuye_protocol::event_msg::{
    ContextCompactedStrategy, GuardStatsEvent, McpElicitationKind, ThinkingDeltaKind,
    TriedCredential, TurnStatus,
};
use zhuye_protocol::item::FileRange;
use zhuye_protocol::{Question, ReasoningEffortMirror, RiskLevel};

pub use crate::stores::aux_types::*;

/// 取当前 UNIX epoch 毫秒时间戳（跨平台安全兜底）。
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// 工作模式（前端允许编辑的 3 档 + 兼容弃用档字符串）。
pub type UiPermissionMode = String;

/// 发送后用户附件元数据（用于在气泡上方渲染文件/图片/技能胶囊）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UserAttachmentMeta {
    File {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        range: Option<FileRange>,
    },
    Image {
        /// Base64 data URL（如 `data:image/png;base64,...`），供轻量缩略图缓存复用。
        src: String,
        mime: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<String>,
    },
    Skill {
        name: String,
    },
}

/// 会话级隔离 worktree 意图（新建会话第一条消息前设置）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorktreeIntent {
    Auto,
    Branch(String),
}

/// 工具调用生命周期状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolCallStatus {
    Running,
    Done,
    Error,
}

/// 单回合内的可视化时间线条目。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TurnItem {
    UserText {
        text: String,
    },
    UserAttachments {
        attachments: Vec<UserAttachmentMeta>,
    },
    Thinking {
        text: String,
        variant: ThinkingDeltaKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        started_at: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ended_at: Option<u64>,
    },
    AssistantText {
        text: String,
        streaming: bool,
    },
    ToolCall {
        tool_name: String,
        args_summary: String,
        call_id: String,
        status: ToolCallStatus,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        child_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        args_stream: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output_stream: Option<String>,
    },
    ToolOutput {
        call_id: String,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        diff: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        is_error: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        child_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        elapsed_ms: Option<u64>,
    },
    CompactionBanner {
        strategy: ContextCompactedStrategy,
        removed_messages: usize,
        before_tokens: u32,
        after_tokens: u32,
    },
    SystemNote {
        text: String,
    },
    SubagentMessage {
        child_id: String,
        role: String,
        text: String,
    },
    SubagentTool {
        child_id: String,
        role: String,
        tool_name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        call_id: Option<String>,
        done: bool,
        is_error: bool,
    },
    PlanDraft {
        draft_id: String,
        markdown: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
    },
    Error {
        code: String,
        message: String,
    },
}

/// 回合执行状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnRunStatus {
    Streaming,
    Done,
    Aborted,
}

/// 单轮会话 Turn 记录（前台对话流主骨架）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rollout_id: Option<String>,
    pub items: Vec<TurnItem>,
    pub status: TurnRunStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<TokenSnapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub complete_status: Option<TurnStatus>,
}

/// 单次或回合累计 token 快照。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct TokenSnapshot {
    pub input: u32,
    pub output: u32,
    pub cached: u32,
    pub cache_write: u32,
    pub total: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
}

/// 按模型归并的会话级用量桶。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ModelTokenBucket {
    pub input: u64,
    pub output: u64,
    pub cached: u64,
    pub cache_write: u64,
    pub total: u64,
    pub cost_usd: f64,
    pub calls: u32,
}

/// 前端累计 token 状态投影。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct TokenState {
    pub turn: TokenSnapshot,
    pub session_total: u64,
    pub session_cost: f64,
    pub last_call_input: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_credential: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_model: Option<String>,
    pub by_model: std::collections::BTreeMap<String, ModelTokenBucket>,
}

/// 单次上下文压缩历史明细。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactionRecord {
    pub strategy: ContextCompactedStrategy,
    pub removed_messages: usize,
    pub before_tokens: u32,
    pub after_tokens: u32,
    pub at: u64,
}

/// 会话级上下文压缩聚合统计。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CompactionStats {
    pub count: usize,
    pub removed_messages: usize,
    pub tokens_saved: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<String>,
    pub records: Vec<CompactionRecord>,
}

/// 工具或 hook 审批请求挂起条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingApproval {
    pub id: String,
    pub kind: PendingApprovalKind,
    pub title: String,
    pub preview: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<serde_json::Value>,
    pub risk: RiskLevel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PendingApprovalKind {
    Tool,
    Hook,
}

/// 结构化多选题挂起条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingQuestion {
    pub id: String,
    pub questions: Vec<Question>,
}

/// 自由文本询问挂起条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingAskUser {
    pub id: String,
    pub prompt: String,
    pub secret: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
}

/// 计划模式进入请求或终稿审批条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingPlan {
    pub id: String,
    pub kind: PendingPlanKind,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PendingPlanKind {
    Request,
    Ready,
}

/// MCP 表单或 URL 授权交互挂起条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingElicitation {
    pub id: String,
    pub server: String,
    pub message: String,
    pub kind: McpElicitationKind,
}

/// 会话信息镜像（源自 `SessionConfigured`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionConfigMirror {
    pub session_id: String,
    pub model: String,
    pub provider: String,
    pub effort: Option<ReasoningEffortMirror>,
}

/// 全局/当前会话完整状态模型（`AgentState`）。
#[derive(Debug, Clone, Default)]
pub struct AgentState {
    pub turns: Vec<Turn>,
    pub session: Option<SessionConfigMirror>,
    pub permission_mode: String,
    pub pending_approvals: Vec<PendingApproval>,
    pub pending_questions: Vec<PendingQuestion>,
    pub pending_ask_user: Vec<PendingAskUser>,
    pub pending_elicitations: Vec<PendingElicitation>,
    pub pending_plan: Option<PendingPlan>,
    pub plan: Option<PlanDocState>,
    pub plan_draft: Option<PlanDraftState>,
    pub mcp_servers: Vec<McpServerEntry>,
    pub lsp_servers: Vec<LspServerEntry>,
    pub last_error: Option<String>,
    pub loaded_session_id: Option<String>,
    pub worktree_intent: Option<WorktreeIntent>,
    pub tokens: Option<TokenState>,
    pub context_window_size: Option<u32>,
    pub context_composition: Option<ContextCompositionState>,
    pub queued_messages: Vec<QueuedMessage>,
    pub collab_sessions: Vec<CollabSession>,
    pub mcp_invocations: Vec<McpInvocationEntry>,
    pub last_routing: Option<RoutingSnapshot>,
    pub config_reloaded_at: Option<u64>,
    pub plan_failover: Option<PlanFailoverBanner>,
    pub compactions: CompactionStats,
    pub toasts: Vec<Toast>,
    pub goal_active: bool,
    pub subagents: SubagentsState,
    pub plan_steps: Vec<PlanStepState>,
    pub todos: Vec<TodoItemState>,
    pub loaded_plugins: Vec<LoadedPluginInfo>,
    pub prompt: Option<PromptState>,
    pub guard_stats: Option<GuardStatsEvent>,
    pub last_stream_error: Option<Vec<TriedCredential>>,
}

impl AgentState {
    /// 构造默认初始状态（权限模式默认 `"auto"`）。
    pub fn new() -> Self {
        Self {
            permission_mode: "auto".to_string(),
            ..Self::default()
        }
    }
}

/// Agent 工作待办清单项（源自 `TodoWrite` 工具输出 `metadata.todos`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoItemState {
    pub content: String,
    pub status: TodoItemStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_form: Option<String>,
}

/// 待办项执行状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TodoItemStatus {
    #[default]
    Pending,
    InProgress,
    Completed,
}
