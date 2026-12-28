//! Schema-Driven Native UI（SDUI）节点 AST、受控动作与增量补丁定义。
//!
//! 任意语言编写的 WASM 插件仅需返回符合本结构的 JSON 树（或增量 [`UiPatch`]），
//! 即由 GPUI 渲染为完全一致的暖石墨亮/暗原生组件，无需 WebView 与不安全 FFI。

mod validate;

pub use validate::{
    MAX_UI_ACTION_PAYLOAD_BYTES, MAX_UI_ACTION_PAYLOAD_DEPTH, MAX_UI_DEPTH, MAX_UI_NODES,
    MAX_UI_PATCHES, MAX_UI_PAYLOAD_BYTES, MAX_UI_STRING_BYTES, UiBudgetError, apply_ui_patches,
    parse_and_validate_ui_tree, validate_ui_tree,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 语义色调（严格映射到 `ZhuyeTheme`，禁止插件塞入硬编码色值绕过主题一致性）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiTone {
    #[default]
    Default,
    Muted,
    Accent,
    Success,
    Warning,
    Danger,
}

/// 布局对齐方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiAlign {
    #[default]
    Start,
    Center,
    End,
    Stretch,
}

/// 原生图表类型（对应 `gpui_kit::component::chart`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiChartKind {
    #[default]
    Bar,
    Line,
    Area,
    Pie,
}

/// 图表单个数据点。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiChartPoint {
    pub label: String,
    pub value: f64,
}

/// 图表数据序列。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiChartSeries {
    pub name: String,
    #[serde(default)]
    pub points: Vec<UiChartPoint>,
}

/// 表格列定义。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiTableColumn {
    pub key: String,
    pub label: String,
}

/// 键值对条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiKeyValueItem {
    pub key: String,
    pub value: String,
    #[serde(default)]
    pub copyable: bool,
}

/// 下拉选项条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiSelectOption {
    pub value: String,
    pub label: String,
}

/// 标签页子项。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiTabItem {
    pub id: String,
    pub label: String,
    pub child: UiNode,
}

/// 控件交互后可触发的受控宿主动作。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum UiAction {
    /// 回传给当前插件 WASM 的 `views.on-action`。
    Emit {
        action_id: String,
        #[serde(default)]
        payload: Value,
    },
    /// 触发宿主或本插件注册的命令。
    RunCommand {
        command: String,
        #[serde(default)]
        args: Value,
    },
    /// 打开本插件自有视图。
    OpenView { view_id: String },
    /// 请求在编辑器中打开工作区相对路径文件。
    OpenFile {
        path: String,
        #[serde(default)]
        line: Option<u32>,
    },
    /// 请求安全打开外部 `http`/`https` 链接。
    OpenUrl { url: String },
    /// 预填对话输入框。
    PrefillComposer { text: String },
    /// 复制文本到剪贴板。
    CopyText { text: String },
    /// 弹出轻量 Toast 提示。
    Toast {
        #[serde(default)]
        tone: UiTone,
        message: String,
    },
}

/// 原生 SDUI 节点枚举（`id` 用于稳定 `ElementId` 与 [`UiPatch`] 定向更新）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UiNode {
    Column {
        id: String,
        #[serde(default)]
        gap: f32,
        #[serde(default)]
        padding: f32,
        #[serde(default)]
        align: UiAlign,
        #[serde(default)]
        children: Vec<UiNode>,
    },
    Row {
        id: String,
        #[serde(default)]
        gap: f32,
        #[serde(default)]
        padding: f32,
        #[serde(default)]
        align: UiAlign,
        #[serde(default)]
        wrap: bool,
        #[serde(default)]
        children: Vec<UiNode>,
    },
    Scroll {
        id: String,
        child: Box<UiNode>,
    },
    Card {
        id: String,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        children: Vec<UiNode>,
    },
    Tabs {
        id: String,
        #[serde(default)]
        active: Option<String>,
        #[serde(default)]
        items: Vec<UiTabItem>,
    },
    Collapsible {
        id: String,
        title: String,
        #[serde(default)]
        open: bool,
        child: Box<UiNode>,
    },
    Spacer {
        id: String,
    },
    Divider {
        id: String,
    },
    Heading {
        id: String,
        text: String,
        #[serde(default = "default_heading_level")]
        level: u8,
    },
    Text {
        id: String,
        text: String,
        #[serde(default)]
        tone: UiTone,
        #[serde(default)]
        mono: bool,
    },
    Markdown {
        id: String,
        content: String,
    },
    Code {
        id: String,
        #[serde(default)]
        lang: String,
        content: String,
    },
    Diff {
        id: String,
        unified: String,
    },
    Svg {
        id: String,
        content: String,
        #[serde(default)]
        width: Option<f32>,
        #[serde(default)]
        height: Option<f32>,
    },
    Badge {
        id: String,
        label: String,
        #[serde(default)]
        tone: UiTone,
    },
    Alert {
        id: String,
        #[serde(default)]
        title: Option<String>,
        message: String,
        #[serde(default)]
        tone: UiTone,
    },
    Progress {
        id: String,
        value: f32,
        #[serde(default)]
        label: Option<String>,
    },
    Spinner {
        id: String,
        #[serde(default)]
        label: Option<String>,
    },
    Empty {
        id: String,
        title: String,
        #[serde(default)]
        description: Option<String>,
    },
    KeyValueList {
        id: String,
        #[serde(default)]
        items: Vec<UiKeyValueItem>,
    },
    Table {
        id: String,
        #[serde(default)]
        columns: Vec<UiTableColumn>,
        #[serde(default)]
        rows: Vec<Vec<String>>,
    },
    Chart {
        id: String,
        #[serde(default)]
        kind: UiChartKind,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        series: Vec<UiChartSeries>,
    },
    Button {
        id: String,
        label: String,
        #[serde(default)]
        primary: bool,
        #[serde(default)]
        danger: bool,
        #[serde(default)]
        disabled: bool,
        on_click: UiAction,
    },
    Toggle {
        id: String,
        label: String,
        #[serde(default)]
        checked: bool,
        action_id: String,
    },
    Checkbox {
        id: String,
        label: String,
        #[serde(default)]
        checked: bool,
        action_id: String,
    },
    Input {
        id: String,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        placeholder: Option<String>,
        #[serde(default)]
        value: String,
        action_id: String,
    },
    Select {
        id: String,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        value: Option<String>,
        #[serde(default)]
        options: Vec<UiSelectOption>,
        action_id: String,
    },
}

fn default_heading_level() -> u8 {
    3
}

impl UiNode {
    /// 获取当前节点稳定 ID。
    pub fn node_id(&self) -> &str {
        match self {
            Self::Column { id, .. }
            | Self::Row { id, .. }
            | Self::Scroll { id, .. }
            | Self::Card { id, .. }
            | Self::Tabs { id, .. }
            | Self::Collapsible { id, .. }
            | Self::Spacer { id }
            | Self::Divider { id }
            | Self::Heading { id, .. }
            | Self::Text { id, .. }
            | Self::Markdown { id, .. }
            | Self::Code { id, .. }
            | Self::Diff { id, .. }
            | Self::Svg { id, .. }
            | Self::Badge { id, .. }
            | Self::Alert { id, .. }
            | Self::Progress { id, .. }
            | Self::Spinner { id, .. }
            | Self::Empty { id, .. }
            | Self::KeyValueList { id, .. }
            | Self::Table { id, .. }
            | Self::Chart { id, .. }
            | Self::Button { id, .. }
            | Self::Toggle { id, .. }
            | Self::Checkbox { id, .. }
            | Self::Input { id, .. }
            | Self::Select { id, .. } => id,
        }
    }
}

/// 针对已有视图树的增量补丁操作。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum UiPatch {
    Replace { target_id: String, node: UiNode },
    AppendChild { parent_id: String, node: UiNode },
    Remove { target_id: String },
}
