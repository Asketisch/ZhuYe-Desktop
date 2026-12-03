//! 「添加模型 / 编辑模型」弹窗的高级配置分段（输入类型 / 模型能力 / 推理等级 / 推理参数映射）。

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Disableable as _, IconName, Sizable as _};
use gpui_kit::{
    App, Entity, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, px,
};

use super::state::{ALL_EFFORT_TIERS, DialogSnapshot, ModelDialogState};
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::tr;
use crate::ui::settings::provider_icons::{ui_icon_help, ui_icon_lock};

pub(super) fn render_advanced_section(
    state: &Entity<ModelDialogState>,
    s: &DialogSnapshot,
    in_effort_mapping: &Entity<TextareaState>,
    t: &ZhuyeTheme,
    cx: &App,
) -> impl IntoElement {
    let st_img = state.clone();
    let st_vid = state.clone();
    let st_pdf = state.clone();
    let st_struct = state.clone();
    let st_web = state.clone();
    let st_sys = state.clone();
    let st_add_eff = state.clone();
    let available_efforts: Vec<&'static str> = ALL_EFFORT_TIERS
        .iter()
        .copied()
        .filter(|tier| !s.effort_levels.iter().any(|x| x == tier))
        .collect();

    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        // 输入类型（文本锁定 + 图片/视频/PDF）
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(label_with_help(
                    "dlg-input-help",
                    tr("settings.models.inputTypes", cx),
                    tr("settings.models.inputTypesHelp", cx),
                    t,
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .px(px(10.0))
                                .py(px(6.0))
                                .rounded(px(RADIUS_MD))
                                .bg(t.surface_2)
                                .border_1()
                                .border_color(t.line)
                                .child(
                                    Checkbox::new("dlg-in-text")
                                        .checked(true)
                                        .disabled(true)
                                        .label(tr("settings.models.inputText", cx)),
                                )
                                .child(ui_icon_lock().size(px(12.0)).text_color(t.fg_4)),
                        )
                        .child(check_pill(
                            "dlg-in-image",
                            tr("settings.models.inputImage", cx),
                            s.input_image,
                            t,
                            move |next, _, cx| {
                                st_img.update(cx, |this, cx| {
                                    this.input_image = *next;
                                    cx.notify();
                                });
                            },
                        ))
                        .child(check_pill(
                            "dlg-in-video",
                            tr("settings.models.inputVideo", cx),
                            s.input_video,
                            t,
                            move |next, _, cx| {
                                st_vid.update(cx, |this, cx| {
                                    this.input_video = *next;
                                    cx.notify();
                                });
                            },
                        ))
                        .child(check_pill(
                            "dlg-in-pdf",
                            tr("settings.models.inputPdf", cx),
                            s.input_pdf,
                            t,
                            move |next, _, cx| {
                                st_pdf.update(cx, |this, cx| {
                                    this.input_pdf = *next;
                                    cx.notify();
                                });
                            },
                        )),
                ),
        )
        // 模型能力
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(label_with_help(
                    "dlg-cap-help",
                    tr("settings.models.capabilities", cx),
                    tr("settings.models.capabilitiesHelp", cx),
                    t,
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(check_pill(
                            "dlg-cap-struct",
                            tr("settings.models.capStructuredOutput", cx),
                            s.cap_structured_output,
                            t,
                            move |next, _, cx| {
                                st_struct.update(cx, |this, cx| {
                                    this.cap_structured_output = *next;
                                    cx.notify();
                                });
                            },
                        ))
                        .child(check_pill(
                            "dlg-cap-web",
                            tr("settings.models.capWebSearch", cx),
                            s.cap_web_search,
                            t,
                            move |next, _, cx| {
                                st_web.update(cx, |this, cx| {
                                    this.cap_web_search = *next;
                                    cx.notify();
                                });
                            },
                        ))
                        .child(check_pill(
                            "dlg-cap-sys",
                            tr("settings.models.capSystemInConversation", cx),
                            s.cap_system_in_conv,
                            t,
                            move |next, _, cx| {
                                st_sys.update(cx, |this, cx| {
                                    this.cap_system_in_conv = *next;
                                    cx.notify();
                                });
                            },
                        )),
                ),
        )
        // 推理等级（从低到高）
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(label_with_help(
                    "dlg-eff-help",
                    tr("settings.models.effortLevels", cx),
                    tr("settings.models.effortLevelsHelp", cx),
                    t,
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .children(s.effort_levels.iter().enumerate().map(|(idx, lvl)| {
                            let st_rm = state.clone();
                            let level_name = lvl.clone();
                            div()
                                .id(("dlg-eff-chip", idx))
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(RADIUS_SM))
                                .bg(t.surface_2)
                                .border_1()
                                .border_color(t.line)
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg)
                                .child(level_name.clone())
                                .child(
                                    div()
                                        .id(("dlg-eff-rm", idx))
                                        .cursor_pointer()
                                        .text_color(t.fg_3)
                                        .hover(|s| s.text_color(t.danger))
                                        .on_click(move |_, _, cx| {
                                            st_rm.update(cx, |this, cx| {
                                                this.effort_levels.retain(|x| x != &level_name);
                                                cx.notify();
                                            });
                                        })
                                        .child("×"),
                                )
                        }))
                        .when(!available_efforts.is_empty(), |el| {
                            el.child(
                                Popover::new("dlg-eff-add-pop")
                                    .trigger(
                                        Button::new("dlg-eff-add-btn")
                                            .outline()
                                            .small()
                                            .icon(IconName::Plus),
                                    )
                                    .content(move |_, _, pop_cx| {
                                        let weak_pop = pop_cx.entity().downgrade();
                                        let items = available_efforts.clone();
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .min_w(px(120.0))
                                            .children(items.into_iter().enumerate().map(
                                                |(tier_idx, tier)| {
                                                    let st_pick = st_add_eff.clone();
                                                    let wp = weak_pop.clone();
                                                    Button::new(("dlg-eff-pick", tier_idx))
                                                        .ghost()
                                                        .small()
                                                        .w_full()
                                                        .label(tier)
                                                        .on_click(move |_, window, cx| {
                                                            st_pick.update(cx, |this, cx| {
                                                                if !this
                                                                    .effort_levels
                                                                    .iter()
                                                                    .any(|x| x == tier)
                                                                {
                                                                    this.effort_levels
                                                                        .push(tier.to_string());
                                                                }
                                                                cx.notify();
                                                            });
                                                            let _ = wp.update(cx, |p, cx| {
                                                                p.dismiss(window, cx);
                                                            });
                                                        })
                                                },
                                            ))
                                    }),
                            )
                        }),
                ),
        )
        // 推理参数映射
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(label_with_help(
                    "dlg-map-help",
                    tr("settings.models.effortParamMapping", cx),
                    tr("settings.models.effortParamMappingHelp", cx),
                    t,
                ))
                .child(Textarea::new(in_effort_mapping).h(px(108.0))),
        )
}

fn check_pill(
    id: &'static str,
    label: String,
    checked: bool,
    t: &ZhuyeTheme,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .child(
            Checkbox::new(id)
                .checked(checked)
                .label(label)
                .on_change(on_change),
        )
}

pub(super) fn label_with_help(
    id: &'static str,
    title: String,
    help_text: String,
    t: &ZhuyeTheme,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(t.fs_sm))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.fg)
                .child(title),
        )
        .child(
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(ui_icon_help())
                .tooltip(help_text),
        )
}
