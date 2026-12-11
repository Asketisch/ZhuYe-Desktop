//! 外部 Agent 会话导入中间表示（IR）与结果 DTO。

use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use zhuye_protocol::{ThreadId, TurnId};

/// 支持发现与导入的外部会话来源类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportSourceKind {
    /// 自动扫描或自动嗅探格式。
    Auto,
    /// `claude_code` 本地对话历史（`$HOME/.claude/projects/*/*.jsonl`）。
    ClaudeCode,
    /// `"codex"` 本地会话历史（`$HOME/.codex/sessions/**/*.jsonl`）。
    Codex,
    /// 烛夜原生导出 / 备选 Rollout JSONL。
    ZhuyeJsonl,
}

impl ImportSourceKind {
    /// 返回稳定的配置与日志标识符。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::ClaudeCode => "claude_code",
            Self::Codex => "codex",
            Self::ZhuyeJsonl => "zhuye_jsonl",
        }
    }

    /// 从字符串解析来源枚举。
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "claude_code" | "claude-code" | "claude" => Some(Self::ClaudeCode),
            "codex" => Some(Self::Codex),
            "zhuye" | "zhuye_jsonl" | "zhuye-jsonl" | "rollout" => Some(Self::ZhuyeJsonl),
            _ => None,
        }
    }
}

/// 外部会话解析/写入错误。
#[derive(Debug)]
pub enum ImportError {
    /// 文件读写错误。
    Io(std::io::Error),
    /// JSON 解析或序列化错误。
    Json {
        /// 出错文件路径。
        path: String,
        /// 详细错误原因。
        detail: String,
    },
    /// 无法识别来源文件格式。
    UnknownFormat(String),
    /// 目标会话已存在于本地 Rollout 目录且未开启强制覆盖。
    AlreadyExists(String),
    /// 其它领域校验失败。
    Other(String),
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "I/O 错误: {e}"),
            Self::Json { path, detail } => write!(f, "JSON 解析失败 ({path}): {detail}"),
            Self::UnknownFormat(path) => write!(f, "无法识别的外部会话格式: {path}"),
            Self::AlreadyExists(id) => write!(f, "会话已存在（跳过覆盖）: {id}"),
            Self::Other(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for ImportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for ImportError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

/// 会话导入开关（解析与落盘共用）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportOptions {
    /// 是否将源模型思考过程折叠为 `<thinking>...</thinking>` 保留，默认关闭。
    pub include_thinking: bool,
    /// 是否保留外部 CLI 自动注入的环境/技能脚手架上下文，默认过滤。
    pub keep_injected: bool,
    /// 是否并入侧链子代理轨迹行，默认跳过。
    pub include_sidechain: bool,
    /// 已存在同 `ThreadId` 会话时是否允许强制原子覆盖，默认关闭（幂等跳过）。
    pub force: bool,
    /// 仅解析与预演转换统计而不写入磁盘，默认关闭。
    pub dry_run: bool,
}

/// 单条非致命导入告警（记录在导入结果摘要中）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportWarning {
    /// 机器可读告警码。
    pub code: &'static str,
    /// 人类可读详情说明。
    pub detail: String,
}

impl ImportWarning {
    /// 构造告警项。
    pub fn new(code: &'static str, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
        }
    }
}

impl std::fmt::Display for ImportWarning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {}", self.code, self.detail)
    }
}

/// 用户输入内容块（纯文本或内联解码图片）。
#[derive(Debug, Clone, PartialEq)]
pub enum UserBlock {
    /// 纯文本内容。
    Text {
        /// 文本正文。
        text: String,
    },
    /// 内联多模态图片字节。
    Image {
        /// 图片原始字节。
        data: Vec<u8>,
        /// 图片 MIME 类型（如 `image/png`）。
        mime_type: String,
    },
}

/// 助手侧时序内容块。
#[derive(Debug, Clone, PartialEq)]
pub enum IrBlock {
    /// 文本输出。
    Text {
        /// 输出正文。
        text: String,
    },
    /// 推理过程片段。
    Thinking {
        /// 推理文本。
        text: String,
    },
    /// 工具调用。
    ToolUse {
        /// 调用 ID。
        id: String,
        /// 工具名。
        name: String,
        /// 调用参数 JSON。
        args: Value,
    },
    /// 工具返回结果。
    ToolResult {
        /// 关联调用 ID。
        call_id: String,
        /// 输出文本。
        output: String,
        /// 是否失败。
        is_error: bool,
    },
}

/// 单轮归约后的 Token 用量明细（`input_tokens` 均按含缓存分段总输入口径计）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImportedUsage {
    /// 本轮总输入 Token（包含缓存读取与写入分段）。
    pub input_tokens: u64,
    /// 本轮输出 Token。
    pub output_tokens: u64,
    /// 命中缓存读取的 Token。
    pub cached_tokens: u64,
    /// 本轮写入缓存的 Token。
    pub cache_write_tokens: u64,
}

/// 归约后的单个对话 Turn。
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedTurn {
    /// 目标 Turn ID。
    pub turn_id: TurnId,
    /// 该轮起始时间。
    pub started_at: Option<DateTime<Utc>>,
    /// 用户消息块列表。
    pub user: Vec<UserBlock>,
    /// 助手侧按源时序排列的输出块。
    pub assistant: Vec<IrBlock>,
    /// 可选单轮用量。
    pub usage: Option<ImportedUsage>,
}

impl ImportedTurn {
    /// 构造空 Turn。
    pub fn empty() -> Self {
        Self {
            turn_id: TurnId::new(),
            started_at: None,
            user: Vec::new(),
            assistant: Vec::new(),
            usage: None,
        }
    }

    /// 若用户输入与助手输出皆空则返回 `true`。
    pub fn is_empty(&self) -> bool {
        self.user.is_empty() && self.assistant.is_empty()
    }
}

/// 导入会话条目（对话轮或上下文压缩摘要）。
#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    /// 普通对话 Turn。
    Turn(ImportedTurn),
    /// 上下文压缩摘要节点。
    Compaction {
        /// 摘要正文。
        summary: String,
        /// 压缩时间。
        at: Option<DateTime<Utc>>,
    },
}

/// 解析完成的中间表示（IR）会话。
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedSession {
    /// 解析命中的来源适配器类型。
    pub kind: ImportSourceKind,
    /// 源文件中的原始标识。
    pub source_id: String,
    /// 映射后的烛夜 `ThreadId`。
    pub thread_id: ThreadId,
    /// 默认或推断模型标识。
    pub model: String,
    /// 会话开始 UTC 时间（用于按日分桶路径）。
    pub started_at: DateTime<Utc>,
    /// 工作区绝对路径（若源中有记录）。
    pub workspace: Option<String>,
    /// 来源显式标题或首轮派生标题。
    pub title: Option<String>,
    /// 按时序排列的 Turn / Compaction 条目。
    pub entries: Vec<Entry>,
    /// 累积的非致命解析告警。
    pub warnings: Vec<ImportWarning>,
}

/// 桌面向导列表展示用的待导入会话摘要（发现阶段只读扫描产出）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredImportSession {
    /// 解析识别出的来源类型。
    pub kind: ImportSourceKind,
    /// 源 JSONL 文件路径。
    pub path: PathBuf,
    /// 源 ID 原值。
    pub source_id: String,
    /// 映射的目标烛夜会话 UUID。
    pub thread_id: String,
    /// 展示标题（显式标题或首条用户消息摘要）。
    pub title: String,
    /// 首句预览摘要。
    pub preview: String,
    /// 关联工作区路径。
    pub workspace: Option<String>,
    /// 识别到的模型名。
    pub model: String,
    /// 会话开始时间（UTC）。
    pub started_at: DateTime<Utc>,
    /// 解析得到的对话轮数。
    pub turns: usize,
    /// 本机 `$ZHUYE_HOME/sessions` 中是否已存在同 UUID 会话。
    pub already_exists: bool,
}

/// 单条成功导入（或预演通过）的结果明细。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportOutcome {
    /// 源文件路径。
    pub source: String,
    /// 源会话 ID。
    pub source_id: String,
    /// 导入后的烛夜会话 ID。
    pub thread_id: String,
    /// 来源类型。
    pub kind: ImportSourceKind,
    /// 展示标题。
    pub title: String,
    /// 关联工作区绝对路径（若源中有记录）。
    #[serde(default)]
    pub workspace: Option<String>,
    /// 导入的有效轮数。
    pub turns: usize,
    /// 生成的 Rollout 记录总数。
    pub records: usize,
    /// 实际落盘路径（`dry_run` 时为 `None`）。
    pub path: Option<String>,
    /// 解析期告警详情列表。
    pub warnings: Vec<String>,
}

/// 因已存在而跳过的条目说明。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportSkipped {
    /// 源文件路径。
    pub source: String,
    /// 已存在的目标 `ThreadId`。
    pub thread_id: String,
    /// 跳过原因说明。
    pub reason: String,
}

/// 导入失败的单条错误明细。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportFailure {
    /// 源文件路径。
    pub source: String,
    /// 失败错误信息。
    pub error: String,
}

/// 批量导入执行汇总报告。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportBatchReport {
    /// 成功导入（或预演成功）条目。
    pub imported: Vec<ImportOutcome>,
    /// 已存在被安全跳过的条目。
    pub skipped: Vec<ImportSkipped>,
    /// 解析或写入失败条目。
    pub failed: Vec<ImportFailure>,
    /// 是否为仅预演模式。
    pub dry_run: bool,
}
