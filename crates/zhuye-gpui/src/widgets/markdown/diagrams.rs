//! 纯 Rust Mermaid 图表 SVG 引擎（零 JS 依赖 + `ZhuyeTheme` 调色）。
//!
//! 覆盖：
//! - Mermaid `flowchart` / `graph`（`LR` / `RL` / `TD` / `TB` / `BT` 布局、`[框]`/`(圆角)`/`{菱形}`、带标签连线）
//! - Mermaid `sequenceDiagram`（参与者泳道 + 实/虚线消息箭头）
//! - Mermaid `pie`（标题 + 饼图扇区 + 图例，使用 `ZhuyeTheme` 调色盘）

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;

use super::diagrams_pie::render_pie_svg;
use super::latex::xml_escape;
pub use super::latex::{hsla_to_hex, render_latex_svg};
use crate::theme::ZhuyeTheme;

/// 将 Mermaid 文本编译为与当前 `ZhuyeTheme` 配套的完整 SVG 文档。
pub fn render_mermaid_svg(source: &str, theme: &ZhuyeTheme) -> Result<String, String> {
    let lines: Vec<&str> = source
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("%%"))
        .collect();
    let Some(&header) = lines.first() else {
        return Err("空的 Mermaid 代码块".to_string());
    };
    let lower = header.to_ascii_lowercase();
    if lower.starts_with("flowchart") || lower.starts_with("graph") {
        return render_flowchart_svg(&lines, header, theme);
    }
    if lower.starts_with("sequencediagram") {
        return render_sequence_svg(&lines[1..], theme);
    }
    if lower.starts_with("pie") {
        return render_pie_svg(&lines, theme);
    }
    Err(format!("暂不支持的 Mermaid 图表类型: {header}"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FlowDir {
    Td,
    Lr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NodeShape {
    Box,
    Round,
    Diamond,
}

#[derive(Debug, Clone)]
struct FlowNode {
    label: String,
    shape: NodeShape,
}

#[derive(Debug, Clone)]
struct FlowEdge {
    from: String,
    to: String,
    label: String,
    dashed: bool,
}

fn parse_node_token(raw: &str) -> (String, Option<(String, NodeShape)>) {
    let s = raw.trim();
    let splits: &[(char, char, NodeShape)] = &[
        ('[', ']', NodeShape::Box),
        ('(', ')', NodeShape::Round),
        ('{', '}', NodeShape::Diamond),
    ];
    for &(open, close, shape) in splits {
        if let Some(i) = s.find(open)
            && s.ends_with(close)
            && i > 0
        {
            let id = s[..i].trim().to_string();
            let mut label = s[i + 1..s.len() - 1].trim();
            if label.starts_with('"') && label.ends_with('"') && label.len() >= 2 {
                label = &label[1..label.len() - 1];
            }
            return (id, Some((label.to_string(), shape)));
        }
    }
    (s.to_string(), None)
}

fn split_edge_line(line: &str) -> Option<(String, String, String, bool)> {
    let patterns: &[(&str, bool)] = &[
        ("-.->", true),
        ("==>", false),
        ("-->", false),
        ("---", false),
    ];
    for &(arrow, dashed) in patterns {
        if let Some(pos) = line.find(arrow) {
            let left = line[..pos].trim();
            let mut right = line[pos + arrow.len()..].trim();
            let mut label = String::new();
            if let Some(after_bar) = right.strip_prefix('|')
                && let Some(end_bar) = after_bar.find('|')
            {
                label = after_bar[..end_bar].trim().to_string();
                right = after_bar[end_bar + 1..].trim();
            }
            if !left.is_empty() && !right.is_empty() {
                return Some((left.to_string(), right.to_string(), label, dashed));
            }
        }
    }
    None
}

fn render_flowchart_svg(
    lines: &[&str],
    header: &str,
    theme: &ZhuyeTheme,
) -> Result<String, String> {
    let lower = header.to_ascii_lowercase();
    let dir = if lower.contains(" lr") || lower.contains(" rl") {
        FlowDir::Lr
    } else {
        FlowDir::Td
    };

    let mut nodes: BTreeMap<String, FlowNode> = BTreeMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut edges: Vec<FlowEdge> = Vec::new();

    let mut upsert_node = |raw: &str| -> String {
        let (id, meta) = parse_node_token(raw);
        if id.is_empty() {
            return id;
        }
        if !nodes.contains_key(&id) {
            order.push(id.clone());
            let (label, shape) = meta.clone().unwrap_or_else(|| (id.clone(), NodeShape::Box));
            nodes.insert(id.clone(), FlowNode { label, shape });
        } else if let Some((label, shape)) = meta
            && let Some(existing) = nodes.get_mut(&id)
        {
            existing.label = label;
            existing.shape = shape;
        }
        id
    };

    for &line in &lines[1..] {
        if line.starts_with("subgraph") || line == "end" || line.starts_with("classDef") {
            continue;
        }
        for stmt in line.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            if let Some((l, r, label, dashed)) = split_edge_line(stmt) {
                let from = upsert_node(&l);
                let to = upsert_node(&r);
                if !from.is_empty() && !to.is_empty() {
                    edges.push(FlowEdge {
                        from,
                        to,
                        label,
                        dashed,
                    });
                }
            } else {
                let _ = upsert_node(stmt);
            }
        }
    }

    if nodes.is_empty() {
        return Err("未能从 flowchart 中解析出节点".to_string());
    }

    let mut layer: HashMap<String, usize> = order.iter().map(|id| (id.clone(), 0)).collect();
    for _ in 0..nodes.len() {
        let mut changed = false;
        for edge in &edges {
            let l_from = layer.get(&edge.from).copied().unwrap_or(0);
            let l_to = layer.entry(edge.to.clone()).or_insert(0);
            if *l_to <= l_from {
                *l_to = l_from + 1;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    let mut buckets: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for id in &order {
        buckets.entry(layer[id]).or_default().push(id.clone());
    }

    let node_w = 132.0_f32;
    let node_h = 44.0_f32;
    let gap_x = 54.0_f32;
    let gap_y = 48.0_f32;
    let pad = 28.0_f32;

    let max_in_bucket = buckets.values().map(Vec::len).max().unwrap_or(1) as f32;
    let num_layers = buckets.len().max(1) as f32;
    let mut pos: HashMap<String, (f32, f32)> = HashMap::new();

    for (&lvl, ids) in &buckets {
        let count = ids.len() as f32;
        for (idx, id) in ids.iter().enumerate() {
            let (cx, cy) = match dir {
                FlowDir::Lr => {
                    let x = pad + lvl as f32 * (node_w + gap_x) + node_w * 0.5;
                    let span = max_in_bucket * (node_h + gap_y);
                    let row_span = count * (node_h + gap_y);
                    let y = pad
                        + (span - row_span) * 0.5
                        + idx as f32 * (node_h + gap_y)
                        + node_h * 0.5;
                    (x, y)
                }
                FlowDir::Td => {
                    let span = max_in_bucket * (node_w + gap_x);
                    let row_span = count * (node_w + gap_x);
                    let x = pad
                        + (span - row_span) * 0.5
                        + idx as f32 * (node_w + gap_x)
                        + node_w * 0.5;
                    let y = pad + lvl as f32 * (node_h + gap_y) + node_h * 0.5;
                    (x, y)
                }
            };
            pos.insert(id.clone(), (cx, cy));
        }
    }

    let (svg_w, svg_h) = match dir {
        FlowDir::Lr => (
            pad * 2.0 + num_layers * node_w + (num_layers - 1.0) * gap_x,
            pad * 2.0 + max_in_bucket * node_h + (max_in_bucket - 1.0) * gap_y,
        ),
        FlowDir::Td => (
            pad * 2.0 + max_in_bucket * node_w + (max_in_bucket - 1.0) * gap_x,
            pad * 2.0 + num_layers * node_h + (num_layers - 1.0) * gap_y,
        ),
    };

    let panel = hsla_to_hex(theme.surface_2);
    let fg = hsla_to_hex(theme.fg);
    let border = hsla_to_hex(theme.line_2);
    let line = hsla_to_hex(theme.fg_3);
    let bg = hsla_to_hex(theme.bg_2);

    let mut svg = String::with_capacity(4096);
    let _ = write!(
        svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{svg_w:.0}\" height=\"{svg_h:.0}\" viewBox=\"0 0 {svg_w:.0} {svg_h:.0}\">\
         <rect width=\"100%\" height=\"100%\" rx=\"8\" fill=\"{bg}\"/>\
         <defs><marker id=\"arrow\" viewBox=\"0 0 10 10\" refX=\"9\" refY=\"5\" markerWidth=\"7\" markerHeight=\"7\" orient=\"auto-start-reverse\">\
         <path d=\"M 0 1 L 10 5 L 0 9 z\" fill=\"{line}\"/></marker></defs>"
    );

    for edge in &edges {
        if let (Some(&(x1, y1)), Some(&(x2, y2))) = (pos.get(&edge.from), pos.get(&edge.to)) {
            let dash = if edge.dashed {
                " stroke-dasharray=\"5 4\""
            } else {
                ""
            };
            let (sx, sy, ex, ey) = match dir {
                FlowDir::Lr => (x1 + node_w * 0.5, y1, x2 - node_w * 0.5, y2),
                FlowDir::Td => (x1, y1 + node_h * 0.5, x2, y2 - node_h * 0.5),
            };
            let _ = write!(
                svg,
                "<line x1=\"{sx:.1}\" y1=\"{sy:.1}\" x2=\"{ex:.1}\" y2=\"{ey:.1}\" stroke=\"{line}\" stroke-width=\"1.6\"{dash} marker-end=\"url(#arrow)\"/>"
            );
            if !edge.label.is_empty() {
                let mx = (sx + ex) * 0.5;
                let my = (sy + ey) * 0.5 - 4.0;
                let _ = write!(
                    svg,
                    "<text x=\"{mx:.1}\" y=\"{my:.1}\" fill=\"{fg}\" font-family=\"sans-serif\" font-size=\"11\" text-anchor=\"middle\">{}</text>",
                    xml_escape(&edge.label)
                );
            }
        }
    }

    for id in &order {
        let node = &nodes[id];
        let (cx, cy) = pos[id];
        let x = cx - node_w * 0.5;
        let y = cy - node_h * 0.5;
        match node.shape {
            NodeShape::Box => {
                let _ = write!(
                    svg,
                    "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{node_w:.1}\" height=\"{node_h:.1}\" rx=\"6\" fill=\"{panel}\" stroke=\"{border}\" stroke-width=\"1.5\"/>"
                );
            }
            NodeShape::Round => {
                let _ = write!(
                    svg,
                    "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{node_w:.1}\" height=\"{node_h:.1}\" rx=\"22\" fill=\"{panel}\" stroke=\"{border}\" stroke-width=\"1.5\"/>"
                );
            }
            NodeShape::Diamond => {
                let _ = write!(
                    svg,
                    "<polygon points=\"{cx:.1},{y:.1} {:.1},{cy:.1} {cx:.1},{:.1} {x:.1},{cy:.1}\" fill=\"{panel}\" stroke=\"{border}\" stroke-width=\"1.5\"/>",
                    x + node_w,
                    y + node_h
                );
            }
        }
        let _ = write!(
            svg,
            "<text x=\"{cx:.1}\" y=\"{:.1}\" fill=\"{fg}\" font-family=\"sans-serif\" font-size=\"12\" text-anchor=\"middle\">{}</text>",
            cy + 4.0,
            xml_escape(&node.label)
        );
    }

    svg.push_str("</svg>");
    Ok(svg)
}

fn render_sequence_svg(lines: &[&str], theme: &ZhuyeTheme) -> Result<String, String> {
    let mut actors: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut messages: Vec<(String, String, String, bool)> = Vec::new();
    let mut push_actor = |name: &str| {
        let clean = name.trim().to_string();
        if !clean.is_empty() && seen.insert(clean.clone()) {
            actors.push(clean);
        }
    };

    for &line in lines {
        if let Some(rest) = line.strip_prefix("participant ") {
            let name = rest.split(" as ").next().unwrap_or(rest);
            push_actor(name);
            continue;
        }
        let dashed = line.contains("-->>") || line.contains("-->");
        let sep = ["-->>", "->>", "-->", "->"]
            .into_iter()
            .find(|s| line.contains(s));
        if let Some(op) = sep
            && let Some((lhs, rhs)) = line.split_once(op)
        {
            let (target, msg) = rhs.split_once(':').unwrap_or((rhs, ""));
            push_actor(lhs);
            push_actor(target);
            messages.push((
                lhs.trim().to_string(),
                target.trim().to_string(),
                msg.trim().to_string(),
                dashed,
            ));
        }
    }

    if actors.is_empty() {
        return Err("sequenceDiagram 无有效参与者".to_string());
    }

    let col_w = 150.0_f32;
    let row_h = 44.0_f32;
    let pad = 28.0_f32;
    let svg_w = pad * 2.0 + actors.len() as f32 * col_w;
    let svg_h = pad * 2.0 + 42.0 + (messages.len().max(1) as f32) * row_h;

    let bg = hsla_to_hex(theme.bg_2);
    let panel = hsla_to_hex(theme.surface_2);
    let border = hsla_to_hex(theme.line_2);
    let fg = hsla_to_hex(theme.fg);
    let line = hsla_to_hex(theme.fg_3);

    let mut svg = String::with_capacity(2048);
    let _ = write!(
        svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{svg_w:.0}\" height=\"{svg_h:.0}\" viewBox=\"0 0 {svg_w:.0} {svg_h:.0}\">\
         <rect width=\"100%\" height=\"100%\" rx=\"8\" fill=\"{bg}\"/>\
         <defs><marker id=\"seq-arrow\" viewBox=\"0 0 10 10\" refX=\"9\" refY=\"5\" markerWidth=\"7\" markerHeight=\"7\" orient=\"auto\">\
         <path d=\"M 0 1 L 10 5 L 0 9 z\" fill=\"{line}\"/></marker></defs>"
    );

    let mut x_of: HashMap<String, f32> = HashMap::new();
    for (idx, actor) in actors.iter().enumerate() {
        let cx = pad + idx as f32 * col_w + col_w * 0.5;
        x_of.insert(actor.clone(), cx);
        let _ = write!(
            svg,
            "<rect x=\"{:.1}\" y=\"{pad:.1}\" width=\"110\" height=\"32\" rx=\"6\" fill=\"{panel}\" stroke=\"{border}\"/>\
             <text x=\"{cx:.1}\" y=\"{:.1}\" fill=\"{fg}\" font-family=\"sans-serif\" font-size=\"12\" text-anchor=\"middle\">{}</text>\
             <line x1=\"{cx:.1}\" y1=\"{:.1}\" x2=\"{cx:.1}\" y2=\"{:.1}\" stroke=\"{border}\" stroke-dasharray=\"4 4\"/>",
            cx - 55.0,
            pad + 20.0,
            xml_escape(actor),
            pad + 32.0,
            svg_h - pad
        );
    }

    for (idx, (from, to, msg, dashed)) in messages.iter().enumerate() {
        if let (Some(&x1), Some(&x2)) = (x_of.get(from), x_of.get(to)) {
            let y = pad + 58.0 + idx as f32 * row_h;
            let dash = if *dashed {
                " stroke-dasharray=\"5 4\""
            } else {
                ""
            };
            let _ = write!(
                svg,
                "<line x1=\"{x1:.1}\" y1=\"{y:.1}\" x2=\"{x2:.1}\" y2=\"{y:.1}\" stroke=\"{line}\" stroke-width=\"1.6\"{dash} marker-end=\"url(#seq-arrow)\"/>\
                 <text x=\"{:.1}\" y=\"{:.1}\" fill=\"{fg}\" font-family=\"sans-serif\" font-size=\"11\" text-anchor=\"middle\">{}</text>",
                (x1 + x2) * 0.5,
                y - 6.0,
                xml_escape(msg)
            );
        }
    }

    svg.push_str("</svg>");
    Ok(svg)
}
