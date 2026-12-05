//! Composer 提示词选择器弹出列表视图（一级厂商树在左，二级模型提示词在右）。

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, Entity, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled, div, prelude::FluentBuilder as _, px,
};
use zhuye_protocol::{PromptGroup, PromptSelection};

use crate::stores::AgentStoreHandle;
use crate::theme::tokens::{RADIUS_MD, RADIUS_XS, ZhuyeTheme};
use crate::ui::input::pickers::ComposerPickersState;
use crate::ui::input::prompt_picker_state::{
    apply_prompt_pick, current_prompt_selection, effective_prompt_catalog, extra_prompt_layers,
    find_variant_label,
};
use crate::ui::primitives::{tr, tr_vars};

/// 渲染提示词二级级联弹出面板（左侧一级分类与厂商列表，右侧展开选中厂商的二级模型列表）。
pub(crate) fn render_prompt_cascading_popup(
    pickers: &Entity<ComposerPickersState>,
    t: &ZhuyeTheme,
    cx: &App,
) -> AnyElement {
    let st = pickers.read(cx);
    let sid = cx
        .try_global::<AgentStoreHandle>()
        .and_then(|h| h.0.read(cx).state().loaded_session_id().map(str::to_owned));
    let sel = current_prompt_selection(st, cx);
    let (groups, available, fallback_reason) = effective_prompt_catalog(st, cx);
    let level1_rows = build_prompt_level1_rows(
        pickers,
        sid.as_deref(),
        &sel,
        &groups,
        &available,
        fallback_reason.as_deref(),
        t,
        cx,
    );

    let level2_pane = st.active_prompt_group.as_deref().and_then(|gid| {
        let group = groups
            .iter()
            .find(|g| g.id == gid && g.variants.len() > 1)?;
        Some(build_prompt_level2_pane(
            pickers,
            sid.as_deref(),
            &sel,
            group,
            t,
        ))
    });

    let level1_pane = cascading_pane("prompt-level1-pane", 240.0, 280.0, level1_rows, t);

    div()
        .id("composer-picker-popup")
        .debug_selector(|| "composer-picker-popup".into())
        .flex()
        .flex_row()
        .items_end()
        .gap(px(6.0))
        .child(level1_pane)
        .when_some(level2_pane, |row, pane| row.child(pane))
        .into_any_element()
}

fn cascading_pane(
    id: &'static str,
    min_w: f32,
    max_w: f32,
    children: Vec<AnyElement>,
    t: &ZhuyeTheme,
) -> AnyElement {
    // 显式为每个级联面板分配独立的 Scrollable ID，避免共享同调用点 CodeLocation
    // 导致左/右两栏共用同一个 ScrollHandle 并在重绘时把滚动偏移相互钳位回弹。
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .min_w(px(min_w))
        .max_w(px(max_w))
        .max_h(px(360.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface_2)
        .border_1()
        .border_color(t.line_2)
        .shadow_md()
        .overflow_hidden()
        .child(
            div()
                .w_full()
                .max_h(px(358.0))
                .overflow_y_scrollbar()
                .id(SharedString::from(format!("{id}-scroll")))
                .p(px(4.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .children(children),
        )
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn build_prompt_level1_rows(
    pickers: &Entity<ComposerPickersState>,
    sid: Option<&str>,
    sel: &PromptSelection,
    groups: &[PromptGroup],
    available: &[String],
    fallback_reason: Option<&str>,
    t: &ZhuyeTheme,
    cx: &App,
) -> Vec<AnyElement> {
    let st = pickers.read(cx);
    let extra = extra_prompt_layers(available, groups);
    let auto_hint = match (&st.auto_prompt_preview, fallback_reason) {
        (Some(matched), _) => Some(
            find_variant_label(groups, matched)
                .map(|(g, v)| format!("{g} · {v}"))
                .unwrap_or_else(|| matched.clone()),
        ),
        (None, Some(reason)) => Some(reason.to_string()),
        (None, None) => None,
    };

    let current_summary = match sel {
        PromptSelection::Default => tr("composer.controls.prompt.follow", cx),
        PromptSelection::Auto => match &auto_hint {
            Some(h) => format!("{} ({h})", tr("composer.controls.prompt.auto", cx)),
            None => tr("composer.controls.prompt.auto", cx),
        },
        PromptSelection::Manual { profile } => find_variant_label(groups, profile)
            .map(|(g, v)| format!("{g} · {v}"))
            .unwrap_or_else(|| profile.clone()),
    };

    let sid_owned = sid.map(str::to_string);
    let mut rows = Vec::new();
    rows.push(
        div()
            .px(px(8.0))
            .py(px(4.0))
            .text_size(px(t.fs_xs))
            .text_color(t.fg_3)
            .child(tr_vars(
                "composer.controls.prompt.current",
                &[("label", current_summary)],
                cx,
            ))
            .into_any_element(),
    );
    rows.push(section_heading(
        tr("composer.controls.prompt.sectionAuto", cx),
        t,
    ));
    rows.push(prompt_choice_row(
        "pr-default".to_string(),
        tr("composer.controls.prompt.follow", cx),
        Some(tr("composer.controls.prompt.followHint", cx)),
        *sel == PromptSelection::Default,
        t,
        {
            let ent = pickers.clone();
            let sid_c = sid_owned.clone();
            move |cx| apply_prompt_pick(sid_c.as_deref(), PromptSelection::Default, &ent, cx)
        },
    ));
    rows.push(prompt_choice_row(
        "pr-auto".to_string(),
        tr("composer.controls.prompt.auto", cx),
        auto_hint,
        *sel == PromptSelection::Auto,
        t,
        {
            let ent = pickers.clone();
            let sid_c = sid_owned.clone();
            move |cx| apply_prompt_pick(sid_c.as_deref(), PromptSelection::Auto, &ent, cx)
        },
    ));

    if !groups.is_empty() {
        rows.push(separator(t));
        rows.push(section_heading(
            tr("composer.controls.prompt.sectionVendors", cx),
            t,
        ));
        for group in groups {
            if group.variants.len() > 1 {
                let is_active = st.active_prompt_group.as_deref() == Some(group.id.as_str());
                let has_selected = matches!(
                    sel,
                    PromptSelection::Manual { profile }
                        if group.variants.iter().any(|v| v.id == *profile)
                );
                let gid = group.id.clone();
                let ent_c = pickers.clone();
                rows.push(vendor_group_row(
                    group.id.clone(),
                    group.label.clone(),
                    group.variants.len(),
                    is_active,
                    has_selected,
                    t,
                    move |cx| ent_c.update(cx, |s, cx| s.select_prompt_group(&gid, cx)),
                ));
            } else if let Some(variant) = group.variants.first() {
                let is_selected = matches!(
                    sel,
                    PromptSelection::Manual { profile } if profile == &variant.id
                );
                let label = if variant.label == group.label {
                    group.label.clone()
                } else {
                    format!("{} · {}", group.label, variant.label)
                };
                let vid = variant.id.clone();
                let ent_c = pickers.clone();
                let sid_c = sid_owned.clone();
                rows.push(prompt_choice_row(
                    format!("pr-leaf-{}", group.id),
                    label,
                    None,
                    is_selected,
                    t,
                    move |cx| {
                        apply_prompt_pick(
                            sid_c.as_deref(),
                            PromptSelection::Manual {
                                profile: vid.clone(),
                            },
                            &ent_c,
                            cx,
                        );
                    },
                ));
            }
        }
    }

    if !extra.is_empty() {
        rows.push(separator(t));
        rows.push(section_heading(
            tr("composer.controls.prompt.sectionCustom", cx),
            t,
        ));
        for layer in extra {
            let is_selected = matches!(
                sel,
                PromptSelection::Manual { profile } if profile == &layer
            );
            let layer_c = layer.clone();
            let ent_c = pickers.clone();
            let sid_c = sid_owned.clone();
            rows.push(prompt_choice_row(
                format!("pr-layer-{layer}"),
                layer,
                None,
                is_selected,
                t,
                move |cx| {
                    apply_prompt_pick(
                        sid_c.as_deref(),
                        PromptSelection::Manual {
                            profile: layer_c.clone(),
                        },
                        &ent_c,
                        cx,
                    );
                },
            ));
        }
    }

    rows
}

fn build_prompt_level2_pane(
    pickers: &Entity<ComposerPickersState>,
    sid: Option<&str>,
    sel: &PromptSelection,
    group: &PromptGroup,
    t: &ZhuyeTheme,
) -> AnyElement {
    let sid_owned = sid.map(str::to_string);
    let mut rows = vec![section_heading(group.label.clone(), t), separator(t)];
    rows.extend(group.variants.iter().map(|variant| {
        let is_selected = matches!(
            sel,
            PromptSelection::Manual { profile } if profile == &variant.id
        );
        let vid = variant.id.clone();
        let ent_c = pickers.clone();
        let sid_c = sid_owned.clone();
        prompt_choice_row(
            format!("pr-var-{}", variant.id),
            variant.label.clone(),
            None,
            is_selected,
            t,
            move |cx| {
                let p = PromptSelection::Manual {
                    profile: vid.clone(),
                };
                apply_prompt_pick(sid_c.as_deref(), p, &ent_c, cx);
            },
        )
    }));
    cascading_pane("prompt-level2-pane", 196.0, 260.0, rows, t)
}

fn section_heading(label: String, t: &ZhuyeTheme) -> AnyElement {
    div()
        .px(px(8.0))
        .pt(px(4.0))
        .pb(px(2.0))
        .text_size(px(11.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.fg_4)
        .child(label)
        .into_any_element()
}

fn separator(t: &ZhuyeTheme) -> AnyElement {
    div()
        .h(px(1.0))
        .w_full()
        .my(px(3.0))
        .bg(t.line)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn vendor_group_row<F>(
    id: String,
    label: String,
    count: usize,
    is_active: bool,
    has_selected: bool,
    t: &ZhuyeTheme,
    on_activate: F,
) -> AnyElement
where
    F: Fn(&mut App) + Clone + 'static,
{
    let hover = t.fill;
    let sel_id = SharedString::from(format!("pr-group-{id}"));
    let on_hover_cb = on_activate.clone();
    let active_color = if has_selected || is_active {
        t.accent
    } else {
        t.fg_2
    };
    let chevron_color = if has_selected || is_active {
        t.accent
    } else {
        t.fg_4
    };
    let row_bg = if has_selected {
        t.accent_soft
    } else if is_active {
        t.fill
    } else {
        t.surface_2.opacity(0.0)
    };
    div()
        .id(sel_id.clone())
        .debug_selector(move || sel_id.to_string())
        .px(px(8.0))
        .py(px(5.0))
        .rounded(px(RADIUS_XS))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .cursor_pointer()
        .bg(row_bg)
        .hover(move |s| s.bg(hover))
        .on_hover(move |hovered, _, cx| {
            if *hovered {
                on_hover_cb(cx);
            }
        })
        .on_click(move |_, _, cx| on_activate(cx))
        .child(
            div()
                .text_size(px(t.fs_xs))
                .font_weight(FontWeight::MEDIUM)
                .text_color(active_color)
                .child(label),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .when(has_selected, |row| {
                    row.child(
                        Icon::new(IconName::Check)
                            .size(px(11.0))
                            .text_color(t.accent),
                    )
                })
                .child(
                    div()
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded(px(RADIUS_XS))
                        .bg(t.fill)
                        .text_size(px(10.0))
                        .text_color(t.fg_4)
                        .child(count.to_string()),
                )
                .child(
                    Icon::new(IconName::ChevronRight)
                        .size(px(11.0))
                        .text_color(chevron_color),
                ),
        )
        .into_any_element()
}

fn prompt_choice_row<F>(
    id: String,
    label: String,
    sublabel: Option<String>,
    selected: bool,
    t: &ZhuyeTheme,
    on_click: F,
) -> AnyElement
where
    F: Fn(&mut App) + 'static,
{
    let hover = t.fill;
    let sel_id = SharedString::from(id);
    div()
        .id(sel_id.clone())
        .debug_selector(move || sel_id.to_string())
        .px(px(8.0))
        .py(px(5.0))
        .rounded(px(RADIUS_XS))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .cursor_pointer()
        .bg(if selected {
            t.accent_soft
        } else {
            t.surface_2.opacity(0.0)
        })
        .hover(move |s| s.bg(hover))
        .on_click(move |_, _, cx| on_click(cx))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(1.0))
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .font_weight(if selected {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if selected { t.accent } else { t.fg_2 })
                        .child(label),
                )
                .when_some(sublabel, |col, sub| {
                    col.child(div().text_size(px(11.0)).text_color(t.fg_4).child(sub))
                }),
        )
        .when(selected, |row| {
            row.child(
                Icon::new(IconName::Check)
                    .size(px(12.0))
                    .text_color(t.accent),
            )
        })
        .into_any_element()
}
