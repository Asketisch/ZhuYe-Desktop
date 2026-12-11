//! 插件 Marketplace 浏览、添加/移除/刷新与 GitHub Topic 发现页签。

use std::rc::Rc;

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    AnyElement, App, Entity, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::plugins::{
    AddMarketplaceKind, DiscoveredMarketplaceInfo, MarketplaceInfo, MarketplacePluginInfo,
};

use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{
    TargetUiCallback, UnitUiCallback, badge_pill, danger_btn, pill_btn, tr,
};

pub(crate) type SelectMktKindCb = Rc<dyn Fn(AddMarketplaceKind, &mut Window, &mut App)>;
pub(crate) type InstallMktPluginCb = Rc<dyn Fn(String, String, &mut Window, &mut App)>;
pub(crate) type ConnectDiscoveredCb = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// Marketplace 页签交互回调集合。
pub(crate) struct MarketplaceTabHandlers {
    pub on_select_kind: SelectMktKindCb,
    pub on_pick_dir: UnitUiCallback,
    pub on_add: UnitUiCallback,
    pub on_refresh_all: UnitUiCallback,
    pub on_discover: UnitUiCallback,
    pub on_connect_discovered: ConnectDiscoveredCb,
    pub on_browse: TargetUiCallback,
    pub on_refresh_one: TargetUiCallback,
    pub on_remove: TargetUiCallback,
    pub on_install: InstallMktPluginCb,
}

/// Marketplace 页签只读渲染上下文。
pub(crate) struct MarketplaceTabState<'a> {
    pub marketplaces: &'a [MarketplaceInfo],
    pub mkt_plugins: &'a [MarketplacePluginInfo],
    pub discovered: &'a [DiscoveredMarketplaceInfo],
    pub active_mkt: &'a str,
    pub add_kind: AddMarketplaceKind,
    pub name_input: &'a Entity<InputState>,
    pub target_input: &'a Entity<InputState>,
}

/// 渲染插件 Marketplace 全功能管理视图（增删、刷新、主题发现与插件安装）。
pub(crate) fn render_marketplace_tab(
    st: MarketplaceTabState<'_>,
    t: &ZhuyeTheme,
    cx: &App,
    h: MarketplaceTabHandlers,
) -> AnyElement {
    let kinds = [
        ("mkt-k-gh", AddMarketplaceKind::Github, "GitHub"),
        ("mkt-k-git", AddMarketplaceKind::Git, "Git"),
        ("mkt-k-url", AddMarketplaceKind::Url, "URL"),
        ("mkt-k-dir", AddMarketplaceKind::Directory, "Directory"),
    ];

    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .p(px(12.0))
                .rounded(px(RADIUS_MD))
                .bg(t.surface)
                .border_1()
                .border_color(t.line)
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(t.fs_sm))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(t.fg)
                                .child(tr("marketplace.addMktTitle", cx)),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    pill_btn(
                                        "mkt-ref-all",
                                        tr("marketplace.refreshAllMkt", cx),
                                        false,
                                        t,
                                    )
                                    .on_click({
                                        let cb = h.on_refresh_all;
                                        move |_, w, cx| cb(w, cx)
                                    }),
                                )
                                .child(
                                    pill_btn(
                                        "mkt-disc-btn",
                                        tr("marketplace.discoverGithub", cx),
                                        false,
                                        t,
                                    )
                                    .on_click({
                                        let cb = h.on_discover;
                                        move |_, w, cx| cb(w, cx)
                                    }),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .children(kinds.into_iter().map(|(id, kind, label)| {
                            let cb = h.on_select_kind.clone();
                            pill_btn(id, label, st.add_kind == kind, t)
                                .on_click(move |_, w, cx| cb(kind, w, cx))
                        })),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(div().w(px(150.0)).child(Input::new(st.name_input)))
                        .child(div().flex_1().child(Input::new(st.target_input)))
                        .when(st.add_kind == AddMarketplaceKind::Directory, |row| {
                            row.child(
                                pill_btn("mkt-pick-dir", tr("common.browse", cx), false, t)
                                    .on_click({
                                        let cb = h.on_pick_dir;
                                        move |_, w, cx| cb(w, cx)
                                    }),
                            )
                        })
                        .child(
                            pill_btn("mkt-add-btn", tr("marketplace.addMktBtn", cx), true, t)
                                .on_click({
                                    let cb = h.on_add;
                                    move |_, w, cx| cb(w, cx)
                                }),
                        ),
                ),
        )
        .when(!st.discovered.is_empty(), |col| {
            col.child(
                div()
                    .p(px(12.0))
                    .rounded(px(RADIUS_MD))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.line)
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(t.fg_2)
                            .child(tr("marketplace.discoveredTitle", cx)),
                    )
                    .children(st.discovered.iter().enumerate().map(|(i, item)| {
                        let repo = item.full_name.clone();
                        let cb = h.on_connect_discovered.clone();
                        div()
                            .p(px(8.0))
                            .rounded(px(RADIUS_SM))
                            .bg(t.bg_2)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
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
                                                    .text_size(px(t.fs_xs))
                                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                                    .text_color(t.fg)
                                                    .child(item.full_name.clone()),
                                            )
                                            .child(badge_pill(
                                                format!("★ {}", item.stars),
                                                t.surface_2,
                                                t.fg_3,
                                                t,
                                            )),
                                    )
                                    .when_some(item.description.as_ref(), |c, d| {
                                        c.child(
                                            div()
                                                .text_size(px(t.fs_xs))
                                                .text_color(t.fg_4)
                                                .child(d.clone()),
                                        )
                                    }),
                            )
                            .child(
                                pill_btn(
                                    format!("mkt-conn-{i}"),
                                    tr("marketplace.connectMktBtn", cx),
                                    true,
                                    t,
                                )
                                .on_click(move |_, w, cx| cb(repo.clone(), w, cx)),
                            )
                    })),
            )
        })
        .children(st.marketplaces.iter().enumerate().map(|(i, m)| {
            let mn_b = m.name.clone();
            let mn_r = m.name.clone();
            let mn_d = m.name.clone();
            let cb_b = h.on_browse.clone();
            let cb_r = h.on_refresh_one.clone();
            let cb_d = h.on_remove.clone();
            div()
                .p(px(12.0))
                .rounded(px(RADIUS_MD))
                .bg(t.surface)
                .border_1()
                .border_color(if st.active_mkt == m.name {
                    t.accent_line
                } else {
                    t.line
                })
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(t.fs_sm))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(t.fg)
                                .child(m.name.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_4)
                                .child(format!("{} · {}", m.source, m.install_location)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            pill_btn(
                                format!("mkt-br-{i}"),
                                tr("collaboration.pluginBrowse", cx),
                                st.active_mkt == m.name,
                                t,
                            )
                            .on_click(move |_, w, cx| cb_b(mn_b.clone(), w, cx)),
                        )
                        .child(
                            pill_btn(format!("mkt-rf-{i}"), tr("common.refresh", cx), false, t)
                                .on_click(move |_, w, cx| cb_r(mn_r.clone(), w, cx)),
                        )
                        .child(
                            danger_btn(format!("mkt-rm-{i}"), tr("common.remove", cx), t)
                                .on_click(move |_, w, cx| cb_d(mn_d.clone(), w, cx)),
                        ),
                )
        }))
        .children(st.mkt_plugins.iter().enumerate().map(|(i, mp)| {
            let pn = mp.name.clone();
            let mn = st.active_mkt.to_string();
            let cb = h.on_install.clone();
            div()
                .p(px(10.0))
                .rounded(px(RADIUS_SM))
                .bg(t.surface_2)
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(t.fs_sm))
                                .text_color(t.fg)
                                .child(mp.name.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_3)
                                .child(mp.description.clone()),
                        ),
                )
                .child(
                    pill_btn(
                        format!("mkt-inst-{i}"),
                        tr("skills.market.install", cx),
                        true,
                        t,
                    )
                    .on_click(move |_, w, cx| cb(mn.clone(), pn.clone(), w, cx)),
                )
        }))
        .into_any_element()
}
