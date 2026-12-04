//! 右侧「添加供应商」预设卡片网格页（顶部可选广告位 + 下方全部供应商两栏卡片）。

use gpui_kit::component::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::models::{ProviderPreset, provider_presets};

use crate::i18n::{I18nState, Locale};
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::tr;
use crate::ui::settings::groups_models_list::render_promo_slots;
use crate::ui::settings::groups_section::GroupsSectionView;
use crate::ui::settings::provider_icons::render_provider_avatar;

/// 渲染「添加供应商」预设选择界面（顶部固定可选广告位，下方统一展示含智谱在内的全部预设卡片）。
pub(crate) fn render_add_provider_presets(
    this: &GroupsSectionView,
    t: &ZhuyeTheme,
    cx: &mut Context<GroupsSectionView>,
) -> impl IntoElement {
    let is_zh = cx
        .try_global::<I18nState>()
        .is_none_or(|st| st.locale == Locale::ZhCn);
    let presets = provider_presets();
    let mut ordered: Vec<&ProviderPreset> = Vec::with_capacity(presets.len());
    ordered.extend(presets.iter().filter(|p| p.is_custom));
    ordered.extend(presets.iter().filter(|p| !p.is_custom));
    let has_promo = !this.promo_slots.is_empty();

    div()
        .id("grp-presets-pane")
        .size_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        // 顶部固定区：返回条「← 添加供应商」与广告位（无广告时不占高不渲染）
        .child(
            div()
                .id("grp-preset-pinned-top")
                .flex_shrink_0()
                .px(px(22.0))
                .pt(px(22.0))
                .pb(px(12.0))
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(
                    div()
                        .id("grp-preset-back")
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.adding_provider = false;
                            cx.notify();
                        }))
                        .child(
                            gpui_kit::component::Icon::new(IconName::ArrowLeft)
                                .size(px(15.0))
                                .text_color(t.fg_2),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_md))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(t.fg)
                                .child(tr("settings.models.addProvider", cx)),
                        ),
                )
                .when(has_promo, |el| el.child(render_promo_slots(this, t, cx))),
        )
        // 下方独立可滚动列表（首项为「+ 创建自定义供应商」，包含智谱在内的全部供应商）
        .child(
            div()
                .id("grp-preset-scroll")
                .debug_selector(|| "grp-preset-scroll".into())
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .overflow_y_scrollbar()
                .px(px(22.0))
                .pt(px(6.0))
                .pb(px(22.0))
                .flex()
                .flex_col()
                .child(render_preset_group(
                    has_promo.then(|| tr("settings.models.otherSection", cx)),
                    &ordered,
                    is_zh,
                    t,
                    cx,
                )),
        )
}

fn render_preset_group(
    heading: Option<String>,
    items: &[&'static ProviderPreset],
    is_zh: bool,
    t: &ZhuyeTheme,
    cx: &mut Context<GroupsSectionView>,
) -> impl IntoElement {
    let pairs: Vec<&[&'static ProviderPreset]> = items.chunks(2).collect();

    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .when_some(heading, |el, text| {
            el.child(
                div()
                    .id("grp-preset-list-heading")
                    .debug_selector(|| "grp-preset-list-heading".into())
                    .text_size(px(t.fs_xs))
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .text_color(t.fg_3)
                    .child(text),
            )
        })
        .children(pairs.into_iter().enumerate().map(|(row_idx, chunk)| {
            div()
                .id(("preset-row", row_idx))
                .w_full()
                .flex()
                .gap(px(10.0))
                .child(render_preset_card(chunk[0], is_zh, t, cx))
                .child(if let Some(second) = chunk.get(1) {
                    render_preset_card(second, is_zh, t, cx).into_any_element()
                } else {
                    div().flex_1().into_any_element()
                })
        }))
}

fn render_preset_card(
    preset: &'static ProviderPreset,
    is_zh: bool,
    t: &ZhuyeTheme,
    cx: &mut Context<GroupsSectionView>,
) -> impl IntoElement {
    let pid = preset.id;
    let label = if preset.is_custom {
        tr("settings.models.createCustomProvider", cx)
    } else {
        preset.display_name(is_zh).to_string()
    };

    let lead_icon = if preset.is_custom {
        div()
            .w(px(24.0))
            .h(px(24.0))
            .rounded(px(RADIUS_SM))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(t.surface_2)
            .border_1()
            .border_color(t.line)
            .child(
                gpui_kit::component::Icon::new(IconName::Plus)
                    .size(px(14.0))
                    .text_color(t.fg_2),
            )
            .into_any_element()
    } else {
        render_provider_avatar(preset.icon_key, 24.0, t)
    };

    div()
        .id(ElementId::Name(format!("grp-preset-{pid}").into()))
        .debug_selector(move || format!("grp-preset-{pid}"))
        .flex_1()
        .min_w(px(0.0))
        .cursor_pointer()
        .px(px(12.0))
        .py(px(11.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .hover(|s| s.bg(t.surface_2).border_color(t.line_2))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.create_from_preset(pid, window, cx);
        }))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(lead_icon)
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(t.fs_sm))
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .text_color(t.fg)
                        .truncate()
                        .child(label),
                ),
        )
        .child(
            gpui_kit::component::Icon::new(IconName::ChevronRight)
                .size(px(14.0))
                .text_color(t.fg_4),
        )
}
