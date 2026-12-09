//! CDP 可及性树裁剪与 `[ref=eN]` 元素绑定引擎。
//!
//! 取代外部子进程 `agent-browser snapshot`，直接消费 `Accessibility.getFullAXTree`
//! 返回的 JSON 节点数组：
//! - 过滤 `ignored` 与纯结构性占位节点，压缩 LLM token 消耗；
//! - 为可交互角色（button/link/textbox/combobox/checkbox/menuitem 等）分配短引用 `e1`, `e2`...；
//! - 保存 `backendDOMNodeId` 与 `(role, name)` 预期身份，点击/填写时用于精确解析页面坐标。

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 认定为可交互的角色列表（匹配 Chromium AXNode role）。
const INTERACTIVE_ROLES: &[&str] = &[
    "button",
    "link",
    "textbox",
    "searchbox",
    "combobox",
    "listbox",
    "option",
    "checkbox",
    "radio",
    "switch",
    "slider",
    "spinbutton",
    "tab",
    "menuitem",
    "menuitemcheckbox",
    "menuitemradio",
    "treeitem",
];

/// 结构性文本角色（保留在上下文中供阅读，但不必分配交互引用，除非可聚焦）。
const CONTEXT_ROLES: &[&str] = &[
    "heading",
    "StaticText",
    "paragraph",
    "list",
    "listitem",
    "img",
    "table",
    "row",
    "cell",
    "dialog",
    "alert",
    "navigation",
    "main",
    "form",
];

/// 单个带引用标识的可交互元素锚点。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AxRefEntry {
    /// 短引用名（如 `"e1"`）。
    pub ref_id: String,
    /// Chromium `backendDOMNodeId`，用于 `DOM.resolveNode` / `DOM.getBoxModel`。
    pub backend_node_id: Option<i64>,
    /// 元素可及性角色。
    pub role: String,
    /// 元素可及性名称。
    pub name: String,
}

/// 单次页面可及性快照及引用查找表。
#[derive(Debug, Clone, Default)]
pub struct AxSnapshot {
    /// 裁剪后的树形文本（直接返回给 LLM）。
    pub tree_text: String,
    /// `eN`（或 `[ref=eN]` 去掉括号）→ 元素锚点映射。
    pub refs: HashMap<String, AxRefEntry>,
    /// 节点总数。
    pub interactive_count: usize,
}

impl AxSnapshot {
    /// 根据 `"e12"` 或 `"[ref=e12]"` 解析对应的元素绑定条目。
    pub fn resolve_ref(&self, raw: &str) -> Option<&AxRefEntry> {
        let trimmed = raw.trim();
        let normalized = trimmed
            .strip_prefix("[ref=")
            .and_then(|s| s.strip_suffix(']'))
            .or_else(|| trimmed.strip_prefix('@'))
            .unwrap_or(trimmed);
        self.refs.get(normalized)
    }
}

/// 将 CDP `Accessibility.getFullAXTree` 结果解析并裁剪为结构化快照。
pub fn build_ax_snapshot(ax_tree_result: &Value, max_lines: usize) -> AxSnapshot {
    let Some(nodes) = ax_tree_result.get("nodes").and_then(Value::as_array) else {
        return AxSnapshot::default();
    };
    let mut by_id: HashMap<&str, &Value> = HashMap::with_capacity(nodes.len());
    let mut has_parent: HashSet<&str> = HashSet::new();
    for node in nodes {
        if let Some(id) = node.get("nodeId").and_then(Value::as_str) {
            by_id.insert(id, node);
        }
        if let Some(children) = node.get("childIds").and_then(Value::as_array) {
            for cid in children.iter().filter_map(Value::as_str) {
                has_parent.insert(cid);
            }
        }
    }

    let roots: Vec<&str> = nodes
        .iter()
        .filter_map(|n| n.get("nodeId").and_then(Value::as_str))
        .filter(|id| !has_parent.contains(id))
        .collect();

    let mut lines = Vec::new();
    let mut refs = HashMap::new();
    let mut next_ref = 1usize;
    let mut visited = HashSet::new();

    for root in roots {
        visit_node(
            root,
            0,
            &by_id,
            &mut visited,
            &mut lines,
            &mut refs,
            &mut next_ref,
            max_lines.max(32),
        );
    }

    AxSnapshot {
        interactive_count: refs.len(),
        tree_text: lines.join("\n"),
        refs,
    }
}

#[allow(clippy::too_many_arguments)]
fn visit_node<'a>(
    node_id: &'a str,
    depth: usize,
    by_id: &HashMap<&'a str, &'a Value>,
    visited: &mut HashSet<&'a str>,
    lines: &mut Vec<String>,
    refs: &mut HashMap<String, AxRefEntry>,
    next_ref: &mut usize,
    max_lines: usize,
) {
    if lines.len() >= max_lines || !visited.insert(node_id) {
        return;
    }
    let Some(node) = by_id.get(node_id) else {
        return;
    };
    let ignored = node
        .get("ignored")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let role = node
        .pointer("/role/value")
        .and_then(Value::as_str)
        .unwrap_or("");
    let name = node
        .pointer("/name/value")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let value = node
        .pointer("/value/value")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();

    let is_interactive = !ignored && INTERACTIVE_ROLES.contains(&role);
    let is_context =
        !ignored && CONTEXT_ROLES.contains(&role) && (!name.is_empty() || !value.is_empty());

    let mut emitted = false;
    if is_interactive || is_context {
        let indent = "  ".repeat(depth.min(8));
        let mut line = format!("{indent}- {role}");
        if !name.is_empty() {
            let truncated: String = name.chars().take(120).collect();
            line.push_str(&format!(" \"{truncated}\""));
        }
        if !value.is_empty() {
            let truncated: String = value.chars().take(80).collect();
            line.push_str(&format!(" value=\"{truncated}\""));
        }
        if let Some(states) = extract_states(node) {
            line.push_str(&format!(" ({states})"));
        }
        if is_interactive {
            let ref_id = format!("e{}", *next_ref);
            *next_ref += 1;
            let backend_node_id = node.get("backendDOMNodeId").and_then(Value::as_i64);
            line.push_str(&format!(" [ref={ref_id}]"));
            refs.insert(
                ref_id.clone(),
                AxRefEntry {
                    ref_id,
                    backend_node_id,
                    role: role.to_string(),
                    name: name.to_string(),
                },
            );
        }
        lines.push(line);
        emitted = true;
    }

    let next_depth = if emitted { depth + 1 } else { depth };
    if let Some(children) = node.get("childIds").and_then(Value::as_array) {
        for cid in children.iter().filter_map(Value::as_str) {
            visit_node(
                cid, next_depth, by_id, visited, lines, refs, next_ref, max_lines,
            );
        }
    }
}

fn extract_states(node: &Value) -> Option<String> {
    let props = node.get("properties").and_then(Value::as_array)?;
    let mut tags = Vec::new();
    for p in props {
        let pname = p.get("name").and_then(Value::as_str).unwrap_or("");
        let pval = p.pointer("/value/value");
        match pname {
            "disabled" if pval.and_then(Value::as_bool) == Some(true) => tags.push("disabled"),
            "focused" if pval.and_then(Value::as_bool) == Some(true) => tags.push("focused"),
            "checked" if pval.and_then(Value::as_str) == Some("true") => tags.push("checked"),
            "expanded" if pval.and_then(Value::as_bool) == Some(true) => tags.push("expanded"),
            "required" if pval.and_then(Value::as_bool) == Some(true) => tags.push("required"),
            _ => {}
        }
    }
    (!tags.is_empty()).then(|| tags.join(", "))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn build_ax_snapshot_assigns_refs_and_filters_ignored_nodes() {
        let tree = json!({
            "nodes": [
                {
                    "nodeId": "1",
                    "role": {"value": "RootWebArea"},
                    "name": {"value": "Login"},
                    "childIds": ["2", "3", "4"]
                },
                {
                    "nodeId": "2",
                    "ignored": true,
                    "role": {"value": "generic"},
                    "childIds": []
                },
                {
                    "nodeId": "3",
                    "role": {"value": "textbox"},
                    "name": {"value": "Email"},
                    "backendDOMNodeId": 101,
                    "properties": [{"name": "focused", "value": {"value": true}}]
                },
                {
                    "nodeId": "4",
                    "role": {"value": "button"},
                    "name": {"value": "Sign In"},
                    "backendDOMNodeId": 102
                }
            ]
        });

        let snap = build_ax_snapshot(&tree, 200);
        assert_eq!(snap.interactive_count, 2);
        assert!(
            snap.tree_text
                .contains("- textbox \"Email\" (focused) [ref=e1]")
        );
        assert!(snap.tree_text.contains("- button \"Sign In\" [ref=e2]"));
        assert_eq!(snap.resolve_ref("e1").unwrap().backend_node_id, Some(101));
        assert_eq!(snap.resolve_ref("[ref=e2]").unwrap().name, "Sign In");
        assert_eq!(snap.resolve_ref("@e2").unwrap().role, "button");
    }
}
