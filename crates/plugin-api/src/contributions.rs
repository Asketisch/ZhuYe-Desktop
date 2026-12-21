//! 桌面端插件全部可贡献扩展点（Tier 0 与 Tier 1 共享）。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// 惰性激活触发条件（未匹配事件前不实例化 `.wasm`，保证冷启动零开销）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum ActivationEvent {
    /// 启动即激活（仅用于常驻状态栏或事件监听插件，应谨慎使用）。
    Startup,
    /// 执行指定命令时激活。
    Command { id: String },
    /// 打开指定视图（整页 / Dock / 检查器 / 设置）时激活。
    View { id: String },
    /// 订阅指定桌面事件主题时激活。
    Event { topic: String },
    /// 渲染指定 Markdown 围栏语言时激活。
    Fence { lang: String },
    /// 触发指定 `@prefix` 提及时激活。
    Mention { prefix: String },
    /// 渲染匹配工具名或前缀的工具卡片时激活。
    Tool { pattern: String },
    /// 收到匹配前缀的 `zhuye://ext/<plugin>/<path>` 深链时激活。
    Uri { path_prefix: String },
}

/// `desktop.toml` `[contributes]` 聚合表。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Contributions {
    pub themes: Vec<ThemeContribution>,
    pub locales: Vec<LocaleContribution>,
    pub icons: Option<IconPackSpec>,
    pub sounds: Vec<SoundContribution>,
    pub commands: Vec<CommandContribution>,
    pub keybindings: Vec<KeybindingContribution>,
    pub menus: Vec<MenuContribution>,
    pub views: Vec<ViewContribution>,
    pub mentions: Vec<MentionProviderSpec>,
    pub composer_actions: Vec<ComposerActionSpec>,
    pub renderers: Vec<RendererContribution>,
    pub uri_handlers: Vec<UriHandlerSpec>,
    pub hotkeys: Vec<HotkeyContribution>,
}

/// 主题外观极性。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeAppearance {
    #[default]
    Dark,
    Light,
}

/// 社区主题色板贡献声明。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeContribution {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub appearance: ThemeAppearance,
    /// 相对于插件根目录的 TOML 色板文件路径。
    pub path: String,
}

/// 插件主题色板文件格式（`themes/*.toml`，仅覆盖声明的语义槽位，未声明自动继承 Warm Graphite 基线）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ThemePaletteFile {
    pub name: Option<String>,
    pub appearance: ThemeAppearance,
    pub font_family: Option<String>,
    /// 语义十六进制颜色覆盖（如 `bg = "#2e3440"`, `fg = "#eceff4"`, `accent = "#88c0d0"`）。
    pub colors: BTreeMap<String, String>,
}

/// 运行时语言包或翻译覆盖层声明。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocaleContribution {
    /// BCP-47 语言代码（如 `ja`, `ko`, `zh-TW`, `en`, `zh-CN`）。
    pub code: String,
    /// 语言显示名称（如 `日本語`）。
    pub label: String,
    /// 相对于插件根目录的扁平 JSON 词表路径。
    pub path: String,
    /// `true` 表示叠加在内置词表之上，否则作为独立语言选项展示。
    #[serde(default)]
    pub is_overlay: bool,
}

/// 图标包目录声明（命名空间 `ext:<plugin_id>:<icon_name>`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IconPackSpec {
    pub dir: String,
}

/// 通知音效声明。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundContribution {
    pub event: String,
    pub path: String,
}

/// 命令面板 / 菜单 / 斜杠命令统一声明。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandContribution {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub icon: Option<String>,
    /// 可选注册到对话输入框 `/` 弹出列表的别名。
    #[serde(default)]
    pub slash_alias: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

/// 动态快捷键声明（用户可在 `~/.zhuye/keymaps.json` 中改键覆盖）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeybindingContribution {
    pub command: String,
    pub key: String,
    #[serde(default)]
    pub mac: Option<String>,
    #[serde(default)]
    pub when: Option<String>,
}

/// 菜单插槽枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MenuSlot {
    App,
    Tray,
    Workspace,
    Session,
    Message,
    CodeFence,
    Editor,
}

/// 菜单项贡献声明。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MenuContribution {
    pub menu_id: MenuSlot,
    pub command: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub when: Option<String>,
    #[serde(default)]
    pub order: i32,
}

/// 宿主 UI 挂载槽位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewSlot {
    Sidebar,
    Dock,
    Inspector,
    Settings,
    FullPage,
    StatusBarLeft,
    StatusBarRight,
    TitleBar,
}

/// 动态视图贡献声明。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewContribution {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub icon: Option<String>,
    pub slot: ViewSlot,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub width_hint: Option<u32>,
    #[serde(default = "default_true")]
    pub default_visible: bool,
    /// 可选关联已有 `user_config` 表单（纯设置类插件无需写 WASM 代码）。
    #[serde(default)]
    pub auto_config_form: bool,
}

fn default_true() -> bool {
    true
}

/// Composer `@` 提及提供者声明。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MentionProviderSpec {
    /// 触发前缀（如 `issue`、`docs`、`links`），用户输入 `@prefix ` 激活。
    pub prefix: String,
    pub label: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub placeholder: Option<String>,
}

/// Composer 动作类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComposerActionKind {
    Chip,
    Starter,
    Attachment,
}

/// Composer 工具栏芯片或 `+` 菜单动作声明。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComposerActionSpec {
    pub id: String,
    pub title: String,
    pub kind: ComposerActionKind,
    pub command: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub prompt_template: Option<String>,
}

/// 渲染器接管目标分类。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RendererTarget {
    /// 接管指定 Markdown 代码围栏语言（如 `csv-chart`、`vega-lite`）。
    Fence { lang: String },
    /// 接管匹配名称或前缀的工具调用卡片（如 `github_*`）。
    ToolCard { pattern: String },
    /// 接管 `EventMsg::Custom` 的指定 `kind`。
    CustomCard { kind: String },
    /// 接管指定 MIME 类型的附件工件卡片。
    Artifact { mime: String },
}

/// 自定义渲染器贡献声明。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RendererContribution {
    pub id: String,
    pub target: RendererTarget,
    #[serde(default)]
    pub title: Option<String>,
}

/// Deep Link `zhuye://ext/<plugin>/<path>` 处理器声明。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UriHandlerSpec {
    pub path_prefix: String,
    pub command: String,
    #[serde(default = "default_true")]
    pub requires_confirm: bool,
}

/// 全局热键声明。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HotkeyContribution {
    pub id: String,
    pub default_chord: String,
    pub command: String,
    #[serde(default)]
    pub description: Option<String>,
}
