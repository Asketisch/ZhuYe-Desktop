//! `UiNode` 树预算防爆校验与增量补丁应用。

use thiserror::Error;

use super::{UiNode, UiPatch};

/// 单棵 `UiNode` 树最大节点总数。
pub const MAX_UI_NODES: usize = 2_000;
/// 单棵 `UiNode` 树最大嵌套深度。
pub const MAX_UI_DEPTH: usize = 16;
/// 单个文本/Markdown/SVG 字符串字段最大字节数（256 KiB）。
pub const MAX_UI_STRING_BYTES: usize = 256 * 1024;
/// 单次完整 `UiNode` JSON 载荷最大字节数（1 MiB）。
pub const MAX_UI_PAYLOAD_BYTES: usize = 1024 * 1024;

/// SDUI 校验错误。
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum UiBudgetError {
    #[error("UI 载荷超出上限（{actual} > {max} 字节）")]
    PayloadTooLarge { actual: usize, max: usize },
    #[error("UI 节点总数超出上限（{actual} > {max}）")]
    TooManyNodes { actual: usize, max: usize },
    #[error("UI 嵌套深度超出上限（{actual} > {max}）")]
    TooDeep { actual: usize, max: usize },
    #[error("UI 节点字符串字段超出上限（{actual} > {max} 字节）")]
    StringTooLarge { actual: usize, max: usize },
    #[error("UI 节点 ID 不能为空")]
    EmptyNodeId,
}

/// 校验整棵 `UiNode` 树的预算上限（防恶意/死循环组件卡死渲染线程）。
pub fn validate_ui_tree(root: &UiNode) -> Result<(), UiBudgetError> {
    let mut count = 0usize;
    check_node(root, 1, &mut count)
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

fn check_node(node: &UiNode, depth: usize, count: &mut usize) -> Result<(), UiBudgetError> {
    if depth > MAX_UI_DEPTH {
        return Err(UiBudgetError::TooDeep {
            actual: depth,
            max: MAX_UI_DEPTH,
        });
    }
    *count += 1;
    if *count > MAX_UI_NODES {
        return Err(UiBudgetError::TooManyNodes {
            actual: *count,
            max: MAX_UI_NODES,
        });
    }
    if node.node_id().trim().is_empty() {
        return Err(UiBudgetError::EmptyNodeId);
    }
    match node {
        UiNode::Column { children, .. } | UiNode::Row { children, .. } => {
            for c in children {
                check_node(c, depth + 1, count)?;
            }
        }
        UiNode::Card {
            title,
            description,
            children,
            ..
        } => {
            if let Some(t) = title {
                check_str(t)?;
            }
            if let Some(d) = description {
                check_str(d)?;
            }
            for c in children {
                check_node(c, depth + 1, count)?;
            }
        }
        UiNode::Scroll { child, .. } | UiNode::Collapsible { child, .. } => {
            check_node(child, depth + 1, count)?;
        }
        UiNode::Tabs { items, .. } => {
            for item in items {
                check_str(&item.label)?;
                check_node(&item.child, depth + 1, count)?;
            }
        }
        UiNode::Text { text, .. } | UiNode::Heading { text, .. } => check_str(text)?,
        UiNode::Markdown { content, .. }
        | UiNode::Code { content, .. }
        | UiNode::Svg { content, .. } => check_str(content)?,
        UiNode::Diff { unified, .. } => check_str(unified)?,
        UiNode::Alert { message, .. } => check_str(message)?,
        UiNode::Input { value, .. } => check_str(value)?,
        UiNode::Table { rows, .. } => {
            *count += rows.len();
            if *count > MAX_UI_NODES {
                return Err(UiBudgetError::TooManyNodes {
                    actual: *count,
                    max: MAX_UI_NODES,
                });
            }
        }
        _ => {}
    }
    Ok(())
}

/// 将补丁序列就地应用到现有 `UiNode` 树上，随后重新校验预算上限。
pub fn apply_ui_patches(root: &mut UiNode, patches: &[UiPatch]) -> Result<(), UiBudgetError> {
    for patch in patches {
        match patch {
            UiPatch::Replace { target_id, node } => {
                replace_node(root, target_id, node);
            }
            UiPatch::AppendChild { parent_id, node } => {
                append_child(root, parent_id, node);
            }
            UiPatch::Remove { target_id } => {
                remove_node(root, target_id);
            }
        }
    }
    validate_ui_tree(root)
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
            items.iter_mut().any(|it| remove_node(&mut it.child, target_id))
        }
        _ => false,
    }
}
