//! 桌面端插件事件信封、视图状态快照、日志指标与权限弹窗 DTO。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::contributions::{Contributions, ThemePaletteFile};
use crate::permissions::{PluginPermission, TrustTier};
use crate::ui_node::{UiNode, UiPatch, UiTone};

/// 宿主派发给插件（经 `DesktopEventBus` 与 WASM `lifecycle.on-event`）的桌面事件。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "topic", rename_all = "snake_case")]
pub enum DesktopEvent {
    WorkspaceChanged {
        path: Option<String>,
    },
    SessionSwitched {
        session_id: Option<String>,
    },
    TurnStarted {
        session_id: Option<String>,
    },
    TurnCompleted {
        session_id: Option<String>,
        status: String,
    },
    FileSaved {
        path: String,
    },
    GitStatusChanged {
        workspace: Option<String>,
    },
    ThemeChanged {
        theme_id: String,
        is_dark: bool,
    },
    LocaleChanged {
        locale: String,
    },
    CommandInvoked {
        command_id: String,
        args: Value,
    },
    UiAction {
        view_id: String,
        action_id: String,
        payload: Value,
    },
    UriOpened {
        path: String,
        query: BTreeMap<String, String>,
    },
    HotkeyTriggered {
        hotkey_id: String,
    },
    NotificationClicked {
        notification_id: String,
        action_id: Option<String>,
    },
    TimerTick {
        at_ms: i64,
    },
    ConfigChanged,
}

impl DesktopEvent {
    /// 返回事件主题短名（用于 `activation_events` 过滤）。
    pub const fn topic(&self) -> &'static str {
        match self {
            Self::WorkspaceChanged { .. } => "workspace_changed",
            Self::SessionSwitched { .. } => "session_switched",
            Self::TurnStarted { .. } => "turn_started",
            Self::TurnCompleted { .. } => "turn_completed",
            Self::FileSaved { .. } => "file_saved",
            Self::GitStatusChanged { .. } => "git_status_changed",
            Self::ThemeChanged { .. } => "theme_changed",
            Self::LocaleChanged { .. } => "locale_changed",
            Self::CommandInvoked { .. } => "command_invoked",
            Self::UiAction { .. } => "ui_action",
            Self::UriOpened { .. } => "uri_opened",
            Self::HotkeyTriggered { .. } => "hotkey_triggered",
            Self::NotificationClicked { .. } => "notification_clicked",
            Self::TimerTick { .. } => "timer_tick",
            Self::ConfigChanged => "config_changed",
        }
    }
}

/// 状态栏插件芯片实时状态。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StatusItemState {
    pub text: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub tooltip: Option<String>,
    #[serde(default)]
    pub tone: UiTone,
    #[serde(default)]
    pub command: Option<String>,
}

/// 插件日志级别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginLogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

/// 单条插件运行日志（环形缓冲，供 DevTools 检查器展示）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginLogEntry {
    pub at_ms: i64,
    pub plugin_id: String,
    pub level: PluginLogLevel,
    pub message: String,
}

/// 插件运行健康态。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PluginHealthState {
    #[default]
    Dormant,
    Active,
    Hibernated,
    NeedsConsent,
    Degraded { reason: String, failures: u32 },
}

/// 插件已加载的单个主题包数据。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoadedThemePack {
    pub full_id: String,
    pub plugin_id: String,
    pub theme_id: String,
    pub label: String,
    pub palette: ThemePaletteFile,
}

/// 插件已加载的单个语言包/覆盖层数据。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoadedLocalePack {
    pub plugin_id: String,
    pub code: String,
    pub label: String,
    pub is_overlay: bool,
    pub entries: BTreeMap<String, String>,
}

/// 单个活跃桌面插件给前端渲染用的完整描述快照。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesktopPluginSnapshot {
    pub plugin_id: String,
    pub version: String,
    pub trust_tier: TrustTier,
    pub has_wasm: bool,
    pub health: PluginHealthState,
    pub contributes: Contributions,
    pub permissions: Vec<PluginPermission>,
    pub granted_permissions: Vec<PluginPermission>,
    pub signature_verified: bool,
    pub kv_keys: usize,
    pub wasm_bytes: u64,
    pub exported_interfaces: Vec<String>,
}

/// 宿主前端向用户展示的权限同意请求。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsentRequest {
    pub plugin_id: String,
    pub version: String,
    pub trust_tier: TrustTier,
    pub signature_verified: bool,
    pub permissions: Vec<PluginPermission>,
    pub unsigned_wasm: bool,
}

/// `@` 提及候选条目（由 WASM `providers.mention` 返回）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MentionCandidate {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub detail: Option<String>,
    /// 选中后插入输入框的文本（若为空则使用 `@{prefix}:{id}`）。
    #[serde(default)]
    pub insert_text: Option<String>,
}

/// 宿主通过 `HostPlatformSink::emit_desktop_plugin_event` 推送给 GPUI 的异步事件。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DesktopUiEvent {
    /// 全量活跃桌面插件快照刷新（启停 / 升级 / 授权 / 热重载后触发）。
    RegistryUpdated {
        plugins: Vec<DesktopPluginSnapshot>,
        themes: Vec<LoadedThemePack>,
        locales: Vec<LoadedLocalePack>,
    },
    /// 插件推送某视图的完整 `UiNode` 树。
    ViewRendered {
        plugin_id: String,
        view_id: String,
        root: UiNode,
    },
    /// 插件推送某视图的增量 `UiPatch` 更新。
    ViewPatched {
        plugin_id: String,
        view_id: String,
        patches: Vec<UiPatch>,
    },
    /// 插件视图运行失败或熔断。
    ViewFailed {
        plugin_id: String,
        view_id: String,
        error: String,
    },
    /// 插件更新状态栏芯片。
    StatusItemUpdated {
        plugin_id: String,
        item_id: String,
        state: StatusItemState,
    },
    /// 插件请求打开自有视图。
    OpenViewRequested {
        plugin_id: String,
        view_id: String,
    },
    /// 插件请求弹出 Toast。
    ToastRequested {
        plugin_id: String,
        tone: UiTone,
        message: String,
    },
    /// 插件更新角标摘要计数。
    BadgeUpdated {
        plugin_id: String,
        count: Option<u32>,
    },
    /// 插件请求预填对话输入框。
    ComposerPrefillRequested {
        plugin_id: String,
        text: String,
    },
    /// 宿主请求前端弹出权限确认对话框。
    ConsentRequested(ConsentRequest),
    /// DevTools 日志追加。
    LogAppended(PluginLogEntry),
}
