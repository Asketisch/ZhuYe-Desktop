//! 右侧供应商详情表单与溢出菜单渲染（对齐设计稿图 1）。

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::Select;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{IconName, Sizable as _};
use gpui_kit::{
    Anchor, App, ClickEvent, Context, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::models::ConfiguredModelEntry;

use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::primitives::{tr, tr_vars};
use crate::ui::settings::groups_credentials::render_credentials_and_auth_section;
use crate::ui::settings::groups_models_list::{
    render_models_list_card, render_promo_slots, status_pill,
};
use crate::ui::settings::groups_section::GroupsSectionView;
use crate::ui::settings::groups_variants::render_provider_variant_selectors;
use crate::ui::settings::model_dialog::open_model_editor_dialog_with_provider;
use crate::ui::settings::provider_icons::render_provider_avatar;

/// 渲染右侧供应商详情编辑视图（顶部广告位与供应商标题栏固定，下方配置表单、凭据池与模型列表统一可滚动）。
pub(crate) fn render_provider_detail(
    this: &GroupsSectionView,
    t: &ZhuyeTheme,
    cx: &mut Context<GroupsSectionView>,
) -> impl IntoElement {
    let Some(group) = this.selected_group() else {
        return render_empty_detail(this, t, cx).into_any_element();
    };

    let gid = group.id.clone();
    let display_name = group.display_label().to_string();
    let icon_key = this.catalog.icon_key_for(group);
    let provider_enabled = this.catalog.is_provider_enabled(&gid);
    let is_default = this.cfg.active.group.as_deref() == Some(gid.as_str());
    let models: Vec<ConfiguredModelEntry> = this
        .catalog
        .providers
        .get(&gid)
        .map(|m| m.models.clone())
        .unwrap_or_default();
    let cred_count = group.credentials.len();
    let provider_ctx = this.current_provider_ctx(cx);
    let view_entity = cx.entity().downgrade();
    let gid_add = gid.clone();
    let gid_menu = gid.clone();

    div()
        .id("grp-detail-pane")
        .size_full()
        .overflow_hidden()
        .flex()
        .flex_col()
        // 顶部固定区（仅固定广告位与供应商标题栏，避免高表单挤扁下方模型列表）
        .child(
            div()
                .id("grp-detail-pinned-top")
                .flex_shrink_0()
                .px(px(24.0))
                .pt(px(20.0))
                .pb(px(12.0))
                .flex()
                .flex_col()
                .gap(px(14.0))
                .when(!this.promo_slots.is_empty(), |el| {
                    el.child(render_promo_slots(this, t, cx))
                })
                .child(
                    div()
                        .id("grp-detail-header")
                        .debug_selector(|| "grp-detail-header".into())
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
                                .gap(px(10.0))
                                .child(render_provider_avatar(&icon_key, 24.0, t))
                                .child(
                                    div()
                                        .text_size(px(t.fs_md))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.fg)
                                        .truncate()
                                        .child(display_name),
                                )
                                .when(is_default, |el| {
                                    el.child(status_pill(
                                        tr("settings.models.activeBadge", cx),
                                        t.ok_bg,
                                        t.ok,
                                        t,
                                    ))
                                })
                                .when(!provider_enabled, |el| {
                                    el.child(status_pill(
                                        tr("settings.models.providerDisabledBadge", cx),
                                        t.fill,
                                        t.fg_3,
                                        t,
                                    ))
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    Switch::new("grp-provider-enabled-sw")
                                        .checked(provider_enabled)
                                        .on_change(cx.listener(|this, next, _, cx| {
                                            this.toggle_provider_enabled(*next, cx);
                                        })),
                                )
                                .child(render_overflow_menu(&gid_menu, cx)),
                        ),
                ),
        )
        // 下方主体区域（变体、表单、网页登录、多账号凭据池与模型列表）统一垂直滚动
        .child(
            div()
                .id("grp-detail-scroll")
                .debug_selector(|| "grp-detail-scroll".into())
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .overflow_y_scrollbar()
                .child(
                    div()
                        .w_full()
                        .px(px(24.0))
                        .pt(px(2.0))
                        .pb(px(20.0))
                        .flex()
                        .flex_col()
                        .gap(px(14.0))
                        .when_some(this.error.clone(), |el, err| {
                            el.child(
                                div()
                                    .px(px(12.0))
                                    .py(px(8.0))
                                    .rounded(px(RADIUS_SM))
                                    .bg(t.danger_bg)
                                    .text_size(px(t.fs_xs))
                                    .text_color(t.danger)
                                    .child(err),
                            )
                        })
                        .when_some(this.notice.clone(), |el, msg| {
                            el.child(
                                div()
                                    .px(px(12.0))
                                    .py(px(8.0))
                                    .rounded(px(RADIUS_SM))
                                    .bg(t.ok_bg)
                                    .text_size(px(t.fs_xs))
                                    .text_color(t.ok)
                                    .child(msg),
                            )
                        })
                        .when_some(
                            render_provider_variant_selectors(this, group, t, cx),
                            |el, bar| el.child(bar),
                        )
                        .child(
                            div()
                                .id("grp-base-url-box")
                                .debug_selector(|| "grp-base-url-box".into())
                                .child(form_field(
                                    tr("settings.models.baseUrl", cx),
                                    Input::new(&this.in_base_url),
                                    t,
                                )),
                        )
                        .child(form_field(
                            tr("settings.models.apiFormat", cx),
                            Select::new(&this.format_select),
                            t,
                        ))
                        .child(form_field(
                            tr("settings.models.apiKey", cx),
                            Input::new(&this.in_api_key).mask_toggle(),
                            t,
                        ))
                        .when_some(
                            render_credentials_and_auth_section(this, group, t, cx),
                            |el, sec| el.child(sec),
                        )
                        .when(this.advanced_open, |el| {
                            el.child(render_advanced_identity_box(this, cred_count, t, cx))
                        })
                        .child(
                            div()
                                .id("grp-models-header")
                                .debug_selector(|| "grp-models-header".into())
                                .flex()
                                .items_center()
                                .justify_between()
                                .pt(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(t.fs_sm))
                                        .text_color(t.fg_3)
                                        .child(tr("settings.models.modelsList", cx)),
                                )
                                .child(
                                    Button::new("grp-add-model-btn")
                                        .outline()
                                        .small()
                                        .debug_selector(|| "grp-add-model-btn".into())
                                        .icon(IconName::Plus)
                                        .label(tr("settings.models.addModel", cx))
                                        .on_click(move |_, window, cx| {
                                            open_model_editor_dialog_with_provider(
                                                view_entity.clone(),
                                                gid_add.clone(),
                                                None,
                                                Some(provider_ctx.clone()),
                                                window,
                                                cx,
                                            );
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .id("grp-models-viewport")
                                .debug_selector(|| "grp-models-viewport".into())
                                .w_full()
                                .flex()
                                .flex_col()
                                .child(render_models_list_card(
                                    this,
                                    &gid,
                                    &models,
                                    provider_enabled,
                                    t,
                                    cx,
                                )),
                        ),
                ),
        )
        .into_any_element()
}

fn render_overflow_menu(gid: &str, cx: &mut Context<GroupsSectionView>) -> impl IntoElement {
    let weak_view = cx.entity().downgrade();
    let label_default = tr("settings.models.menuSetDefault", cx);
    let label_fetch = tr("settings.models.menuFetchModels", cx);
    let label_adv = tr("settings.models.menuRenameAndAdvanced", cx);
    let label_delete = tr("settings.models.menuDeleteProvider", cx);
    let gid_for_pop = gid.to_string();

    Popover::new(ElementId::Name(
        format!("grp-overflow-pop-{gid_for_pop}").into(),
    ))
    .anchor(Anchor::TopRight)
    .trigger(
        Button::new("grp-overflow-btn")
            .ghost()
            .small()
            .icon(IconName::Ellipsis)
            .tooltip(tr("settings.models.moreActionsTooltip", cx)),
    )
    .content(move |_, _, pop_cx| {
        let t = crate::ui::primitives::theme(pop_cx);
        let weak_pop = pop_cx.entity().downgrade();
        let v1 = weak_view.clone();
        let p1 = weak_pop.clone();
        let v2 = weak_view.clone();
        let p2 = weak_pop.clone();
        let v3 = weak_view.clone();
        let p3 = weak_pop.clone();
        let v4 = weak_view.clone();
        let p4 = weak_pop.clone();

        div()
            .w(px(196.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(menu_row_btn(
                "grp-act-def",
                label_default.clone(),
                false,
                &t,
                move |_, window, cx| {
                    let _ = v1.update(cx, |this, cx| this.set_selected_as_default(cx));
                    let _ = p1.update(cx, |p, cx| p.dismiss(window, cx));
                },
            ))
            .child(menu_row_btn(
                "grp-act-fetch",
                label_fetch.clone(),
                false,
                &t,
                move |_, window, cx| {
                    let _ = v2.update(cx, |this, cx| this.fetch_and_merge_models(cx));
                    let _ = p2.update(cx, |p, cx| p.dismiss(window, cx));
                },
            ))
            .child(menu_row_btn(
                "grp-act-adv",
                label_adv.clone(),
                false,
                &t,
                move |_, window, cx| {
                    let _ = v3.update(cx, |this, cx| {
                        this.advanced_open = !this.advanced_open;
                        cx.notify();
                    });
                    let _ = p3.update(cx, |p, cx| p.dismiss(window, cx));
                },
            ))
            .child(div().h(px(1.0)).my(px(4.0)).bg(t.line))
            .child(menu_row_btn(
                "grp-act-del",
                label_delete.clone(),
                true,
                &t,
                move |_, window, cx| {
                    let _ = v4.update(cx, |this, cx| this.delete_selected(window, cx));
                    let _ = p4.update(cx, |p, cx| p.dismiss(window, cx));
                },
            ))
    })
}

fn menu_row_btn(
    id: &'static str,
    label: String,
    danger: bool,
    t: &ZhuyeTheme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .w_full()
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(RADIUS_XS))
        .cursor_pointer()
        .hover(|s| s.bg(if danger { t.danger_bg } else { t.surface_2 }))
        .text_size(px(t.fs_sm))
        .text_color(if danger { t.danger } else { t.fg })
        .on_click(on_click)
        .child(label)
}

fn render_advanced_identity_box(
    this: &GroupsSectionView,
    cred_count: usize,
    t: &ZhuyeTheme,
    cx: &mut Context<GroupsSectionView>,
) -> impl IntoElement {
    div()
        .p(px(14.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.fg_2)
                        .child(tr("settings.models.advancedPanelTitle", cx)),
                )
                .when(cred_count > 0, |el| {
                    el.child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_3)
                            .child(tr_vars(
                                "settings.groups.credentialCount",
                                &[("count", cred_count.to_string())],
                                cx,
                            )),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .gap(px(10.0))
                .child(div().flex_1().child(form_field(
                    tr("settings.models.displayName", cx),
                    Input::new(&this.in_label),
                    t,
                )))
                .child(div().flex_1().child(form_field(
                    tr("settings.models.groupId", cx),
                    Input::new(&this.in_id),
                    t,
                ))),
        )
        .child(
            div()
                .flex()
                .items_end()
                .gap(px(10.0))
                .child(div().flex_1().child(form_field(
                    tr("settings.groups.autoCompactField", cx),
                    Input::new(&this.in_auto_compact),
                    t,
                )))
                .child(
                    Button::new("grp-save-identity-btn")
                        .primary()
                        .small()
                        .label(tr("settings.models.save", cx))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.commit_current_fields(cx);
                        })),
                ),
        )
}

fn render_empty_detail(
    this: &GroupsSectionView,
    t: &ZhuyeTheme,
    cx: &mut Context<GroupsSectionView>,
) -> impl IntoElement {
    div()
        .size_full()
        .px(px(24.0))
        .py(px(20.0))
        .flex()
        .flex_col()
        .gap(px(14.0))
        .when(!this.promo_slots.is_empty(), |el| {
            el.child(render_promo_slots(this, t, cx))
        })
        .child(
            div().flex_1().flex().items_center().justify_center().child(
                div()
                    .text_size(px(t.fs_sm))
                    .text_color(t.fg_3)
                    .child(tr("settings.models.noProviderSelected", cx)),
            ),
        )
}

fn form_field(label: String, control: impl IntoElement, t: &ZhuyeTheme) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(div().text_size(px(t.fs_sm)).text_color(t.fg_3).child(label))
        .child(control)
}
