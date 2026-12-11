//! 纯 Rust LaTeX 数学公式与 SVG 颜色转义公共辅助。

use gpui_kit::{Hsla, Rgba};

use crate::theme::ZhuyeTheme;

/// 将 `Hsla` 转为 SVG 可解析的标准 `#rrggbb` 字符串（供矢量填充与描边使用）。
pub fn hsla_to_hex(color: Hsla) -> String {
    let rgba: Rgba = color.into();
    let r = (rgba.r.clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (rgba.g.clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (rgba.b.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// 对 XML 文本节点内容执行安全转义。
pub(crate) fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// 将简单 LaTeX 数学公式转为与 `ZhuyeTheme` 配色匹配的矢量 SVG 文档。
pub fn render_latex_svg(expr: &str, display: bool, theme: &ZhuyeTheme) -> Result<String, String> {
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return Err("空的 LaTeX 公式".to_string());
    }
    let normalized = unicode_math_rewrite(trimmed);
    let fg = hsla_to_hex(theme.fg);
    let bg = hsla_to_hex(theme.bg_2);
    let font_size = if display { 16.0 } else { 13.5 };
    let est_w = (normalized.chars().count() as f32 * (font_size * 0.62) + 28.0).clamp(64.0, 760.0);
    let est_h = if display { 46.0 } else { 30.0 };

    let bg_rect = if display {
        format!("<rect width=\"100%\" height=\"100%\" rx=\"6\" fill=\"{bg}\"/>")
    } else {
        String::new()
    };
    Ok(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{est_w:.0}\" height=\"{est_h:.0}\" viewBox=\"0 0 {est_w:.0} {est_h:.0}\">\
         {bg_rect}\
         <text x=\"14\" y=\"{:.1}\" fill=\"{fg}\" font-family=\"serif\" font-size=\"{font_size:.1}\">{}</text></svg>",
        est_h * 0.65,
        xml_escape(&normalized)
    ))
}

fn unicode_math_rewrite(input: &str) -> String {
    let mut s = input.to_string();
    while let Some(pos) = s.find("\\frac{") {
        let rest = &s[pos + 5..];
        if let Some((num, after_num)) = read_brace_group(rest)
            && let Some((den, tail)) = read_brace_group(after_num)
        {
            s = format!("{}({num})/({den}){tail}", &s[..pos]);
            continue;
        }
        break;
    }
    let replacements = [
        ("\\alpha", "α"),
        ("\\beta", "β"),
        ("\\gamma", "γ"),
        ("\\delta", "δ"),
        ("\\epsilon", "ε"),
        ("\\theta", "θ"),
        ("\\lambda", "λ"),
        ("\\mu", "μ"),
        ("\\pi", "π"),
        ("\\sigma", "σ"),
        ("\\phi", "φ"),
        ("\\omega", "ω"),
        ("\\Sigma", "Σ"),
        ("\\Delta", "Δ"),
        ("\\Omega", "Ω"),
        ("\\sum", "∑"),
        ("\\prod", "∏"),
        ("\\int", "∫"),
        ("\\sqrt", "√"),
        ("\\infty", "∞"),
        ("\\le", "≤"),
        ("\\ge", "≥"),
        ("\\ne", "≠"),
        ("\\approx", "≈"),
        ("\\times", "×"),
        ("\\cdot", "·"),
        ("\\pm", "±"),
        ("\\rightarrow", "→"),
        ("\\to", "→"),
        ("\\Rightarrow", "⇒"),
        ("\\left", ""),
        ("\\right", ""),
    ];
    for (pat, rep) in replacements {
        s = s.replace(pat, rep);
    }
    s
}

fn read_brace_group(s: &str) -> Option<(&str, &str)> {
    let mut chars = s.char_indices();
    if chars.next()?.1 != '{' {
        return None;
    }
    let mut depth = 1usize;
    for (idx, ch) in chars {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&s[1..idx], &s[idx + 1..]));
                }
            }
            _ => {}
        }
    }
    None
}
