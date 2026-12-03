//! 右侧详情视图中的顶部广告位与独立可滚动「模型列表」卡片。

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{IconName, Sizable as _};
use gpui_kit::{
    App, Context, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::models::{ConfiguredModelEntry, format_window_badge};

use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::primitives::{tr, tr_vars};
use crate::ui::settings::groups_section::{GroupsSectionView, ModelTestStatus};
use crate::ui::settings::model_dialog::open_model_editor_dialog_with_provider;
use crate::ui::settings::provider_icons::{render_provider_avatar, ui_icon_pencil, ui_icon_unplug};

/// 渲染固定在顶部区域、不随下方模型列表滚动的供应商广告位条目（无条目时保持零占高）。
pub(crate) fn render_promo_slots(
    this: &GroupsSectionView,
    t: &ZhuyeTheme,
    cx: &mut Context<GroupsSectionView>,
) -> impl IntoElement {
    let slots = this.promo_slots.clone();
    div()
        .id("grp-top-promo-slot")
        .debug_selector(|| "grp-top-promo-slot".into())
        .flex_shrink_0()
        .when(!slots.is_empty(), |el| {
            el.flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.fg_3)
                        .child(tr("settings.models.promoSectionLabel", cx)),
                )
                .child(div().flex().flex_wrap().gap(px(8.0)).children(
                    slots.into_iter().enumerate().map(|(idx, slot)| {
                        let slot_click = slot.clone();
                        let badge = slot.badge.clone();
                        div()
                            .id(("grp-promo-card", idx))
                            .debug_selector(move || format!("grp-promo-card-{idx}"))
                            .flex_1()
                            .min_w(px(220.0))
                            .cursor_pointer()
                            .px(px(12.0))
                            .py(px(9.0))
                            .rounded(px(RADIUS_MD))
                            .bg(t.surface)
                            .border_1()
                            .border_color(t.accent_line)
                            .hover(|s| s.bg(t.surface_2))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_promo_slot(&slot_click, window, cx);
                            }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(render_provider_avatar(&slot.icon_key, 22.0, t))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .child(
                                                        div()
                                                            .text_size(px(t.fs_sm))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(t.fg)
                                                            .truncate()
                                                            .child(slot.title),
                                                    )
                                                    .when(!badge.trim().is_empty(), |b| {
                                                        b.child(status_pill(
                                                            badge,
                                                            t.accent_bg,
                                                            t.accent,
                                                            t,
                                                        ))
                                                    }),
                                            )
                                            .when(!slot.subtitle.trim().is_empty(), |sub| {
                                                sub.child(
                                                    div()
                                                        .text_size(px(t.fs_xs))
                                                        .text_color(t.fg_3)
                                                        .truncate()
                                                        .child(slot.subtitle),
                                                )
                                            }),
                                    ),
                            )
                            .child(
                                gpui_kit::component::Icon::new(IconName::ChevronRight)
                                    .size(px(14.0))
                                    .text_color(t.fg_3),
                            )
                    }),
                ))
        })
}

/// 渲染独立可垂直滚动的「模型列表」边框卡片（行数少量时紧贴内容，溢出时仅内部滚动）。
pub(crate) fn render_models_list_card(
    this: &GroupsSectionView,
    gid: &str,
    models: &[ConfiguredModelEntry],
    provider_enabled: bool,
    t: &ZhuyeTheme,
    cx: &mut Context<GroupsSectionView>,
) -> impl IntoElement {
    if models.is_empty() {
        return div()
            .w_full()
            .px(px(16.0))
            .py(px(22.0))
            .rounded(px(RADIUS_MD))
            .border_1()
            .border_color(t.line)
            .bg(t.surface)
            .text_size(px(t.fs_xs))
            .text_color(t.fg_3)
            .child(tr("settings.models.noModelsYet", cx))
            .into_any_element();
    }

    let weak_view = cx.entity().downgrade();
    let provider_ctx = this.current_provider_ctx(cx);
    div()
        .w_full()
        .max_h_full()
        .rounded(px(RADIUS_MD))
        .border_1()
        .border_color(t.line)
        .bg(t.surface)
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(
            div()
                .id("grp-models-scroll")
                .debug_selector(|| "grp-models-scroll".into())
                .w_full()
                .h_auto()
                .max_h_full()
                .overflow_y_scrollbar()
                .flex()
                .flex_col()
                .children(models.iter().enumerate().map(|(idx, entry)| {
                    let model_id = entry.id.clone();
                    let model_for_test = model_id.clone();
                    let model_for_del = model_id.clone();
                    let model_for_sw = model_id.clone();
                    let entry_clone = entry.clone();
                    let gid_edit = gid.to_string();
                    let view_edit = weak_view.clone();
                    let ctx_edit = provider_ctx.clone();

                    let cw_badge = format_window_badge(entry.context_window);
                    let show_vision = entry.input.image;
                    let active_row = entry.enabled && provider_enabled;
                    let test_status = this
                        .model_test_status
                        .get(&(gid.to_string(), model_id.clone()));

                    div()
                        .id(("grp-model-row", idx))
                        .debug_selector(move || format!("grp-model-row-{idx}"))
                        .when(idx > 0, |el| el.border_t_1().border_color(t.line))
                        .px(px(14.0))
                        .py(px(10.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(px(t.fs_sm))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if active_row { t.fg } else { t.fg_3 })
                                        .truncate()
                                        .child(model_id),
                                )
                                .when_some(cw_badge, |el, badge| el.child(meta_tag(badge, t)))
                                .when(show_vision, |el| {
                                    el.child(meta_tag(tr("settings.models.visionBadge", cx), t))
                                })
                                .when_some(test_status.cloned(), |el, st| {
                                    el.child(render_model_test_chip(st, t, cx))
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    Button::new(("grp-m-test", idx))
                                        .ghost()
                                        .xsmall()
                                        .icon(ui_icon_unplug())
                                        .tooltip(tr("settings.models.testConnTooltip", cx))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.test_single_model(&model_for_test, cx);
                                        })),
                                )
                                .child(
                                    Button::new(("grp-m-edit", idx))
                                        .ghost()
                                        .xsmall()
                                        .icon(ui_icon_pencil())
                                        .tooltip(tr("settings.models.editModelTooltip", cx))
                                        .on_click(move |_, window, cx| {
                                            open_model_editor_dialog_with_provider(
                                                view_edit.clone(),
                                                gid_edit.clone(),
                                                Some(entry_clone.clone()),
                                                Some(ctx_edit.clone()),
                                                window,
                                                cx,
                                            );
                                        }),
                                )
                                .child(
                                    Button::new(("grp-m-del", idx))
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::Delete)
                                        .tooltip(tr("settings.models.deleteModelTooltip", cx))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.delete_model_entry(&model_for_del, cx);
                                        })),
                                )
                                .child(
                                    div().pl(px(4.0)).child(
                                        Switch::new(("grp-m-sw", idx))
                                            .checked(entry.enabled)
                                            .on_change(cx.listener(move |this, next, _, cx| {
                                                this.toggle_model_enabled(&model_for_sw, *next, cx);
                                            })),
                                    ),
                                ),
                        )
                })),
        )
        .into_any_element()
}

fn render_model_test_chip(status: ModelTestStatus, t: &ZhuyeTheme, cx: &App) -> impl IntoElement {
    match status {
        ModelTestStatus::Testing => {
            status_pill(tr("settings.groups.testing", cx), t.fill, t.fg_3, t)
        }
        ModelTestStatus::Ok(reply) => {
            let short: String = reply.chars().take(18).collect();
            status_pill(
                tr_vars("settings.models.testSuccess", &[("reply", short)], cx),
                t.ok_bg,
                t.ok,
                t,
            )
        }
        ModelTestStatus::Err(err) => {
            let short: String = err.chars().take(24).collect();
            status_pill(short, t.danger_bg, t.danger, t)
        }
    }
}

fn meta_tag(text: String, t: &ZhuyeTheme) -> impl IntoElement {
    div()
        .px(px(6.0))
        .py(px(1.0))
        .rounded(px(RADIUS_XS))
        .bg(t.fill)
        .border_1()
        .border_color(t.line)
        .text_size(px(t.fs_xs))
        .text_color(t.fg_3)
        .child(text)
}

/// 紧凑语义徽章，供详情页头、广告位与测试回执复用。
pub(crate) fn status_pill(text: String, bg: Hsla, fg: Hsla, t: &ZhuyeTheme) -> impl IntoElement {
    div()
        .px(px(7.0))
        .py(px(2.0))
        .rounded(px(RADIUS_SM))
        .bg(bg)
        .text_size(px(t.fs_xs))
        .text_color(fg)
        .child(text)
}
