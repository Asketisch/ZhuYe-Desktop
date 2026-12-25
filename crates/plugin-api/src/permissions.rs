//! 插件信任等级、风险分级与最小权限声明契约。

use serde::{Deserialize, Serialize};

/// 插件来源信任层级。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TrustTier {
    /// 官方发布仓（SHA-256 强制校验，支持 Ed25519 根公钥验签）。
    Official,
    /// 已通过可信 Ed25519 签名验证的第三方插件。
    Verified,
    /// 社区未签名或自定义市场插件（须经用户风险与权限同意弹窗）。
    #[default]
    Community,
    /// 本地开发调试链接（`$ZHUYE_HOME/plugins/dev-links.json`）。
    LocalDev,
}

impl TrustTier {
    /// 线格式标签（用于 UI 徽章与审计记录）。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Official => "official",
            Self::Verified => "verified",
            Self::Community => "community",
            Self::LocalDev => "local-dev",
        }
    }
}

/// 权限风险级别（驱动授权弹窗视觉提示与默认值）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RiskLevel {
    /// 低风险：声明式界面、本插件隔离存储或通知展示。
    Low,
    /// 中风险：外部网络白名单、只读工作区、剪贴板、全局热键或外部链接。
    Medium,
    /// 高风险：写入工作区、读取密钥库、代用户提交 Agent 回合或跨插件调用。
    High,
}

/// 插件声明的来源与签名提示元数据。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct TrustMetadata {
    /// 发布者或组织名称。
    pub publisher: Option<String>,
    /// 源码仓库 URL。
    pub repository: Option<String>,
    /// 许可协议（SPDX 标识）。
    pub license: Option<String>,
    /// 可选 Ed25519 公钥标识提示。
    pub key_id: Option<String>,
}

/// 桌面插件最小权限枚举（运行时逐次经 `PermissionGate` 校验）。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PluginPermission {
    /// 贡献视图、命令、菜单、状态栏、渲染器等受控桌面 UI。
    UiContribute,
    /// 注册并应用桌面主题色板。
    ThemeApply,
    /// 注册社区语言包或界面文案覆盖层。
    LocaleOverlay,
    /// 读写本插件隔离的有界持久化 KV。
    StorageKv,
    /// 发送系统通知（含动作按钮回调）。
    Notifications,
    /// 订阅桌面生命周期与界面事件。
    EventsRead,
    /// 读取系统剪贴板文本。
    ClipboardRead,
    /// 写入系统剪贴板文本。
    ClipboardWrite,
    /// 只读浏览与读取当前工作区文件。
    WorkspaceRead,
    /// 在当前工作区内创建或修改文件（禁止越界与软链逃逸）。
    WorkspaceWrite,
    /// 读取当前会话与模型状态摘要（不含凭据）。
    AgentReadState,
    /// 代用户预填输入框或直接提交 Agent 回合。
    AgentSubmit,
    /// 处理入站 Deep Link（`zhuye://ext/<plugin>/<path>`）。
    DeepLinkHandle,
    /// 注册系统全局快捷键。
    GlobalHotkey,
    /// 经宿主安全校验后打开 `http`/`https` 外部链接。
    OpenExternalUrl,
    /// 访问受白名单约束的出站 HTTP（主机名匹配，响应 512 KiB 截断）。
    HttpEgress {
        #[serde(default)]
        hosts: Vec<String>,
    },
    /// 读写宿主加密密钥库中属于本插件命名空间的凭据。
    SecretsVault,
    /// 调用指定目标插件暴露的跨插件 RPC 接口。
    PluginRpc {
        #[serde(default)]
        targets: Vec<String>,
    },
}

impl PluginPermission {
    /// 返回该权限对应的风险分级。
    pub const fn risk_level(&self) -> RiskLevel {
        match self {
            Self::UiContribute
            | Self::ThemeApply
            | Self::LocaleOverlay
            | Self::StorageKv
            | Self::Notifications
            | Self::EventsRead => RiskLevel::Low,
            Self::ClipboardRead
            | Self::ClipboardWrite
            | Self::WorkspaceRead
            | Self::AgentReadState
            | Self::DeepLinkHandle
            | Self::GlobalHotkey
            | Self::OpenExternalUrl
            | Self::HttpEgress { .. } => RiskLevel::Medium,
            Self::WorkspaceWrite
            | Self::AgentSubmit
            | Self::SecretsVault
            | Self::PluginRpc { .. } => RiskLevel::High,
        }
    }

    /// 稳定的权限标识字符串（用于持久化去重与审计日志）。
    pub fn canonical_id(&self) -> String {
        match self {
            Self::UiContribute => "ui_contribute".into(),
            Self::ThemeApply => "theme_apply".into(),
            Self::LocaleOverlay => "locale_overlay".into(),
            Self::StorageKv => "storage_kv".into(),
            Self::Notifications => "notifications".into(),
            Self::EventsRead => "events_read".into(),
            Self::ClipboardRead => "clipboard_read".into(),
            Self::ClipboardWrite => "clipboard_write".into(),
            Self::WorkspaceRead => "workspace_read".into(),
            Self::WorkspaceWrite => "workspace_write".into(),
            Self::AgentReadState => "agent_read_state".into(),
            Self::AgentSubmit => "agent_submit".into(),
            Self::DeepLinkHandle => "deep_link_handle".into(),
            Self::GlobalHotkey => "global_hotkey".into(),
            Self::OpenExternalUrl => "open_external_url".into(),
            Self::HttpEgress { hosts } => {
                let mut sorted = hosts.clone();
                sorted.sort();
                sorted.dedup();
                format!("http_egress:{}", sorted.join(","))
            }
            Self::SecretsVault => "secrets_vault".into(),
            Self::PluginRpc { targets } => {
                let mut sorted = targets.clone();
                sorted.sort();
                sorted.dedup();
                format!("plugin_rpc:{}", sorted.join(","))
            }
        }
    }

    /// 面向授权界面的一句话中文/双语键（位于 `strings.json` `pluginPerm.*`）。
    pub const fn label_key(&self) -> &'static str {
        match self {
            Self::UiContribute => "pluginPerm.uiContribute",
            Self::ThemeApply => "pluginPerm.themeApply",
            Self::LocaleOverlay => "pluginPerm.localeOverlay",
            Self::StorageKv => "pluginPerm.storageKv",
            Self::Notifications => "pluginPerm.notifications",
            Self::EventsRead => "pluginPerm.eventsRead",
            Self::ClipboardRead => "pluginPerm.clipboardRead",
            Self::ClipboardWrite => "pluginPerm.clipboardWrite",
            Self::WorkspaceRead => "pluginPerm.workspaceRead",
            Self::WorkspaceWrite => "pluginPerm.workspaceWrite",
            Self::AgentReadState => "pluginPerm.agentReadState",
            Self::AgentSubmit => "pluginPerm.agentSubmit",
            Self::DeepLinkHandle => "pluginPerm.deepLinkHandle",
            Self::GlobalHotkey => "pluginPerm.globalHotkey",
            Self::OpenExternalUrl => "pluginPerm.openExternalUrl",
            Self::HttpEgress { .. } => "pluginPerm.httpEgress",
            Self::SecretsVault => "pluginPerm.secretsVault",
            Self::PluginRpc { .. } => "pluginPerm.pluginRpc",
        }
    }

    /// 判定当前已授权限是否覆盖目标请求权限（含 `HttpEgress` 域名与 `PluginRpc` 目标子集检查）。
    pub fn covers(&self, requested: &PluginPermission) -> bool {
        match (self, requested) {
            (Self::HttpEgress { hosts: granted }, Self::HttpEgress { hosts: req_hosts }) => {
                req_hosts
                    .iter()
                    .all(|req| granted.iter().any(|g| host_pattern_matches(g, req)))
            }
            (Self::PluginRpc { targets: granted }, Self::PluginRpc { targets: req_t }) => {
                req_t.iter().all(|req| granted.iter().any(|g| g == req))
            }
            _ => self == requested,
        }
    }
}

/// 主机白名单匹配（支持精确匹配与 `*.example.com` 子域通配，禁止裸 `*` 与空子域）。
pub fn host_pattern_matches(pattern: &str, host: &str) -> bool {
    let p = pattern.trim().to_ascii_lowercase();
    let h = host.trim().to_ascii_lowercase();
    if p.is_empty() || h.is_empty() || p == "*" {
        return false;
    }
    if let Some(suffix) = p.strip_prefix("*.") {
        if suffix.is_empty() || suffix.starts_with('.') || suffix.contains('*') {
            return false;
        }
        let dot_suffix = format!(".{suffix}");
        h.strip_suffix(&dot_suffix)
            .is_some_and(|sub| !sub.is_empty() && !sub.ends_with('.'))
    } else {
        p == h
    }
}

/// 持久化在 `$ZHUYE_HOME/plugins/desktop-permissions.json` 的单插件授权记录。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GrantedPermissions {
    pub trust_tier: TrustTier,
    /// 用户确认时对应的清单版本号（升级引入新权限时重新弹出同意框）。
    pub approved_version: Option<String>,
    /// 用户显式批准的权限集合。
    #[serde(default)]
    pub permissions: Vec<PluginPermission>,
    /// 若为用户主动确认允许运行未签名包，记录 `true`。
    #[serde(default)]
    pub unsigned_accepted: bool,
    /// 确认允许运行未签名包时对应的插件版本（升级后需重新确认；旧版记录缺省为 `None`）。
    #[serde(default)]
    pub unsigned_accepted_version: Option<String>,
    /// 授权时间戳（Unix 毫秒）。
    #[serde(default)]
    pub updated_at_ms: i64,
}
