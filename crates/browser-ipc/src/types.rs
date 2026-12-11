//! 标签页、租约、引擎枚举与下载记录共享数据类型。

use serde::{Deserialize, Serialize};

/// 浏览器标签页稳定标识（宿主分配，跨 CEF / 外部 Chrome 引擎保持唯一）。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BrowserTabId(pub String);

impl BrowserTabId {
    /// 以底层字符串创建标签页标识。
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// 返回底层字符串切片。
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for BrowserTabId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// 标签页可见性与停泊（Parked）生命周期状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TabLifecycleState {
    /// 当前在面板中可见并积极产出帧流。
    #[default]
    Active,
    /// 停泊于后台（暂停视频帧流，保持页面 DOM / 登录态 / CDP 会话存活）。
    Parked,
    /// 正在关闭清理。
    Closing,
}

/// 浏览器底层执行引擎形态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserEngineKind {
    /// 独立进程 CEF OSR + 零拷贝渲染（主路径）。
    CefOsr,
    /// 外部本机 Chrome / Chromium CDP 持久连接降级路径。
    #[default]
    ExternalCdp,
}

/// 标签页当前控制权租约对外展示快照。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum LeaseStateDto {
    /// 空闲共享态：用户与 Agent 均可立即操控。
    #[default]
    Idle,
    /// Agent 正在驱动当前标签页。
    AgentActive {
        /// 持有租约的会话 ID。
        owner_session: String,
        /// 当前动作摘要（如「点击提交按钮」）。
        action_label: String,
        /// 可选的归一化目标光标位置 `(0..1, 0..1)`。
        cursor_norm: Option<(f64, f64)>,
        /// 获取租约时间戳（毫秒）。
        acquired_at_ms: u64,
    },
    /// 挂起的高危操作正在等待用户通过审批卡确认。
    ParkedOpPending {
        /// 发起该操作的会话 ID。
        owner_session: String,
        /// 审批摘要文本。
        summary: String,
        /// 涉及的目标 URL（若有）。
        target_url: Option<String>,
    },
    /// 用户显式接管（`USER_TAKEOVER`）：Agent 写操作被拦截直至交还。
    UserTakeover {
        /// 接管原因。
        reason: Option<String>,
        /// 接管时间戳（毫秒）。
        taken_at_ms: u64,
    },
}

/// 单个受控标签页的公开状态快照。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserTabSnapshot {
    /// 标签页 ID。
    pub tab_id: BrowserTabId,
    /// 关联的会话 ID（若有）。
    pub session_id: Option<String>,
    /// 当前主文档 URL。
    pub url: String,
    /// 当前页面标题。
    pub title: String,
    /// 停泊 / 激活状态。
    pub lifecycle: TabLifecycleState,
    /// 控制权租约状态。
    pub lease: LeaseStateDto,
    /// 当前视口逻辑尺寸 `(width, height)`。
    pub viewport: (u32, u32),
    /// 是否可后退。
    pub can_go_back: bool,
    /// 是否可前进。
    pub can_go_forward: bool,
    /// 页面是否仍在加载。
    pub loading: bool,
    /// 实际承担该标签页的引擎类型。
    pub engine_kind: BrowserEngineKind,
}

/// 受控下载条目的追踪记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadItem {
    /// 下载唯一 ID。
    pub id: String,
    /// 来源标签页 ID。
    pub tab_id: BrowserTabId,
    /// 建议文件名。
    pub filename: String,
    /// 源下载 URL。
    pub url: String,
    /// 受控落盘绝对路径。
    pub save_path: String,
    /// 已接收字节数。
    pub received_bytes: u64,
    /// 总字节数（未知时为 `None`）。
    pub total_bytes: Option<u64>,
    /// 状态（`in_progress` / `completed` / `cancelled` / `blocked`）。
    pub state: String,
}
