//! Skills / Plugins / Marketplace 统一扩展中心（支持独立 `/marketplace` 与设置内嵌 Tab）。

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::plugins::{MarketplaceInfo, MarketplacePluginInfo, PluginInfo};
use zhuye_desktop_host::services::skills::{SkillInfo, SkillMarketEntryInfo};

use crate::i18n::I18nState;
use crate::ui::knowledge::skills_tab::{
    SkillsTabHandlers, SkillsTabState, render_marketplace_tab, render_plugins_tab,
    render_skills_tab,
};
use crate::ui::nav::NavController;
use crate::ui::primitives::{pill_btn, theme, tr, tr_vars};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarketplaceTab {
    Skills,
    Plugins,
    Marketplaces,
}

/// 扩展中心与市场浏览实体。
pub struct MarketplacePageView {
    embedded: bool,
    tab: MarketplaceTab,
    pub(super) skills: Vec<SkillInfo>,
    pub(super) market_hits: Vec<SkillMarketEntryInfo>,
    pub(super) plugins: Vec<PluginInfo>,
    pub(super) marketplaces: Vec<MarketplaceInfo>,
    pub(super) active_mkt: Option<String>,
    pub(super) mkt_plugins: Vec<MarketplacePluginInfo>,
    expanded_skills: HashSet<String>,
    query_input: Entity<InputState>,
    install_repo: Entity<InputState>,
    pub(super) busy: bool,
    pub(super) loaded: bool,
    pub(super) error: Option<String>,
}

impl MarketplacePageView {
    pub fn new(
        embedded: bool,
        initial_tab: MarketplaceTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let q_ph = tr("marketplace.searchPh", cx);
        let query_input = cx.new(|cx| InputState::new(window, cx).placeholder(q_ph));
        cx.subscribe_in(&query_input, window, |this, ent, ev: &InputEvent, _, cx| {
            let q = ent.read(cx).value().to_string();
            if matches!(ev, InputEvent::PressEnter { .. }) && this.tab == MarketplaceTab::Skills {
                this.search_skills_market(q, cx);
            } else {
                cx.notify();
            }
        })
        .detach();
        let repo_ph = tr("marketplace.repoPh", cx);
        let install_repo = cx.new(|cx| InputState::new(window, cx).placeholder(repo_ph));
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let q_ph = tr("marketplace.searchPh", cx);
            let r_ph = tr("marketplace.repoPh", cx);
            this.query_input
                .update(cx, |st, cx| st.set_placeholder(q_ph, window, cx));
            this.install_repo
                .update(cx, |st, cx| st.set_placeholder(r_ph, window, cx));
            cx.notify();
        })
        .detach();

        Self {
            embedded,
            tab: initial_tab,
            skills: Vec::new(),
            market_hits: Vec::new(),
            plugins: Vec::new(),
            marketplaces: Vec::new(),
            active_mkt: None,
            mkt_plugins: Vec::new(),
            expanded_skills: HashSet::new(),
            query_input,
            install_repo,
            busy: false,
            loaded: false,
            error: None,
        }
    }
}

impl Render for MarketplacePageView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.loaded {
            self.loaded = true;
            self.refresh(cx);
        }
        let t = theme(cx);
        let w_rescan = cx.entity().downgrade();
        let w_repo = cx.entity().downgrade();
        let w_mkt = cx.entity().downgrade();
        let w_exp = cx.entity().downgrade();

        div()
            .id("zhuye-marketplace-page")
            .size_full()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .bg(if self.embedded { t.bg_2 } else { t.bg })
            .child(
                div()
                    .px(px(20.0))
                    .py(px(12.0))
                    .border_b_1()
                    .border_color(t.line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .when(!self.embedded, |el| {
                                el.child(
                                    pill_btn("mkt-back", tr("settingsPage.back", cx), false, &t)
                                        .on_click(|_, _, cx| NavController::go_chat(cx)),
                                )
                            })
                            .child(
                                pill_btn(
                                    "mkt-t-skills",
                                    tr_vars(
                                        "marketplace.skillsTab",
                                        &[("count", self.skills.len().to_string())],
                                        cx,
                                    ),
                                    self.tab == MarketplaceTab::Skills,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.tab = MarketplaceTab::Skills;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                pill_btn(
                                    "mkt-t-plugs",
                                    tr_vars(
                                        "marketplace.pluginsTab",
                                        &[("count", self.plugins.len().to_string())],
                                        cx,
                                    ),
                                    self.tab == MarketplaceTab::Plugins,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.tab = MarketplaceTab::Plugins;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                pill_btn(
                                    "mkt-t-mkt",
                                    tr_vars(
                                        "marketplace.marketsTab",
                                        &[("count", self.marketplaces.len().to_string())],
                                        cx,
                                    ),
                                    self.tab == MarketplaceTab::Marketplaces,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.tab = MarketplaceTab::Marketplaces;
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .child(
                        pill_btn("mkt-ref", tr("common.refresh", cx), false, &t)
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    ),
            )
            .when_some(self.error.clone(), |el, e| {
                el.child(
                    div()
                        .px(px(14.0))
                        .py(px(6.0))
                        .bg(t.danger_bg)
                        .text_size(px(t.fs_xs))
                        .text_color(t.danger)
                        .child(e),
                )
            })
            .child(
                div()
                    .id("mkt-scroll")
                    .debug_selector(|| "mkt-scroll".into())
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_y_scrollbar()
                    .p(px(20.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .when(self.tab == MarketplaceTab::Skills, |el| {
                        el.child(render_skills_tab(
                            SkillsTabState {
                                skills: &self.skills,
                                market_hits: &self.market_hits,
                                expanded: &self.expanded_skills,
                                query_input: &self.query_input,
                                install_repo: &self.install_repo,
                            },
                            &t,
                            cx,
                            SkillsTabHandlers {
                                on_rescan: Box::new(move |_: &mut Window, cx: &mut App| {
                                    let _ = w_rescan.update(cx, |this, cx| this.rescan_skills(cx));
                                }),
                                on_install_repo: Box::new(move |_: &mut Window, cx: &mut App| {
                                    let _ = w_repo.update(cx, |this, cx| {
                                        let r = this.install_repo.read(cx).value().to_string();
                                        this.install_skill(r, false, cx);
                                    });
                                }),
                                on_install_market: Rc::new(move |src, _, cx| {
                                    let _ = w_mkt
                                        .update(cx, |this, cx| this.install_skill(src, true, cx));
                                }),
                                on_toggle_expand: Rc::new(move |sn, _, cx| {
                                    let _ = w_exp.update(cx, |this, cx| {
                                        if !this.expanded_skills.remove(&sn) {
                                            this.expanded_skills.insert(sn);
                                        }
                                        cx.notify();
                                    });
                                }),
                            },
                        ))
                    })
                    .when(self.tab == MarketplaceTab::Plugins, |el| {
                        let (w1, w2, w3) = (
                            cx.entity().downgrade(),
                            cx.entity().downgrade(),
                            cx.entity().downgrade(),
                        );
                        el.child(render_plugins_tab(
                            &self.plugins,
                            &t,
                            cx,
                            move |_, cx| {
                                let _ = w1.update(cx, |this, cx| this.install_local_plugin(cx));
                            },
                            move |id, next, _, cx| {
                                let _ = w2.update(cx, |this, cx| this.toggle_plugin(id, next, cx));
                            },
                            move |id, sc, _, cx| {
                                let _ = w3.update(cx, |this, cx| this.uninstall_plugin(id, sc, cx));
                            },
                        ))
                    })
                    .when(self.tab == MarketplaceTab::Marketplaces, |el| {
                        let mkt_name = self.active_mkt.clone().unwrap_or_default();
                        let w_br = cx.entity().downgrade();
                        let w_in = cx.entity().downgrade();
                        el.child(render_marketplace_tab(
                            &self.marketplaces,
                            &self.mkt_plugins,
                            &mkt_name,
                            &t,
                            cx,
                            move |mn, _, cx| {
                                let _ = w_br.update(cx, |this, cx| this.browse_mkt(mn, cx));
                            },
                            move |mn_c, pn_c, _, cx| {
                                let _ = w_in.update(cx, |this, cx| {
                                    this.install_from_mkt(mn_c, pn_c, cx);
                                });
                            },
                        ))
                    }),
            )
    }
}
