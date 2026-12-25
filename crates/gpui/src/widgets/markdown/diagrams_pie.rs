//! Mermaid 饼图（`pie`）SVG 渲染器，使用 `ZhuyeTheme` 调色盘。

use std::f32::consts::{PI, TAU};
use std::fmt::Write as _;

use super::latex::{hsla_to_hex, xml_escape};
use crate::theme::ZhuyeTheme;

pub(super) fn render_pie_svg(lines: &[&str], theme: &ZhuyeTheme) -> Result<String, String> {
    let mut title = String::new();
    let mut slices: Vec<(String, f32)> = Vec::new();
    for &line in &lines[1..] {
        if let Some(rest) = line.strip_prefix("title ") {
            title = rest.trim().to_string();
        } else if let Some((label, val)) = line.split_once(':')
            && let Ok(num) = val.trim().parse::<f32>()
            && num.is_finite()
            && num > 0.0
        {
            slices.push((label.trim().trim_matches('"').to_string(), num));
        }
    }
    let total: f32 = slices.iter().map(|(_, v)| *v).sum();
    if slices.is_empty() || !total.is_finite() || total <= 0.0 {
        return Err("pie 图表缺少有效数值扇区".to_string());
    }

    let palette = [
        hsla_to_hex(theme.accent),
        hsla_to_hex(theme.ok),
        hsla_to_hex(theme.warn),
        hsla_to_hex(theme.danger),
        hsla_to_hex(theme.fg_3),
        hsla_to_hex(theme.accent_line),
    ];
    let bg = hsla_to_hex(theme.bg_2);
    let fg = hsla_to_hex(theme.fg);
    let mut svg = String::with_capacity(2048);
    let _ = write!(
        svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"420\" height=\"240\" viewBox=\"0 0 420 240\">\
         <rect width=\"100%\" height=\"100%\" rx=\"8\" fill=\"{bg}\"/>"
    );
    if !title.is_empty() {
        let _ = write!(
            svg,
            "<text x=\"210\" y=\"26\" fill=\"{fg}\" font-family=\"sans-serif\" font-size=\"13\" font-weight=\"bold\" text-anchor=\"middle\">{}</text>",
            xml_escape(&title)
        );
    }

    let cx = 120.0_f32;
    let cy = 132.0_f32;
    let r = 74.0_f32;
    let mut angle = -PI * 0.5;
    for (idx, (label, val)) in slices.iter().enumerate() {
        let sweep = (val / total) * TAU;
        let color = &palette[idx % palette.len()];
        if slices.len() == 1 || sweep >= TAU - 1e-4 {
            // 单扇区或接近整圆时起终点重合，SVG 弧指令会退化为零长度，改用完整圆形绘制。
            let _ = write!(
                svg,
                "<circle cx=\"{cx}\" cy=\"{cy}\" r=\"{r}\" fill=\"{color}\"/>"
            );
        } else {
            let x1 = cx + r * angle.cos();
            let y1 = cy + r * angle.sin();
            let next = angle + sweep;
            let x2 = cx + r * next.cos();
            let y2 = cy + r * next.sin();
            let large = if sweep > PI { 1 } else { 0 };
            let _ = write!(
                svg,
                "<path d=\"M {cx} {cy} L {x1:.2} {y1:.2} A {r} {r} 0 {large} 1 {x2:.2} {y2:.2} Z\" fill=\"{color}\"/>"
            );
            angle = next;
        }
        let ly = 56.0 + idx as f32 * 22.0;
        let pct = (val / total) * 100.0;
        let _ = write!(
            svg,
            "<rect x=\"226\" y=\"{:.1}\" width=\"12\" height=\"12\" rx=\"3\" fill=\"{color}\"/>\
             <text x=\"244\" y=\"{:.1}\" fill=\"{fg}\" font-family=\"sans-serif\" font-size=\"11\">{} ({pct:.1}%)</text>",
            ly - 10.0,
            ly,
            xml_escape(label)
        );
    }
    svg.push_str("</svg>");
    Ok(svg)
}

#[cfg(test)]
mod tests {
    use super::render_pie_svg;
    use crate::theme::ZhuyeTheme;

    #[test]
    fn pie_rejects_non_finite_and_draws_circle_for_single_slice() {
        let theme = ZhuyeTheme::from_mode(true, true, &crate::theme::UiPrefs::default());
        assert!(render_pie_svg(&["pie", "\"nan\": NaN", "\"inf\": inf"], &theme).is_err());
        let single = render_pie_svg(&["pie", "\"only\": 10"], &theme).expect("single slice");
        assert!(single.contains("<circle "));
        assert!(!single.contains(" A "));
    }
}
