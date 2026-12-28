//! 会话附属镜像结构体与消息队列/Toast 类型（自 `types.rs` 拆出守 ≤500 行预算）。

use serde::{Deserialize, Serialize};
use zhuye_protocol::event_msg::{
    CompositionCategory, McpTransportMirror, PlanStepStatus, RoutingEventKind,
};
use zhuye_protocol::{PromptGroup, PromptSelection, UserInputItem};

/// 多 Agent 协作讨论实时状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollabSession {
    pub id: String,
    pub mode: String,
    pub participants: Vec<String>,
    pub messages: Vec<CollabMessageEntry>,
    pub status: CollabSessionStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rounds: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CollabSessionStatus {
    Running,
    Finished,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollabMessageEntry {
    pub from: String,
    pub kind: String,
    pub content: String,
    pub round: u32,
}

/// MCP server 运行状态镜像。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerEntry {
    pub name: String,
    pub status: ServerRuntimeStatus,
    pub tool_count: usize,
    pub tool_names: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<McpTransportMirror>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// LSP server 运行状态镜像。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LspServerEntry {
    pub name: String,
    pub status: ServerRuntimeStatus,
    pub methods: Vec<String>,
    pub language_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServerRuntimeStatus {
    Ready,
    Failed,
}

/// 单条 MCP 工具调用记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpInvocationEntry {
    pub server: String,
    pub tool: String,
    pub call_id: String,
    pub at: u64,
}

/// 模型组路由事件镜像。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutingSnapshot {
    pub kind: RoutingEventKind,
    pub role: String,
    pub from_credential: Option<String>,
    pub to_credential: Option<String>,
    pub reason: String,
    pub cooldown_until_ms: Option<u64>,
    pub at: u64,
}

/// 提示词预设快照。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptState {
    pub available: Vec<String>,
    pub current_spec: String,
    pub active_layers: Vec<String>,
    pub selection: PromptSelection,
    pub profile: String,
    pub fallback_reason: Option<String>,
    pub groups: Vec<PromptGroup>,
}

/// Plan 终稿状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanDocState {
    pub plan_id: String,
    pub markdown: String,
    pub path: Option<String>,
    pub status: PlanDocStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanDocStatus {
    Ready,
    Approved,
    Rejected,
}

/// Plan 实时草稿状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanDraftState {
    pub draft_id: String,
    pub markdown: String,
    pub path: Option<String>,
    pub updated_at: u64,
}

/// Plan 执行清单项。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanStepState {
    pub plan_id: String,
    pub index: usize,
    pub title: String,
    pub status: PlanStepStatus,
}

/// 子代理进度流条目（仅归属子代理专属面板，不写入主 Agent `turns`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubagentFeedEntry {
    pub child_id: String,
    pub role: String,
    pub text: String,
    pub at: u64,
    #[serde(default)]
    pub kind: Option<zhuye_protocol::event_msg::SubagentProgressKind>,
    #[serde(default)]
    pub call_id: Option<String>,
    #[serde(default)]
    pub done: bool,
    #[serde(default)]
    pub is_error: bool,
}

/// 子代理状态总览。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SubagentsState {
    pub feed: Vec<SubagentFeedEntry>,
    pub last_status: Option<Vec<zhuye_protocol::event_msg::SubagentStatusSnapshot>>,
    /// 单调递增进度序号，供已打开的子代理专属视图检测运行中更新并防抖重放。
    #[serde(skip)]
    pub progress_seq: u64,
}

/// 已加载插件信息镜像。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoadedPluginInfo {
    pub plugin: String,
    pub scope: String,
    pub version: String,
    pub skill_count: usize,
    pub command_count: usize,
}

/// 上下文组成快照镜像。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextCompositionState {
    pub categories: Vec<CompositionCategory>,
    pub updated_at: u64,
}

/// 发送队列项（按 `session_id` 隔离）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueuedMessage {
    pub id: String,
    pub preview: String,
    pub items: Vec<UserInputItem>,
    pub enqueued_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
}

/// Toast 消息等级。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToastKind {
    Info,
    Success,
    Warn,
    Error,
}

/// 轻提示 Toast 条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Toast {
    pub id: String,
    pub kind: ToastKind,
    pub message: String,
    pub created_at: u64,
}

/// Plan 切换通知横幅状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanFailoverBanner {
    pub from: String,
    pub to: String,
    pub reason: String,
    pub at: u64,
    #[serde(default)]
    pub temporary: bool,
}

/// 会话流内问题选项卡的生命周期状态（供实时渲染与历史重放共用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionCardStatus {
    Pending,
    Answered,
    Skipped,
    TimedOut,
    Cancelled,
}

/// 后台命令/进程任务状态镜像（源自 `EventMsg::BackgroundTaskUpdated`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackgroundTaskMirror {
    pub task_id: String,
    pub kind: String,
    pub command: String,
    pub status: zhuye_protocol::BackgroundTaskStatusMirror,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    pub elapsed_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_preview: Option<String>,
    #[serde(default)]
    pub auto_wake: bool,
}

/// 判断后台任务是否仍处于待启动或运行中的活跃状态。
pub fn is_background_task_active(status: zhuye_protocol::BackgroundTaskStatusMirror) -> bool {
    matches!(
        status,
        zhuye_protocol::BackgroundTaskStatusMirror::Pending
            | zhuye_protocol::BackgroundTaskStatusMirror::Running
    )
}
