//! `UiNode` 展示与交互控件渲染子模块（拆分自 `sdui_renderer.rs` 守 ≤ 500 行预算）。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, ElementId, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, div, px,
};
use zhuye_plugin_api::{
    UiAction, UiChartKind, UiChartSeries, UiKeyValueItem, UiSelectOption, UiTableColumn, UiTone,
};

use super::sdui_renderer::execute_ui_action;
use crate::theme::tokens::{RADIUS_SM, RADIUS_XS, ZhuyeTheme};

pub(super) fn tone_color(tone: UiTone, t: &ZhuyeTheme) -> Hsla {
    match tone {
        UiTone::Default => t.fg,
        UiTone::Muted => t.fg_3,
        UiTone::Accent => t.accent,
        UiTone::Success => t.ok,
        UiTone::Warning => t.warn,
        UiTone::Danger => t.danger,
    }
}

pub(super) fn tone_bg(tone: UiTone, t: &ZhuyeTheme) -> Hsla {
    match tone {
        UiTone::Accent => t.accent_bg,
        UiTone::Success => t.ok_bg,
        UiTone::Warning => t.warn_bg,
        UiTone::Danger => t.danger_bg,
        _ => t.fill,
    }
}

pub(super) fn render_progress_node(
    elem_id: ElementId,
    value: f32,
    label: Option<&str>,
    t: &ZhuyeTheme,
) -> AnyElement {
    let pct = value.clamp(0.0, 1.0);
    let mut el = div().id(elem_id).w_full().flex().flex_col().gap(px(4.0));
    if let Some(l) = label {
        el = el.child(
            div()
                .text_size(px(t.fs_xs))
                .text_color(t.fg_3)
                .child(l.to_string()),
        );
    }
    el.child(
        div()
            .w_full()
            .h(px(6.0))
            .rounded(px(RADIUS_XS))
            .bg(t.fill)
            .overflow_hidden()
            .child(div().h_full().w(gpui_kit::relative(pct)).bg(t.accent)),
    )
    .into_any_element()
}

pub(super) fn render_kv_list(
    elem_id: ElementId,
    items: &[UiKeyValueItem],
    t: &ZhuyeTheme,
) -> AnyElement {
    let mut el = div().id(elem_id).w_full().flex().flex_col().gap(px(4.0));
    for item in items {
        el = el.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .py(px(3.0))
                .border_b_1()
                .border_color(t.line)
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_3)
                        .child(item.key.clone()),
                )
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg)
                        .child(item.value.clone()),
                ),
        );
    }
    el.into_any_element()
}

pub(super) fn render_table_node(
    elem_id: ElementId,
    columns: &[UiTableColumn],
    rows: &[Vec<String>],
    t: &ZhuyeTheme,
) -> AnyElement {
    let mut tbl = div()
        .id(elem_id)
        .w_full()
        .rounded(px(RADIUS_SM))
        .border_1()
        .border_color(t.line)
        .overflow_hidden()
        .flex()
        .flex_col();
    let mut hdr = div()
        .flex()
        .bg(t.surface_2)
        .border_b_1()
        .border_color(t.line);
    for col in columns {
        hdr = hdr.child(
            div()
                .flex_1()
                .px(px(8.0))
                .py(px(5.0))
                .text_size(px(t.fs_xs))
                .font_weight(gpui_kit::FontWeight::MEDIUM)
                .text_color(t.fg_3)
                .child(col.label.clone()),
        );
    }
    tbl = tbl.child(hdr);
    for row in rows {
        let mut r_el = div().flex().border_b_1().border_color(t.line);
        for cell in row {
            r_el = r_el.child(
                div()
                    .flex_1()
                    .px(px(8.0))
                    .py(px(5.0))
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_2)
                    .child(cell.clone()),
            );
        }
        tbl = tbl.child(r_el);
    }
    tbl.into_any_element()
}

pub(super) fn render_chart_node(
    elem_id: ElementId,
    _kind: UiChartKind,
    title: Option<&str>,
    series: &[UiChartSeries],
    t: &ZhuyeTheme,
) -> AnyElement {
    let max_val = series
        .iter()
        .flat_map(|s| s.points.iter().map(|p| p.value.abs()))
        .fold(1.0_f64, f64::max);
    let mut card = div()
        .id(elem_id)
        .w_full()
        .p(px(10.0))
        .rounded(px(RADIUS_SM))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .flex()
        .flex_col()
        .gap(px(6.0));
    if let Some(title_text) = title {
        card = card.child(
            div()
                .text_size(px(t.fs_xs))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(t.fg)
                .child(title_text.to_string()),
        );
    }
    if let Some(first) = series.first() {
        for pt in &first.points {
            let ratio = (pt.value.abs() / max_val).clamp(0.02, 1.0) as f32;
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w(px(72.0))
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_3)
                            .child(pt.label.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h(px(10.0))
                            .rounded(px(RADIUS_XS))
                            .bg(t.fill)
                            .child(div().h_full().w(gpui_kit::relative(ratio)).bg(t.accent)),
                    )
                    .child(
                        div()
                            .w(px(48.0))
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_2)
                            .child(format!("{:.1}", pt.value)),
                    ),
            );
        }
    }
    card.into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_button_node(
    elem_id: ElementId,
    plugin_id: &str,
    view_id: &str,
    label: &str,
    primary: bool,
    danger: bool,
    disabled: bool,
    on_click: &UiAction,
    t: &ZhuyeTheme,
) -> AnyElement {
    let pid = plugin_id.to_string();
    let vid = view_id.to_string();
    let action = on_click.clone();
    let bg = if danger {
        t.danger
    } else if primary {
        t.accent
    } else {
        t.fill
    };
    let fg = if danger || primary { t.on_white } else { t.fg };
    div()
        .id(elem_id)
        .px(px(10.0))
        .py(px(5.0))
        .rounded(px(RADIUS_SM))
        .bg(bg)
        .text_size(px(t.fs_xs))
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .text_color(fg)
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            if !disabled {
                execute_ui_action(&pid, &vid, action.clone(), cx);
            }
        })
        .child(label.to_string())
        .into_any_element()
}

pub(super) fn render_toggle_node(
    elem_id: ElementId,
    plugin_id: &str,
    view_id: &str,
    label: &str,
    checked: bool,
    action_id: &str,
    t: &ZhuyeTheme,
) -> AnyElement {
    let pid = plugin_id.to_string();
    let vid = view_id.to_string();
    let aid = action_id.to_string();
    let next_val = !checked;
    div()
        .id(elem_id)
        .flex()
        .items_center()
        .gap(px(8.0))
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            execute_ui_action(
                &pid,
                &vid,
                UiAction::Emit {
                    action_id: aid.clone(),
                    payload: serde_json::json!({ "checked": next_val }),
                },
                cx,
            );
        })
        .child(
            Icon::new(if checked {
                IconName::CircleCheck
            } else {
                IconName::CircleX
            })
            .size(px(14.0))
            .text_color(if checked { t.accent } else { t.fg_4 }),
        )
        .child(
            div()
                .text_size(px(t.fs_xs))
                .text_color(t.fg_2)
                .child(label.to_string()),
        )
        .into_any_element()
}

pub(super) fn render_input_preview(
    elem_id: ElementId,
    label: Option<&str>,
    placeholder: Option<&str>,
    value: &str,
    t: &ZhuyeTheme,
) -> AnyElement {
    div()
        .id(elem_id)
        .w_full()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .text_size(px(t.fs_xs))
                .text_color(t.fg_3)
                .child(label.unwrap_or_default().to_string()),
        )
        .child(
            div()
                .w_full()
                .px(px(8.0))
                .py(px(6.0))
                .rounded(px(RADIUS_SM))
                .bg(t.surface_2)
                .border_1()
                .border_color(t.line)
                .text_size(px(t.fs_xs))
                .text_color(if value.is_empty() { t.fg_4 } else { t.fg })
                .child(if value.is_empty() {
                    placeholder.unwrap_or_default().to_string()
                } else {
                    value.to_string()
                }),
        )
        .into_any_element()
}

pub(super) struct SelectNodeProps<'a> {
    pub(super) elem_id: ElementId,
    pub(super) plugin_id: &'a str,
    pub(super) view_id: &'a str,
    pub(super) label: Option<&'a str>,
    pub(super) value: Option<&'a str>,
    pub(super) options: &'a [UiSelectOption],
    pub(super) action_id: &'a str,
}

pub(super) fn render_select_node(props: SelectNodeProps<'_>, t: &ZhuyeTheme) -> AnyElement {
    let SelectNodeProps {
        elem_id,
        plugin_id,
        view_id,
        label,
        value,
        options,
        action_id,
    } = props;
    let mut row = div().id(elem_id).w_full().flex().flex_col().gap(px(4.0));
    if let Some(l) = label {
        row = row.child(
            div()
                .text_size(px(t.fs_xs))
                .text_color(t.fg_3)
                .child(l.to_string()),
        );
    }
    let mut chips = div().flex().flex_wrap().gap(px(4.0));
    for opt in options {
        let selected = value == Some(opt.value.as_str());
        let p = plugin_id.to_string();
        let v = view_id.to_string();
        let a = action_id.to_string();
        let val = opt.value.clone();
        chips = chips.child(
            div()
                .id(ElementId::Name(
                    format!("ext-sel:{plugin_id}:{view_id}:{action_id}:{val}").into(),
                ))
                .px(px(8.0))
                .py(px(4.0))
                .rounded(px(RADIUS_XS))
                .bg(if selected { t.accent_bg } else { t.fill })
                .border_1()
                .border_color(if selected { t.accent_line } else { t.line })
                .text_size(px(t.fs_xs))
                .text_color(if selected { t.fg } else { t.fg_3 })
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    execute_ui_action(
                        &p,
                        &v,
                        UiAction::Emit {
                            action_id: a.clone(),
                            payload: serde_json::json!({ "value": val }),
                        },
                        cx,
                    );
                })
                .child(opt.label.clone()),
        );
    }
    row.child(chips).into_any_element()
}
