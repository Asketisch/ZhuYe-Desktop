//! 模型设置左侧分类供应商导航栏（智谱 / 自定义供应商 + 状态指示灯 + 自动故障切换开关）。

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::{
    Context, ElementId, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _, px,
};
use zhuye_config::schema::ModelGroupSection;

use crate::stores::preferences::PreferencesStore;
use crate::theme::tokens::{RADIUS_MD, ZhuyeTheme};
use crate::ui::primitives::tr;
use crate::ui::settings::groups_section::GroupsSectionView;
use crate::ui::settings::provider_icons::render_provider_avatar;

enum ProviderHealthDot {
    Healthy,
    Warning,
    Disabled,
}

impl GroupsSectionView {
    /// 计算左侧供应商状态指示灯等级（绿 = 已启用且就绪，橙 = 缺字段/冷却中，灰 = 已停用）。
    fn provider_health_dot(&self, g: &ModelGroupSection) -> ProviderHealthDot {
        if !self.catalog.is_provider_enabled(&g.id) {
            return ProviderHealthDot::Disabled;
        }
        if let Some(pool) = self.pool_status.iter().find(|p| p.group == g.id)
            && pool.total > 0
            && pool.healthy < pool.total
        {
            return ProviderHealthDot::Warning;
        }
        let has_model = self
            .catalog
            .providers
            .get(&g.id)
            .is_some_and(|m| m.models.iter().any(|entry| entry.enabled))
            || g.model.as_deref().is_some_and(|m| !m.trim().is_empty());
        let has_key =
            g.api_key.as_deref().is_some_and(|k| !k.trim().is_empty()) || !g.credentials.is_empty();
        let needs_key = !matches!(
            g.endpoint.trim().to_ascii_lowercase().as_str(),
            "openai" | "ollama" | ""
        );
        let has_url = g.base_url.as_deref().is_some_and(|u| !u.trim().is_empty())
            || g.endpoint.eq_ignore_ascii_case("google");
        if !has_model || !has_url || (needs_key && !has_key) {
            return ProviderHealthDot::Warning;
        }
        ProviderHealthDot::Healthy
    }

    pub(crate) fn render_left_sidebar(
        &self,
        zhipu_groups: &[&ModelGroupSection],
        custom_groups: &[&ModelGroupSection],
        failover_on: bool,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .w(px(236.0))
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(t.line)
            .bg(t.bg_2)
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .id("grp-sidebar-scroll")
                    .flex_1()
                    .overflow_y_scrollbar()
                    .px(px(10.0))
                    .py(px(12.0))
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(self.render_routing_nav_row(t, cx))
                    .when(!zhipu_groups.is_empty(), |el| {
                        el.child(self.render_sidebar_group(
                            "zhipu",
                            tr("settings.models.zhipuSection", cx),
                            zhipu_groups,
                            t,
                            cx,
                        ))
                    })
                    .when(!custom_groups.is_empty(), |el| {
                        el.child(self.render_sidebar_group(
                            "custom",
                            tr("settings.models.customProvidersSection", cx),
                            custom_groups,
                            t,
                            cx,
                        ))
                    }),
            )
            .child(
                div()
                    .px(px(12.0))
                    .py(px(10.0))
                    .border_t_1()
                    .border_color(t.line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_2)
                            .truncate()
                            .child(tr("settings.groups.autoFailover", cx)),
                    )
                    .child(
                        Switch::new("grp-auto-failover-sw")
                            .checked(failover_on)
                            .on_change(cx.listener(|_, next, _, cx| {
                                if let Some(p) = cx.try_global::<PreferencesStore>().cloned() {
                                    p.update(|d| d.auto_failover = *next);
                                }
                                cx.notify();
                            })),
                    ),
            )
    }

    fn render_sidebar_group(
        &self,
        key: &'static str,
        heading: String,
        groups: &[&ModelGroupSection],
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id(ElementId::Name(format!("grp-nav-sec-{key}").into()))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .px(px(8.0))
                    .pb(px(2.0))
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_3)
                    .child(heading),
            )
            .children(groups.iter().enumerate().map(|(idx, g)| {
                let id = g.id.clone();
                let label = g.display_label().to_string();
                let active = !self.adding_provider
                    && !self.routing_selected
                    && self.selected_id.as_deref() == Some(id.as_str());
                let icon_key = self.catalog.icon_key_for(g);
                let dot = self.provider_health_dot(g);
                let (dot_color, dot_tip) = match dot {
                    ProviderHealthDot::Healthy => (t.ok, tr("settings.models.statusHealthy", cx)),
                    ProviderHealthDot::Warning => (t.warn, tr("settings.models.statusWarning", cx)),
                    ProviderHealthDot::Disabled => {
                        (t.fg_4, tr("settings.models.statusDisabled", cx))
                    }
                };
                let enabled = !matches!(dot, ProviderHealthDot::Disabled);

                div()
                    .id(ElementId::Name(format!("grp-nav-{key}-{idx}").into()))
                    .w_full()
                    .cursor_pointer()
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(RADIUS_MD))
                    .bg(if active { t.surface } else { t.bg_2 })
                    .border_1()
                    .border_color(if active { t.line_2 } else { t.bg_2 })
                    .hover(|s| s.bg(t.surface))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.adding_provider = false;
                        this.routing_selected = false;
                        this.select_group(id.clone(), window, cx);
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(render_provider_avatar(&icon_key, 18.0, t))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .text_size(px(t.fs_sm))
                                    .font_weight(if active {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if enabled { t.fg } else { t.fg_3 })
                                    .truncate()
                                    .child(label),
                            ),
                    )
                    .child(
                        Button::new(ElementId::Name(format!("grp-dot-{key}-{idx}").into()))
                            .ghost()
                            .xsmall()
                            .tooltip(dot_tip)
                            .child(div().w(px(6.0)).h(px(6.0)).rounded(px(99.0)).bg(dot_color)),
                    )
            }))
    }

    fn render_routing_nav_row(&self, t: &ZhuyeTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let active = !self.adding_provider && self.routing_selected;
        let routing_on = zhuye_desktop_host::services::plugins::bundled_plugin_enabled_with_profile(
            "model-routing",
            self.cfg.plugins.profile,
            &self.cfg.plugins.enabled_plugins,
            &self.cfg.plugins.disabled_plugins,
        );
        div()
            .id("grp-nav-routing")
            .w_full()
            .cursor_pointer()
            .px(px(10.0))
            .py(px(8.0))
            .rounded(px(RADIUS_MD))
            .bg(if active { t.surface } else { t.bg_2 })
            .border_1()
            .border_color(if active { t.line_2 } else { t.bg_2 })
            .hover(|s| s.bg(t.surface))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .on_click(cx.listener(|this, _, window, cx| {
                this.adding_provider = false;
                this.routing_selected = true;
                this.error = None;
                this.notice = None;
                this.sync_routing_inputs(window, cx);
                cx.notify();
            }))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .text_size(px(t.fs_sm))
                    .font_weight(if active {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(t.fg)
                    .truncate()
                    .child(tr("settings.routing.nav", cx)),
            )
            .child(
                div()
                    .w(px(6.0))
                    .h(px(6.0))
                    .rounded(px(99.0))
                    .bg(if routing_on { t.ok } else { t.fg_4 }),
            )
    }
}
