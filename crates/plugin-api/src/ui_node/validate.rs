//! `UiNode` 树预算防爆校验与增量补丁应用。

use std::collections::HashSet;

use thiserror::Error;

use super::{UiAction, UiNode, UiPatch};

/// 单棵 `UiNode` 树最大节点总数。
pub const MAX_UI_NODES: usize = 2_000;
/// 单棵 `UiNode` 树最大嵌套深度。
pub const MAX_UI_DEPTH: usize = 16;
/// 单个文本/Markdown/SVG 字符串字段最大字节数（256 KiB）。
pub const MAX_UI_STRING_BYTES: usize = 256 * 1024;
/// 单次完整 `UiNode` JSON 载荷最大字节数（1 MiB）。
pub const MAX_UI_PAYLOAD_BYTES: usize = 1024 * 1024;
/// 单次 `UiPatch` 批次最大补丁条数。
pub const MAX_UI_PATCHES: usize = 256;
/// 单个容器/列表/表格/图表集合最大项数。
pub const MAX_UI_COLLECTION_ITEMS: usize = 512;

/// SDUI 校验错误。
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum UiBudgetError {
    #[error("UI 载荷超出上限（{actual} > {max} 字节）")]
    PayloadTooLarge { actual: usize, max: usize },
    #[error("UI 节点总数超出上限（{actual} > {max}）")]
    TooManyNodes { actual: usize, max: usize },
    #[error("UI 集合条目数超出上限（{actual} > {max}）")]
    TooManyItems { actual: usize, max: usize },
    #[error("UI 补丁条数超出上限（{actual} > {max}）")]
    TooManyPatches { actual: usize, max: usize },
    #[error("UI 嵌套深度超出上限（{actual} > {max}）")]
    TooDeep { actual: usize, max: usize },
    #[error("UI 节点字符串字段超出上限（{actual} > {max} 字节）")]
    StringTooLarge { actual: usize, max: usize },
    #[error("UI 节点 ID 不能为空")]
    EmptyNodeId,
    #[error("UI 节点 ID 重复: {id}")]
    DuplicateNodeId { id: String },
    #[error("UI 节点包含非有限数值（NaN/Infinity）")]
    NonFiniteNumber,
}

/// 校验整棵 `UiNode` 树的预算上限（防恶意/死循环组件卡死渲染线程）。
pub fn validate_ui_tree(root: &UiNode) -> Result<(), UiBudgetError> {
    let mut count = 0usize;
    let mut seen_ids = HashSet::new();
    check_node(root, 1, &mut count, &mut seen_ids)
}

/// 校验 `UiNode` JSON 原始字节及解析后的树结构。
pub fn parse_and_validate_ui_tree(json: &str) -> Result<UiNode, String> {
    if json.len() > MAX_UI_PAYLOAD_BYTES {
        return Err(UiBudgetError::PayloadTooLarge {
            actual: json.len(),
            max: MAX_UI_PAYLOAD_BYTES,
        }
        .to_string());
    }
    let root: UiNode = serde_json::from_str(json).map_err(|e| format!("解析 UiNode 失败: {e}"))?;
    validate_ui_tree(&root).map_err(|e| e.to_string())?;
    Ok(root)
}

fn check_str(s: &str) -> Result<(), UiBudgetError> {
    if s.len() > MAX_UI_STRING_BYTES {
        return Err(UiBudgetError::StringTooLarge {
            actual: s.len(),
            max: MAX_UI_STRING_BYTES,
        });
    }
    Ok(())
}

fn check_opt_str(s: &Option<String>) -> Result<(), UiBudgetError> {
    if let Some(v) = s {
        check_str(v)?;
    }
    Ok(())
}

fn check_f32(v: f32) -> Result<(), UiBudgetError> {
    if !v.is_finite() {
        return Err(UiBudgetError::NonFiniteNumber);
    }
    Ok(())
}

fn check_collection_len(len: usize) -> Result<(), UiBudgetError> {
    if len > MAX_UI_COLLECTION_ITEMS {
        return Err(UiBudgetError::TooManyItems {
            actual: len,
            max: MAX_UI_COLLECTION_ITEMS,
        });
    }
    Ok(())
}

fn add_node_count(count: &mut usize, delta: usize) -> Result<(), UiBudgetError> {
    *count = count.saturating_add(delta);
    if *count > MAX_UI_NODES {
        return Err(UiBudgetError::TooManyNodes {
            actual: *count,
            max: MAX_UI_NODES,
        });
    }
    Ok(())
}

/// 单个 `UiAction` JSON 参数载荷最大字节预算（64 KiB）。
pub const MAX_UI_ACTION_PAYLOAD_BYTES: usize = 64 * 1024;
/// 单个 `UiAction` JSON 参数载荷最大嵌套深度。
pub const MAX_UI_ACTION_PAYLOAD_DEPTH: usize = 16;

fn check_json_value(
    val: &serde_json::Value,
    depth: usize,
    bytes: &mut usize,
) -> Result<(), UiBudgetError> {
    if depth > MAX_UI_ACTION_PAYLOAD_DEPTH {
        return Err(UiBudgetError::TooDeep {
            actual: depth,
            max: MAX_UI_ACTION_PAYLOAD_DEPTH,
        });
    }
    let add = |bytes: &mut usize, delta: usize| -> Result<(), UiBudgetError> {
        *bytes = bytes.saturating_add(delta);
        if *bytes > MAX_UI_ACTION_PAYLOAD_BYTES {
            return Err(UiBudgetError::PayloadTooLarge {
                actual: *bytes,
                max: MAX_UI_ACTION_PAYLOAD_BYTES,
            });
        }
        Ok(())
    };
    match val {
        serde_json::Value::Null => add(bytes, 4),
        serde_json::Value::Bool(b) => add(bytes, if *b { 4 } else { 5 }),
        serde_json::Value::Number(n) => add(bytes, n.to_string().len()),
        serde_json::Value::String(s) => add(bytes, s.len().saturating_add(2)),
        serde_json::Value::Array(items) => {
            add(bytes, 2)?;
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    add(bytes, 1)?;
                }
                check_json_value(item, depth + 1, bytes)?;
            }
            Ok(())
        }
        serde_json::Value::Object(map) => {
            add(bytes, 2)?;
            for (idx, (k, v)) in map.iter().enumerate() {
                if idx > 0 {
                    add(bytes, 1)?;
                }
                add(bytes, k.len().saturating_add(3))?;
                check_json_value(v, depth + 1, bytes)?;
            }
            Ok(())
        }
    }
}

fn check_action(action: &UiAction) -> Result<(), UiBudgetError> {
    match action {
        UiAction::Emit { action_id, payload } => {
            check_str(action_id)?;
            let mut bytes = 0usize;
            check_json_value(payload, 1, &mut bytes)
        }
        UiAction::RunCommand { command, args } => {
            check_str(command)?;
            let mut bytes = 0usize;
            check_json_value(args, 1, &mut bytes)
        }
        UiAction::OpenView { view_id } => check_str(view_id),
        UiAction::OpenFile { path, .. } => check_str(path),
        UiAction::OpenUrl { url } => check_str(url),
        UiAction::PrefillComposer { text } | UiAction::CopyText { text } => check_str(text),
        UiAction::Toast { message, .. } => check_str(message),
    }
}

fn check_node<'a>(
    node: &'a UiNode,
    depth: usize,
    count: &mut usize,
    seen_ids: &mut HashSet<&'a str>,
) -> Result<(), UiBudgetError> {
    if depth > MAX_UI_DEPTH {
        return Err(UiBudgetError::TooDeep {
            actual: depth,
            max: MAX_UI_DEPTH,
        });
    }
    add_node_count(count, 1)?;
    let node_id = node.node_id();
    if node_id.trim().is_empty() {
        return Err(UiBudgetError::EmptyNodeId);
    }
    check_str(node_id)?;
    if !seen_ids.insert(node_id) {
        return Err(UiBudgetError::DuplicateNodeId {
            id: node_id.to_string(),
        });
    }
    match node {
        UiNode::Column {
            gap,
            padding,
            children,
            ..
        }
        | UiNode::Row {
            gap,
            padding,
            children,
            ..
        } => {
            check_f32(*gap)?;
            check_f32(*padding)?;
            check_collection_len(children.len())?;
            for c in children {
                check_node(c, depth + 1, count, seen_ids)?;
            }
        }
        UiNode::Card {
            title,
            description,
            children,
            ..
        } => {
            check_opt_str(title)?;
            check_opt_str(description)?;
            check_collection_len(children.len())?;
            for c in children {
                check_node(c, depth + 1, count, seen_ids)?;
            }
        }
        UiNode::Scroll { child, .. } => check_node(child, depth + 1, count, seen_ids)?,
        UiNode::Collapsible { title, child, .. } => {
            check_str(title)?;
            check_node(child, depth + 1, count, seen_ids)?;
        }
        UiNode::Tabs { active, items, .. } => {
            check_opt_str(active)?;
            check_collection_len(items.len())?;
            for item in items {
                check_str(&item.id)?;
                check_str(&item.label)?;
                check_node(&item.child, depth + 1, count, seen_ids)?;
            }
        }
        UiNode::Text { text, .. } | UiNode::Heading { text, .. } => check_str(text)?,
        UiNode::Markdown { content, .. } => check_str(content)?,
        UiNode::Code { lang, content, .. } => {
            check_str(lang)?;
            check_str(content)?;
        }
        UiNode::Svg {
            content,
            width,
            height,
            ..
        } => {
            check_str(content)?;
            if let Some(w) = width {
                check_f32(*w)?;
            }
            if let Some(h) = height {
                check_f32(*h)?;
            }
        }
        UiNode::Diff { unified, .. } => check_str(unified)?,
        UiNode::Badge { label, .. } => check_str(label)?,
        UiNode::Alert { title, message, .. } => {
            check_opt_str(title)?;
            check_str(message)?;
        }
        UiNode::Progress { value, label, .. } => {
            check_f32(*value)?;
            check_opt_str(label)?;
        }
        UiNode::Spinner { label, .. } => check_opt_str(label)?,
        UiNode::Empty {
            title, description, ..
        } => {
            check_str(title)?;
            check_opt_str(description)?;
        }
        UiNode::KeyValueList { items, .. } => {
            check_collection_len(items.len())?;
            add_node_count(count, items.len())?;
            for item in items {
                check_str(&item.key)?;
                check_str(&item.value)?;
            }
        }
        UiNode::Table { columns, rows, .. } => {
            check_collection_len(columns.len())?;
            check_collection_len(rows.len())?;
            for col in columns {
                check_str(&col.key)?;
                check_str(&col.label)?;
            }
            // 修复原因/依据：按单元格总数（空行至少计 1）累计节点预算，防止宽表格仅计行数绕过 MAX_UI_NODES。
            for row in rows {
                check_collection_len(row.len())?;
                add_node_count(count, row.len().max(1))?;
                for cell in row {
                    check_str(cell)?;
                }
            }
        }
        UiNode::Chart { title, series, .. } => {
            check_opt_str(title)?;
            check_collection_len(series.len())?;
            for s in series {
                check_str(&s.name)?;
                check_collection_len(s.points.len())?;
                add_node_count(count, s.points.len())?;
                for p in &s.points {
                    check_str(&p.label)?;
                    if !p.value.is_finite() {
                        return Err(UiBudgetError::NonFiniteNumber);
                    }
                }
            }
        }
        UiNode::Button {
            label, on_click, ..
        } => {
            check_str(label)?;
            check_action(on_click)?;
        }
        UiNode::Toggle {
            label, action_id, ..
        }
        | UiNode::Checkbox {
            label, action_id, ..
        } => {
            check_str(label)?;
            check_str(action_id)?;
        }
        UiNode::Input {
            label,
            placeholder,
            value,
            action_id,
            ..
        } => {
            check_opt_str(label)?;
            check_opt_str(placeholder)?;
            check_str(value)?;
            check_str(action_id)?;
        }
        UiNode::Select {
            label,
            value,
            options,
            action_id,
            ..
        } => {
            check_opt_str(label)?;
            check_opt_str(value)?;
            check_str(action_id)?;
            check_collection_len(options.len())?;
            for opt in options {
                check_str(&opt.value)?;
                check_str(&opt.label)?;
            }
        }
        UiNode::Spacer { .. } | UiNode::Divider { .. } => {}
    }
    Ok(())
}

/// 在克隆副本上应用补丁序列并通过预算校验后再提交到 `root`（失败时保持原树不变）。
pub fn apply_ui_patches(root: &mut UiNode, patches: &[UiPatch]) -> Result<(), UiBudgetError> {
    if patches.len() > MAX_UI_PATCHES {
        return Err(UiBudgetError::TooManyPatches {
            actual: patches.len(),
            max: MAX_UI_PATCHES,
        });
    }
    let mut candidate = root.clone();
    for patch in patches {
        match patch {
            UiPatch::Replace { target_id, node } => {
                replace_node(&mut candidate, target_id, node);
            }
            UiPatch::AppendChild { parent_id, node } => {
                append_child(&mut candidate, parent_id, node);
            }
            UiPatch::Remove { target_id } => {
                remove_node(&mut candidate, target_id);
            }
        }
    }
    validate_ui_tree(&candidate)?;
    *root = candidate;
    Ok(())
}

fn replace_node(cur: &mut UiNode, target_id: &str, replacement: &UiNode) -> bool {
    if cur.node_id() == target_id {
        *cur = replacement.clone();
        return true;
    }
    match cur {
        UiNode::Column { children, .. }
        | UiNode::Row { children, .. }
        | UiNode::Card { children, .. } => children
            .iter_mut()
            .any(|c| replace_node(c, target_id, replacement)),
        UiNode::Scroll { child, .. } | UiNode::Collapsible { child, .. } => {
            replace_node(child, target_id, replacement)
        }
        UiNode::Tabs { items, .. } => items
            .iter_mut()
            .any(|it| replace_node(&mut it.child, target_id, replacement)),
        _ => false,
    }
}

fn append_child(cur: &mut UiNode, parent_id: &str, node: &UiNode) -> bool {
    if cur.node_id() == parent_id {
        if let UiNode::Column { children, .. }
        | UiNode::Row { children, .. }
        | UiNode::Card { children, .. } = cur
        {
            children.push(node.clone());
            return true;
        }
        return false;
    }
    match cur {
        UiNode::Column { children, .. }
        | UiNode::Row { children, .. }
        | UiNode::Card { children, .. } => children
            .iter_mut()
            .any(|c| append_child(c, parent_id, node)),
        UiNode::Scroll { child, .. } | UiNode::Collapsible { child, .. } => {
            append_child(child, parent_id, node)
        }
        UiNode::Tabs { items, .. } => items
            .iter_mut()
            .any(|it| append_child(&mut it.child, parent_id, node)),
        _ => false,
    }
}

fn remove_node(cur: &mut UiNode, target_id: &str) -> bool {
    match cur {
        UiNode::Column { children, .. }
        | UiNode::Row { children, .. }
        | UiNode::Card { children, .. } => {
            let before = children.len();
            children.retain(|c| c.node_id() != target_id);
            if children.len() != before {
                return true;
            }
            children.iter_mut().any(|c| remove_node(c, target_id))
        }
        UiNode::Scroll { child, .. } | UiNode::Collapsible { child, .. } => {
            remove_node(child, target_id)
        }
        UiNode::Tabs { items, .. } => {
            let before = items.len();
            items.retain(|it| it.child.node_id() != target_id);
            if items.len() != before {
                return true;
            }
            items
                .iter_mut()
                .any(|it| remove_node(&mut it.child, target_id))
        }
        _ => false,
    }
}
