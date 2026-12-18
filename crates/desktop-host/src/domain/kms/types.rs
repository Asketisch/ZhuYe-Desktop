//! KMS 领域数据模型与错误定义（`WikiInfo`、`Page`、`SearchResult`、`DreamResult`、`KmsError`）。

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// 知识库的元数据。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiInfo {
    /// Wiki 名称（目录名）。
    pub name: String,
    /// 可选描述。
    pub description: Option<String>,
    /// Wiki 目录的路径。
    pub path: PathBuf,
    /// Wiki 中的页面数。
    pub page_count: usize,
    /// 最后修改时间戳（自 epoch 起的毫秒数）。
    pub modified_at_ms: u64,
}

/// 知识库中的单个页面。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    /// 页面名称（不含 `.md` 的文件名）。
    pub name: String,
    /// 此页面所属的 Wiki。
    pub wiki: String,
    /// 页面内容（Markdown）。
    pub content: String,
    /// 来自 frontmatter 的可选标题。
    pub title: Option<String>,
    /// 来自 frontmatter 的可选标签。
    pub tags: Vec<String>,
    /// 最后修改时间戳（自 epoch 起的毫秒数）。
    pub modified_at_ms: u64,
}

/// 知识库 grep 的搜索结果。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    /// Wiki 名称。
    pub wiki: String,
    /// 页面名称。
    pub page: String,
    /// 匹配的行。
    pub lines: Vec<String>,
    /// 行数。
    pub line_count: usize,
}

/// `/dream` 命令的会话挖掘结果。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DreamResult {
    /// 提取的洞察。
    pub insights: Vec<String>,
    /// 已分析的会话数。
    pub sessions_analyzed: usize,
    /// 洞察保存到的 Wiki 名称。
    pub wiki: String,
    /// 洞察保存到的页面名称。
    pub page: String,
}

/// KMS 操作的错误类型。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KmsError {
    /// 未找到 Wiki。
    WikiNotFound {
        /// Wiki 名称。
        name: String,
    },
    /// 未找到页面。
    PageNotFound {
        /// Wiki 名称。
        wiki: String,
        /// 页面名称。
        page: String,
    },
    /// Wiki 已存在。
    WikiAlreadyExists {
        /// Wiki 名称。
        name: String,
    },
    /// 页面在编辑期间已改变或被删除。
    PageChanged {
        /// Wiki 名称。
        wiki: String,
        /// 页面名称。
        page: String,
    },
    /// I/O 错误。
    IoError {
        /// 错误信息。
        message: String,
    },
}

impl std::fmt::Display for KmsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KmsError::WikiNotFound { name } => write!(f, "Wiki not found: {}", name),
            KmsError::PageNotFound { wiki, page } => write!(f, "Page not found: {}/{}", wiki, page),
            KmsError::WikiAlreadyExists { name } => write!(f, "Wiki already exists: {}", name),
            KmsError::PageChanged { wiki, page } => {
                write!(f, "Page changed or was deleted: {}/{}", wiki, page)
            }
            KmsError::IoError { message } => write!(f, "I/O error: {}", message),
        }
    }
}

impl std::error::Error for KmsError {}

impl From<std::io::Error> for KmsError {
    fn from(e: std::io::Error) -> Self {
        KmsError::IoError {
            message: e.to_string(),
        }
    }
}
