//! 设置页「内置提示词」预览右栏详情头部与空态提示渲染组件。

use gpui_kit::{
    AnyElement, App, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, div, prelude::FluentBuilder as _, px,
};

use crate::theme::tokens::{RADIUS_MD, ZhuyeTheme};
use crate::ui::primitives::{badge_pill, pill_btn, tr, tr_vars};
use crate::ui::settings::prompts_preview::PromptsPreviewView;

/// 渲染右栏头部信息（方案名称、ID、叠加链、段落/字数统计及筛选与复制工具栏）。
pub(crate) fn render_preview_detail_header(
    view: &PromptsPreviewView,
    active_profile: &str,
    t: &ZhuyeTheme,
    cx: &mut Context<PromptsPreviewView>,
) -> AnyElement {
    let preview = view.preview.as_ref();
    let profile_id = preview
        .map(|p| p.profile.as_str())
        .unwrap_or(view.selected_profile.as_str());
    let is_default = profile_id == "default";
    let title = if is_default {
        tr("settings.promptsPreview.defaultLabel", cx)
    } else {
        preview
            .map(|p| p.label.clone())
            .unwrap_or_else(|| profile_id.to_string())
    };
    let is_builtin = preview.is_none_or(|p| p.is_builtin);
    let is_active = profile_id == active_profile;
    let chain = preview
        .map(|p| p.layer_chain.join(" → "))
        .unwrap_or_else(|| "default".to_string());
    let stats = tr_vars(
        "settings.promptsPreview.stats",
        &[
            ("sections", view.visible_sections.to_string()),
            ("chars", view.visible_chars.to_string()),
        ],
        cx,
    );

    div()
        .id("prompts-preview-header")
        .debug_selector(|| "prompts-preview-header".into())
        .w_full()
        .px(px(20.0))
        .py(px(14.0))
        .border_b_1()
        .border_color(t.line)
        .bg(t.surface)
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .min_w(px(0.0))
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(t.fs_md))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.fg)
                                .child(title),
                        )
                        .child(badge_pill(profile_id, t.fill, t.fg_3, t))
                        .child(badge_pill(
                            tr(
                                if is_builtin {
                                    "settings.promptsPreview.builtinBadge"
                                } else {
                                    "settings.promptsPreview.customBadge"
                                },
                                cx,
                            ),
                            t.surface_2,
                            t.fg_3,
                            t,
                        ))
                        .when(is_active, |row| {
                            row.child(badge_pill(
                                tr("settings.promptsPreview.activeBadge", cx),
                                t.accent_bg,
                                t.accent,
                                t,
                            ))
                        }),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            pill_btn("sp-refresh", tr("common.refresh", cx), false, t)
                                .on_click(cx.listener(|this, _, _, cx| this.reload_catalog(cx))),
                        )
                        .child(
                            pill_btn(
                                "sp-copy",
                                tr("settings.promptsPreview.copyBtn", cx),
                                true,
                                t,
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.copy_current_prompt(cx))),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .flex_wrap()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(10.0))
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_4)
                        .child(tr_vars(
                            "settings.promptsPreview.layerChain",
                            &[("chain", chain)],
                            cx,
                        ))
                        .child(stats),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .when(!is_default, |row| {
                            row.child(
                                pill_btn(
                                    "sp-mode-overrides",
                                    tr("settings.promptsPreview.modeOverrides", cx),
                                    !view.show_inherited,
                                    t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.set_show_inherited(false, cx);
                                    },
                                )),
                            )
                            .child(
                                pill_btn(
                                    "sp-mode-merged",
                                    tr("settings.promptsPreview.modeMerged", cx),
                                    view.show_inherited,
                                    t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.set_show_inherited(true, cx);
                                    },
                                )),
                            )
                        })
                        .child(
                            pill_btn(
                                "sp-toggle-tools",
                                tr("settings.promptsPreview.includeTools", cx),
                                view.include_tools,
                                t,
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_include_tools(cx))),
                        ),
                ),
        )
        .into_any_element()
}

/// 当当前筛选模式下无可见段落时展示引导提示。
pub(crate) fn render_preview_empty_notice(t: &ZhuyeTheme, cx: &App) -> AnyElement {
    div()
        .id("prompts-preview-empty")
        .debug_selector(|| "prompts-preview-empty".into())
        .p(px(14.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .text_size(px(t.fs_sm))
        .text_color(t.fg_3)
        .child(tr("settings.promptsPreview.noOverrides", cx))
        .into_any_element()
}
