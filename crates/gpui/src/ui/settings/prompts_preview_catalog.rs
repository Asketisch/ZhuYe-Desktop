//! 设置页「内置提示词」预览左栏目录树渲染组件（默认层 + 内置厂商/模型树 + 自定义层）。

use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, Context, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled, div,
    prelude::FluentBuilder as _, px,
};

use crate::theme::tokens::{RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::primitives::{badge_pill, named_debug_selector, tr, tr_vars};
use crate::ui::settings::prompts_preview::PromptsPreviewView;

/// 渲染左栏可检索提示词目录（默认层 + 内置厂商/模型树 + 自定义层）。
pub(crate) fn render_preview_catalog_sidebar(
    view: &PromptsPreviewView,
    active_profile: &str,
    t: &ZhuyeTheme,
    cx: &mut Context<PromptsPreviewView>,
) -> AnyElement {
    let query = view.search_input.read(cx).value().trim().to_lowercase();
    let default_label = tr("settings.promptsPreview.defaultLabel", cx);
    let active_tag = tr("settings.promptsPreview.activeBadge", cx);
    let show_default = query.is_empty()
        || "default".contains(&query)
        || default_label.to_lowercase().contains(&query);

    let mut items: Vec<AnyElement> = Vec::new();
    if show_default {
        items.push(catalog_section_title(
            tr("settings.promptsPreview.sectionDefault", cx),
            t,
        ));
        items.push(catalog_leaf_row(
            "sp-item-default",
            default_label,
            view.selected_profile == "default",
            active_profile == "default",
            &active_tag,
            false,
            t,
            cx.listener(|this, _, _, cx| this.select_profile("default".to_string(), cx)),
        ));
    }

    let mut vendor_rows: Vec<AnyElement> = Vec::new();
    for group in &view.catalog.groups {
        let group_matches = query.is_empty()
            || group.label.to_lowercase().contains(&query)
            || group.id.to_lowercase().contains(&query);
        let matching_variants: Vec<_> = group
            .variants
            .iter()
            .filter(|v| {
                group_matches
                    || v.label.to_lowercase().contains(&query)
                    || v.id.to_lowercase().contains(&query)
            })
            .collect();
        if matching_variants.is_empty() {
            continue;
        }
        if group.variants.len() == 1 {
            let v = matching_variants[0];
            let label = if v.label == group.label {
                group.label.clone()
            } else {
                format!("{} · {}", group.label, v.label)
            };
            let vid = v.id.clone();
            vendor_rows.push(catalog_leaf_row(
                format!("sp-item-{}", v.id),
                label,
                view.selected_profile == v.id,
                active_profile == v.id,
                &active_tag,
                false,
                t,
                cx.listener(move |this, _, _, cx| this.select_profile(vid.clone(), cx)),
            ));
        } else {
            let expanded = !query.is_empty() || view.expanded_groups.contains(&group.id);
            let has_selected = group.variants.iter().any(|v| v.id == view.selected_profile);
            let gid = group.id.clone();
            vendor_rows.push(catalog_group_header(
                format!("sp-grp-{}", group.id),
                group.label.clone(),
                matching_variants.len(),
                expanded,
                has_selected,
                t,
                cx.listener(move |this, _, _, cx| this.toggle_group(&gid, cx)),
            ));
            if expanded {
                for v in matching_variants {
                    let vid = v.id.clone();
                    vendor_rows.push(catalog_leaf_row(
                        format!("sp-item-{}", v.id),
                        v.label.clone(),
                        view.selected_profile == v.id,
                        active_profile == v.id,
                        &active_tag,
                        true,
                        t,
                        cx.listener(move |this, _, _, cx| this.select_profile(vid.clone(), cx)),
                    ));
                }
            }
        }
    }
    if !vendor_rows.is_empty() {
        items.push(catalog_section_title(
            tr("settings.promptsPreview.sectionVendors", cx),
            t,
        ));
        items.extend(vendor_rows);
    }

    let custom: Vec<String> = view
        .custom_layers()
        .into_iter()
        .filter(|l| query.is_empty() || l.to_lowercase().contains(&query))
        .collect();
    if !custom.is_empty() {
        items.push(catalog_section_title(
            tr("settings.promptsPreview.sectionCustom", cx),
            t,
        ));
        for layer in custom {
            let layer_id = layer.clone();
            items.push(catalog_leaf_row(
                format!("sp-item-custom-{layer}"),
                layer.clone(),
                view.selected_profile == layer,
                active_profile == layer,
                &active_tag,
                false,
                t,
                cx.listener(move |this, _, _, cx| this.select_profile(layer_id.clone(), cx)),
            ));
        }
    }

    if items.is_empty() {
        items.push(
            div()
                .px(px(8.0))
                .py(px(16.0))
                .text_size(px(t.fs_xs))
                .text_color(t.fg_4)
                .child(tr("settings.promptsPreview.emptyFilter", cx))
                .into_any_element(),
        );
    }

    let model_text = if view.catalog.current_spec.is_empty() {
        tr("shell.noModel", cx)
    } else {
        view.catalog.current_spec.clone()
    };

    div()
        .id("prompts-preview-catalog")
        .debug_selector(|| "prompts-preview-catalog".into())
        .w(px(252.0))
        .flex_shrink_0()
        .h_full()
        .border_r_1()
        .border_color(t.line)
        .bg(t.surface)
        .p(px(12.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .text_size(px(t.fs_sm))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.fg)
                .child(tr("settings.promptsPreview.title", cx)),
        )
        .child(Input::new(&view.search_input).cleanable(true))
        .child(
            div()
                .px(px(6.0))
                .text_size(px(11.0))
                .text_color(t.fg_4)
                .truncate()
                .child(tr_vars(
                    "settings.promptsPreview.currentModelBar",
                    &[("model", model_text)],
                    cx,
                )),
        )
        .child(
            div()
                .id("prompts-preview-catalog-scroll")
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scrollbar()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .children(items),
        )
        .into_any_element()
}

fn catalog_section_title(label: String, t: &ZhuyeTheme) -> AnyElement {
    div()
        .px(px(6.0))
        .pt(px(8.0))
        .pb(px(2.0))
        .text_size(px(11.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.fg_4)
        .child(label)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn catalog_group_header(
    id: String,
    label: String,
    count: usize,
    expanded: bool,
    has_selected: bool,
    t: &ZhuyeTheme,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut App) + 'static,
) -> AnyElement {
    let elem_id = ElementId::from(SharedString::from(id));
    let fill = t.fill;
    named_debug_selector(
        div()
            .id(elem_id.clone())
            .w_full()
            .px(px(8.0))
            .py(px(5.0))
            .rounded(px(RADIUS_SM))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .cursor_pointer()
            .bg(if has_selected {
                t.accent_soft
            } else {
                t.surface.opacity(0.0)
            })
            .hover(move |s| s.bg(fill))
            .on_click(on_click)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .min_w(px(0.0))
                    .child(
                        Icon::new(if expanded {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .size(px(11.0))
                        .text_color(if has_selected {
                            t.accent
                        } else {
                            t.fg_4
                        }),
                    )
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if has_selected { t.accent } else { t.fg_2 })
                            .truncate()
                            .child(label),
                    ),
            )
            .child(
                div()
                    .px(px(5.0))
                    .py(px(1.0))
                    .rounded(px(RADIUS_XS))
                    .bg(t.fill)
                    .text_size(px(10.0))
                    .text_color(t.fg_4)
                    .child(count.to_string()),
            ),
        &elem_id,
    )
    .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn catalog_leaf_row(
    id: impl Into<String>,
    label: String,
    selected: bool,
    active: bool,
    active_tag: &str,
    indented: bool,
    t: &ZhuyeTheme,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut App) + 'static,
) -> AnyElement {
    let elem_id = ElementId::from(SharedString::from(id.into()));
    let fill = t.fill;
    named_debug_selector(
        div()
            .id(elem_id.clone())
            .w_full()
            .pl(px(if indented { 22.0 } else { 8.0 }))
            .pr(px(8.0))
            .py(px(5.0))
            .rounded(px(RADIUS_SM))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .cursor_pointer()
            .bg(if selected {
                t.accent_bg
            } else {
                t.surface.opacity(0.0)
            })
            .border_1()
            .border_color(if selected {
                t.accent_line
            } else {
                t.surface.opacity(0.0)
            })
            .hover(move |s| if selected { s } else { s.bg(fill) })
            .on_click(on_click)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .text_size(px(t.fs_xs))
                    .font_weight(if selected {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if selected { t.accent } else { t.fg_2 })
                    .truncate()
                    .child(label),
            )
            .when(active, |row| {
                row.child(badge_pill(active_tag, t.ok_bg, t.ok, t))
            }),
        &elem_id,
    )
    .into_any_element()
}
