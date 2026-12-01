//! Skills / Market 扩展标签页渲染（从 `marketplace_page.rs` 拆出，守 500 行预算）。

use std::collections::HashSet;

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    AnyElement, App, Entity, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::plugins::{MarketplaceInfo, MarketplacePluginInfo, PluginInfo};
use zhuye_desktop_host::services::skills::{SkillInfo, SkillMarketEntryInfo};

use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{
    TargetUiCallback, UnitUiCallback, badge_pill, danger_btn, pill_btn, tr,
};

/// Skills 页动作闭包集合。
pub(crate) struct SkillsTabHandlers {
    pub on_rescan: UnitUiCallback,
    pub on_install_repo: UnitUiCallback,
    pub on_install_market: TargetUiCallback,
    pub on_toggle_expand: TargetUiCallback,
}

/// Skills 标签页只读渲染数据包。
pub(crate) struct SkillsTabState<'a> {
    pub skills: &'a [SkillInfo],
    pub market_hits: &'a [SkillMarketEntryInfo],
    pub expanded: &'a HashSet<String>,
    pub query_input: &'a Entity<InputState>,
    pub install_repo: &'a Entity<InputState>,
}

/// 渲染 Skills 已安装目录 + GitHub 安装 + skills.sh 市场结果。
pub(crate) fn render_skills_tab(
    state: SkillsTabState<'_>,
    t: &ZhuyeTheme,
    cx: &App,
    h: SkillsTabHandlers,
) -> AnyElement {
    let SkillsTabState {
        skills,
        market_hits,
        expanded,
        query_input,
        install_repo,
    } = state;
    let SkillsTabHandlers {
        on_rescan,
        on_install_repo,
        on_install_market,
        on_toggle_expand,
    } = h;
    let q = query_input.read(cx).value().to_lowercase();
    let visible: Vec<_> = skills
        .iter()
        .filter(|s| {
            q.is_empty()
                || s.name.to_lowercase().contains(&q)
                || s.description.to_lowercase().contains(&q)
        })
        .collect();

    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .child(Input::new(query_input).cleanable(true)),
                )
                .child(
                    pill_btn("sk-rescan", tr("marketplace.rescan", cx), false, t)
                        .on_click(move |_, w, cx| on_rescan(w, cx)),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(div().flex_1().child(Input::new(install_repo)))
                .child(
                    pill_btn("sk-gh-inst", tr("marketplace.installRepo", cx), true, t)
                        .on_click(move |_, w, cx| on_install_repo(w, cx)),
                ),
        )
        .children(market_hits.iter().enumerate().map(|(i, m)| {
            let src = m.id.clone();
            let cb = on_install_market.clone();
            div()
                .p(px(10.0))
                .rounded(px(RADIUS_SM))
                .bg(t.surface_2)
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_2)
                        .child(format!("{} ({})", m.slug, m.source)),
                )
                .child(
                    pill_btn(
                        format!("sk-mkt-i-{i}"),
                        tr("skills.market.install", cx),
                        true,
                        t,
                    )
                    .on_click(move |_, w, cx| cb(src.clone(), w, cx)),
                )
        }))
        .children(visible.into_iter().map(|sk| {
            let open = expanded.contains(&sk.name);
            let sn = sk.name.clone();
            let cb = on_toggle_expand.clone();
            div()
                .p(px(10.0))
                .rounded(px(RADIUS_MD))
                .bg(t.surface)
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
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(t.fs_sm))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(t.fg)
                                        .child(sk.name.clone()),
                                )
                                .when(sk.bundled, |b| {
                                    b.child(badge_pill(
                                        tr("marketplace.bundled", cx),
                                        t.surface_2,
                                        t.fg_3,
                                        t,
                                    ))
                                })
                                .when_some(sk.plugin_id.clone(), |b, pid| {
                                    b.child(badge_pill(&pid, t.accent_bg, t.accent, t))
                                }),
                        )
                        .child(
                            pill_btn(
                                format!("sk-exp-{}", sk.name),
                                if open {
                                    tr("common.hide", cx)
                                } else {
                                    tr("common.inspect", cx)
                                },
                                false,
                                t,
                            )
                            .on_click(move |_, w, cx| cb(sn.clone(), w, cx)),
                        ),
                )
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_3)
                        .child(sk.description.clone()),
                )
                .when(open && !sk.body.is_empty(), |b| {
                    b.child(
                        div()
                            .p(px(8.0))
                            .rounded(px(RADIUS_SM))
                            .bg(t.bg)
                            .text_size(px(11.0))
                            .text_color(t.fg_3)
                            .child(sk.body.chars().take(600).collect::<String>()),
                    )
                })
        }))
        .into_any_element()
}

/// 渲染插件 Marketplace 清单浏览与一键安装视图（从 `marketplace_page.rs` 拆出，守 500 行预算）。
pub(crate) fn render_marketplace_tab<FBrowse, FInstall>(
    marketplaces: &[MarketplaceInfo],
    mkt_plugins: &[MarketplacePluginInfo],
    active_mkt: &str,
    t: &ZhuyeTheme,
    cx: &App,
    on_browse: FBrowse,
    on_install: FInstall,
) -> AnyElement
where
    FBrowse: Fn(String, &mut Window, &mut App) + Clone + 'static,
    FInstall: Fn(String, String, &mut Window, &mut App) + Clone + 'static,
{
    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .children(marketplaces.iter().enumerate().map(|(i, m)| {
            let mn = m.name.clone();
            let cb = on_browse.clone();
            div()
                .p(px(12.0))
                .rounded(px(RADIUS_MD))
                .bg(t.surface)
                .border_1()
                .border_color(t.line)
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
                    pill_btn(
                        format!("mkt-br-{i}"),
                        tr("collaboration.pluginBrowse", cx),
                        false,
                        t,
                    )
                    .on_click(move |_, w, cx| cb(mn.clone(), w, cx)),
                )
        }))
        .children(mkt_plugins.iter().enumerate().map(|(i, mp)| {
            let pn = mp.name.clone();
            let mn = active_mkt.to_string();
            let cb = on_install.clone();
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

/// 渲染已安装插件列表与启停/卸载/本地目录安装按钮。
pub(crate) fn render_plugins_tab<FInst, FTog, FUninst>(
    plugins: &[PluginInfo],
    t: &ZhuyeTheme,
    cx: &App,
    on_install_local: FInst,
    on_toggle: FTog,
    on_uninstall: FUninst,
) -> AnyElement
where
    FInst: Fn(&mut Window, &mut App) + 'static,
    FTog: Fn(String, bool, &mut Window, &mut App) + Clone + 'static,
    FUninst: Fn(String, String, &mut Window, &mut App) + Clone + 'static,
{
    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div().flex().justify_end().child(
                pill_btn("pl-inst-local", tr("marketplace.installLocal", cx), true, t)
                    .on_click(move |_, w, cx| on_install_local(w, cx)),
            ),
        )
        .children(plugins.iter().enumerate().map(|(i, p)| {
            let (id1, id2, sc, next_en) = (p.id.clone(), p.id.clone(), p.scope.clone(), !p.enabled);
            let cb_tog = on_toggle.clone();
            let cb_un = on_uninstall.clone();
            div()
                .p(px(12.0))
                .rounded(px(RADIUS_MD))
                .bg(t.surface)
                .border_1()
                .border_color(t.line)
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
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(t.fs_sm))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(t.fg)
                                        .child(p.id.clone()),
                                )
                                .child(badge_pill(&p.version, t.surface_2, t.fg_2, t))
                                .child(badge_pill(&p.scope, t.surface_2, t.fg_3, t)),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_4)
                                .child(p.install_path.clone()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            pill_btn(
                                format!("pl-tog-{i}"),
                                if p.enabled {
                                    tr("common.enabled", cx)
                                } else {
                                    tr("common.disabled", cx)
                                },
                                p.enabled,
                                t,
                            )
                            .on_click(move |_, w, cx| cb_tog(id1.clone(), next_en, w, cx)),
                        )
                        .child(
                            danger_btn(format!("pl-un-{i}"), tr("harness.market.uninstall", cx), t)
                                .on_click(move |_, w, cx| cb_un(id2.clone(), sc.clone(), w, cx)),
                        ),
                )
        }))
        .into_any_element()
}
