//! 右侧「添加供应商」预设卡片网格页（对齐设计稿图 2）。

use gpui_kit::component::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};
use zhuye_desktop_host::services::models::{PresetCategory, ProviderPreset, provider_presets};

use crate::i18n::{I18nState, Locale};
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::tr;
use crate::ui::settings::groups_section::GroupsSectionView;
use crate::ui::settings::provider_icons::render_provider_avatar;

/// 渲染「添加供应商」预设选择界面（智谱 4 项 + 其他 31 项两栏卡片）。
pub(crate) fn render_add_provider_presets(
    t: &ZhuyeTheme,
    cx: &mut Context<GroupsSectionView>,
) -> impl IntoElement {
    let is_zh = cx
        .try_global::<I18nState>()
        .is_none_or(|st| st.locale == Locale::ZhCn);
    let presets = provider_presets();
    let zhipu: Vec<&ProviderPreset> = presets
        .iter()
        .filter(|p| p.category == PresetCategory::Zhipu)
        .collect();
    let other: Vec<&ProviderPreset> = presets
        .iter()
        .filter(|p| p.category == PresetCategory::Other)
        .collect();

    div().size_full().flex().flex_col().overflow_hidden().child(
        div()
            .id("grp-preset-scroll")
            .flex_1()
            .overflow_y_scrollbar()
            .p(px(22.0))
            .flex()
            .flex_col()
            .gap(px(18.0))
            // 顶部返回条「← 添加供应商」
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
            // 分组一：智谱
            .child(render_preset_group(
                tr("settings.models.zhipuSection", cx),
                &zhipu,
                is_zh,
                t,
                cx,
            ))
            // 分组二：其他（首项为「+ 创建自定义供应商」）
            .child(render_preset_group(
                tr("settings.models.otherSection", cx),
                &other,
                is_zh,
                t,
                cx,
            )),
    )
}

fn render_preset_group(
    heading: String,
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
        .child(
            div()
                .text_size(px(t.fs_xs))
                .font_weight(gpui_kit::FontWeight::MEDIUM)
                .text_color(t.fg_3)
                .child(heading),
        )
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
