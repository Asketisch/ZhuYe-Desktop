//! 右侧 Dock 页签与检查器子标签描述符定义。

use serde::{Deserialize, Serialize};

/// 右侧 Dock 可容纳的面板类型（仅 `Files` 允许多标签实例）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DockTabKind {
    Inspector,
    Review,
    Files,
    Browser,
    Agents,
    Usage,
    Plan,
    Leaderboards,
    NewTab,
}

impl DockTabKind {
    /// 从持久化或线协议字符串还原页签类型（未知值回落 `NewTab`）。
    pub fn from_wire(raw: &str) -> Self {
        match raw {
            "inspector" => Self::Inspector,
            "review" => Self::Review,
            "files" => Self::Files,
            "browser" => Self::Browser,
            "agents" => Self::Agents,
            "usage" => Self::Usage,
            "plan" => Self::Plan,
            "leaderboards" => Self::Leaderboards,
            "new-tab" => Self::NewTab,
            _ => Self::NewTab,
        }
    }

    /// 转换为持久化与选择器共用的 kebab-case 标识。
    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::Inspector => "inspector",
            Self::Review => "review",
            Self::Files => "files",
            Self::Browser => "browser",
            Self::Agents => "agents",
            Self::Usage => "usage",
            Self::Plan => "plan",
            Self::Leaderboards => "leaderboards",
            Self::NewTab => "new-tab",
        }
    }

    /// 返回该页签类型归属的默认分组。
    pub const fn default_group(self) -> DockGroup {
        match self {
            Self::Inspector => DockGroup::Overview,
            Self::Review | Self::Files => DockGroup::Workspace,
            Self::Browser => DockGroup::Browser,
            Self::Agents => DockGroup::Agents,
            Self::Usage => DockGroup::Usage,
            Self::Plan => DockGroup::Plan,
            Self::Leaderboards => DockGroup::Leaderboards,
            Self::NewTab => DockGroup::NewTab,
        }
    }
}

/// 右侧 Dock 页签分组。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DockGroup {
    Overview,
    Workspace,
    Browser,
    Agents,
    Usage,
    Plan,
    Leaderboards,
    NewTab,
}

/// 单个 Dock 页签描述符。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DockTab {
    pub id: String,
    pub kind: DockTabKind,
    pub group: DockGroup,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<String>,
}

/// 检查器子标签页。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InspectorTab {
    Overview,
    Changes,
    Diff,
    Plan,
    Browser,
    Sessions,
}

impl InspectorTab {
    /// 从持久化字符串还原检查器子标签。
    pub fn from_wire(raw: &str) -> Self {
        match raw {
            "changes" => Self::Changes,
            "diff" => Self::Diff,
            "plan" => Self::Plan,
            "browser" => Self::Browser,
            "sessions" => Self::Sessions,
            _ => Self::Overview,
        }
    }

    /// 转换为持久化字符串键。
    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Changes => "changes",
            Self::Diff => "diff",
            Self::Plan => "plan",
            Self::Browser => "browser",
            Self::Sessions => "sessions",
        }
    }
}

/// 全局拖拽放置浮层提示分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropHintKind {
    File,
    Workspace,
    Text,
}
