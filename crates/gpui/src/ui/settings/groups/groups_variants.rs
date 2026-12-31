//! 供应商详情页顶部的「站点区域 / 接入节点」与「接入方案」分段选项卡。

use gpui_kit::component::Sizable as _;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, div, prelude::FluentBuilder as _, px,
};
use zhuye_config::schema::ModelGroupSection;
use zhuye_desktop_host::services::models::{PresetRegion, resolve_preset_context};

use crate::i18n::{I18nState, Locale};
use crate::theme::tokens::{RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::tr;
use crate::ui::settings::groups_section::GroupsSectionView;

/// 若当前配置组归属于多区域或多方案预设家族，则在详情表单顶部渲染切换选项卡。
pub(crate) fn render_provider_variant_selectors(
    this: &GroupsSectionView,
    group: &ModelGroupSection,
    t: &ZhuyeTheme,
    cx: &mut Context<GroupsSectionView>,
) -> Option<AnyElement> {
    let preset_id = this
        .catalog
        .providers
        .get(&group.id)
        .and_then(|m| m.preset_id.as_deref());
    let ctx = resolve_preset_context(group, preset_id)?;

    let show_regions = ctx.regions.len() >= 2;
    let show_plans = ctx.plans.len() >= 2;
    if !show_regions && !show_plans {
        return None;
    }

    let is_zh = cx
        .try_global::<I18nState>()
        .is_none_or(|st| st.locale == Locale::ZhCn);
    let gid = group.id.clone();

    let region_block = show_regions.then(|| {
        let heading = if ctx.family.region_kind_is_node {
            tr("settings.models.presetEndpointNode", cx)
        } else {
            tr("settings.models.presetRegion", cx)
        };
        let active_idx = ctx
            .active_region
            .and_then(|reg| ctx.regions.iter().position(|r| *r == reg))
            .unwrap_or(0);
        let region_targets: Vec<String> = ctx
            .regions
            .iter()
            .map(|reg| {
                ctx.family
                    .pick_variant_for_region(
                        *reg,
                        Some(ctx.active_variant.plan_id),
                        this.api_format,
                    )
                    .map(|v| v.id.to_string())
                    .unwrap_or_default()
            })
            .collect();

        let bar = TabBar::new(ElementId::Name(format!("grp-region-tabs-{gid}").into()))
            .segmented()
            .small()
            .selected_index(active_idx)
            .children(ctx.regions.iter().map(|reg| {
                let label = ctx.family.region_label(*reg, is_zh);
                let sel = match reg {
                    PresetRegion::Domestic => "grp-region-domestic",
                    PresetRegion::Overseas => "grp-region-overseas",
                };
                Tab::new().debug_selector(move || sel.into()).label(label)
            }))
            .on_click(cx.listener(move |this, ix: &usize, window, cx| {
                if let Some(target_id) = region_targets.get(*ix).filter(|id| !id.is_empty()) {
                    this.switch_preset_variant(target_id, window, cx);
                }
            }));

        variant_field(heading, bar, t)
    });

    let plan_block = show_plans.then(|| {
        let heading = tr("settings.models.presetPlan", cx);
        let active_idx = ctx
            .plans
            .iter()
            .position(|p| p.plan_id == ctx.active_variant.plan_id)
            .unwrap_or(0);
        let plan_targets: Vec<String> = ctx
            .plans
            .iter()
            .map(|plan| {
                ctx.family
                    .pick_variant_for_plan(ctx.active_region, plan.plan_id, this.api_format)
                    .map(|v| v.id.to_string())
                    .unwrap_or_else(|| plan.id.to_string())
            })
            .collect();

        let bar = TabBar::new(ElementId::Name(format!("grp-plan-tabs-{gid}").into()))
            .segmented()
            .small()
            .selected_index(active_idx)
            .children(ctx.plans.iter().map(|plan| {
                let pid = plan.plan_id;
                let label = plan.plan_label(is_zh);
                Tab::new()
                    .debug_selector(move || format!("grp-plan-{pid}"))
                    .label(label)
            }))
            .on_click(cx.listener(move |this, ix: &usize, window, cx| {
                if let Some(target_id) = plan_targets.get(*ix) {
                    this.switch_preset_variant(target_id, window, cx);
                }
            }));

        variant_field(heading, bar, t)
    });

    Some(
        div()
            .id("grp-variant-selectors")
            .debug_selector(|| "grp-variant-selectors".into())
            .flex()
            .flex_wrap()
            .items_end()
            .gap(px(16.0))
            .when_some(region_block, |el, block| el.child(block))
            .when_some(plan_block, |el, block| el.child(block))
            .into_any_element(),
    )
}

fn variant_field(label: String, bar: TabBar, t: &ZhuyeTheme) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap(px(6.0))
        .child(div().text_size(px(t.fs_sm)).text_color(t.fg_3).child(label))
        .child(
            div()
                .rounded(px(RADIUS_SM))
                .border_1()
                .border_color(t.line)
                .overflow_hidden()
                .child(bar),
        )
}
