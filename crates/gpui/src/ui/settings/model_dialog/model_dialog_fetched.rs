//! 「添加模型 / 编辑模型」弹窗内的提供方远端模型选择子视图。

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    App, Entity, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::models::format_window_badge;

use super::state::{DialogSnapshot, ModelDialogState};
use crate::theme::tokens::{RADIUS_MD, RADIUS_XS, ZhuyeTheme};
use crate::ui::primitives::{tr, tr_vars};

/// 渲染提供方远端模型筛选输入框与可选模型列表，点击任一行即自动回填默认参数。
pub(super) fn render_fetched_models_picker(
    state: &Entity<ModelDialogState>,
    s: &DialogSnapshot,
    in_model_filter: &Entity<InputState>,
    t: &ZhuyeTheme,
    cx: &App,
) -> impl IntoElement {
    let query = s.filter_query.to_ascii_lowercase();
    let filtered: Vec<_> = s
        .fetched_models
        .iter()
        .filter(|m| {
            query.is_empty()
                || m.id.to_ascii_lowercase().contains(&query)
                || m.display_name.to_ascii_lowercase().contains(&query)
        })
        .cloned()
        .collect();
    let empty_filtered = filtered.is_empty();

    div()
        .id("model-dlg-fetched-box")
        .debug_selector(|| "model-dlg-fetched-box".into())
        .p(px(8.0))
        .rounded(px(RADIUS_MD))
        .bg(t.bg_2)
        .border_1()
        .border_color(t.line)
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .text_size(px(t.fs_xs))
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.fg_2)
                        .child(tr_vars(
                            "settings.groups.modelsFetched",
                            &[("count", s.fetched_models.len().to_string())],
                            cx,
                        )),
                )
                .child(
                    div()
                        .text_color(t.fg_3)
                        .child(tr("settings.groups.modelsGroup", cx)),
                ),
        )
        .child(Input::new(in_model_filter).small())
        .child(
            div()
                .id("model-dlg-fetched-scroll")
                .w_full()
                .max_h(px(156.0))
                .overflow_y_scrollbar()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .when(empty_filtered, |el| {
                    el.child(
                        div()
                            .px(px(8.0))
                            .py(px(8.0))
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_3)
                            .child(tr("settings.models.fetchEmpty", cx)),
                    )
                })
                .children(filtered.into_iter().enumerate().map(|(idx, info)| {
                    let selected = s.selected_remote_id.as_deref() == Some(info.id.as_str())
                        || s.current_model_id == info.id;
                    let cw_badge = format_window_badge(info.context_window);
                    let vision = info.supports_vision == Some(true);
                    let free = info.is_free == Some(true);
                    let st_pick = state.clone();
                    let info_pick = info.clone();
                    let hover = t.fill;

                    div()
                        .id(("model-dlg-fetched-row", idx))
                        .debug_selector(move || format!("model-dlg-fetched-row-{idx}"))
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(RADIUS_XS))
                        .bg(if selected {
                            t.accent_bg
                        } else {
                            t.surface.opacity(0.0)
                        })
                        .border_1()
                        .border_color(if selected {
                            t.accent_line
                        } else {
                            t.line.opacity(0.0)
                        })
                        .cursor_pointer()
                        .hover(move |style| style.bg(hover))
                        .on_click(move |_, window, cx| {
                            st_pick.update(cx, |this, cx| {
                                this.apply_selected_provider_model(&info_pick, window, cx);
                            });
                        })
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .text_size(px(t.fs_xs))
                                .font_weight(if selected {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(if selected { t.accent } else { t.fg })
                                .truncate()
                                .child(if selected {
                                    format!("✓ {}", info.id)
                                } else {
                                    info.id.clone()
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .when_some(cw_badge, |row, badge| {
                                    row.child(dlg_badge(badge, t.fill, t.fg_3, t))
                                })
                                .when(vision, |row| {
                                    row.child(dlg_badge(
                                        tr("settings.models.visionBadge", cx),
                                        t.fill,
                                        t.fg_3,
                                        t,
                                    ))
                                })
                                .when(free, |row| {
                                    row.child(dlg_badge(
                                        tr("settings.models.freeBadge", cx),
                                        t.ok_bg,
                                        t.ok,
                                        t,
                                    ))
                                })
                                .when(info.tos_sensitive == Some(true), |row| {
                                    row.child(dlg_badge(
                                        tr("settings.models.tosSensitiveBadge", cx),
                                        t.warn_bg,
                                        t.warn,
                                        t,
                                    ))
                                }),
                        )
                })),
        )
}

fn dlg_badge(text: String, bg: Hsla, fg: Hsla, t: &ZhuyeTheme) -> impl IntoElement {
    div()
        .px(px(5.0))
        .py(px(1.0))
        .rounded(px(RADIUS_XS))
        .bg(bg)
        .text_size(px(t.fs_xs - 1.0))
        .text_color(fg)
        .child(text)
}
