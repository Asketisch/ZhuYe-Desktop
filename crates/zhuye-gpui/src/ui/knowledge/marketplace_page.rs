//! Skills / Plugins / Marketplace 统一扩展中心（支持独立 `/marketplace` 与设置内嵌 Tab）。

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::browser::{CefRuntimeStatus, PlaywrightCliStatus};
use zhuye_desktop_host::services::plugins::{
    BundledPluginInfo, MarketplaceInfo, MarketplacePluginInfo, PluginInfo, PluginUiHintInfo,
    PluginUserConfigField,
};
use zhuye_desktop_host::services::skills::{SkillCandidateInfo, SkillInfo, SkillMarketEntryInfo};

use crate::i18n::I18nState;
use crate::stores::{BrowserStoreHandle, browser_store};
use crate::ui::knowledge::browser_runtime_card::{
    BrowserRuntimeCardHandlers, render_browser_runtime_card,
};
use crate::ui::knowledge::marketplace_candidates::{
    render_plugin_ui_hints_card, render_skill_candidates_card,
};
use crate::ui::knowledge::playwright_cli_card::{
    PlaywrightCliCardHandlers, render_playwright_cli_card,
};
use crate::ui::knowledge::plugins_tab::{PluginsTabHandlers, render_plugins_tab};
use crate::ui::knowledge::skills_tab::{
    SkillsTabHandlers, SkillsTabState, render_marketplace_tab, render_skills_tab,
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
    pub(crate) tab: MarketplaceTab,
    pub(super) skills: Vec<SkillInfo>,
    pub(super) candidates: Vec<SkillCandidateInfo>,
    pub(super) ui_hints: Vec<PluginUiHintInfo>,
    pub(super) market_hits: Vec<SkillMarketEntryInfo>,
    pub(super) bundled_plugins: Vec<BundledPluginInfo>,
    pub(super) plugins: Vec<PluginInfo>,
    pub(super) disk_plugin_configs: HashMap<String, Vec<PluginUserConfigField>>,
    pub(super) expanded_plugin_cfg: HashSet<String>,
    pub(super) plugin_bool_drafts: HashMap<(String, String), bool>,
    pub(super) plugin_cfg_inputs: HashMap<(String, String), Entity<InputState>>,
    pub(super) marketplaces: Vec<MarketplaceInfo>,
    pub(super) active_mkt: Option<String>,
    pub(super) mkt_plugins: Vec<MarketplacePluginInfo>,
    expanded_skills: HashSet<String>,
    query_input: Entity<InputState>,
    install_repo: Entity<InputState>,
    pub(super) browser_mirror_input: Entity<InputState>,
    pub(super) cef_runtime: CefRuntimeStatus,
    pub(super) pw_status: PlaywrightCliStatus,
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
        let mirror_ph = tr("marketplace.browserMirrorPh", cx);
        let browser_mirror_input = cx.new(|cx| InputState::new(window, cx).placeholder(mirror_ph));
        if let Some(store_handle) = cx.try_global::<BrowserStoreHandle>().map(|h| h.0.clone()) {
            cx.observe(&store_handle, |_, _, cx| cx.notify()).detach();
        }
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let q_ph = tr("marketplace.searchPh", cx);
            let r_ph = tr("marketplace.repoPh", cx);
            let m_ph = tr("marketplace.browserMirrorPh", cx);
            this.query_input
                .update(cx, |st, cx| st.set_placeholder(q_ph, window, cx));
            this.install_repo
                .update(cx, |st, cx| st.set_placeholder(r_ph, window, cx));
            this.browser_mirror_input
                .update(cx, |st, cx| st.set_placeholder(m_ph, window, cx));
            cx.notify();
        })
        .detach();

        Self {
            embedded,
            tab: initial_tab,
            skills: Vec::new(),
            candidates: Vec::new(),
            ui_hints: Vec::new(),
            market_hits: Vec::new(),
            bundled_plugins: Vec::new(),
            plugins: Vec::new(),
            disk_plugin_configs: HashMap::new(),
            expanded_plugin_cfg: HashSet::new(),
            plugin_bool_drafts: HashMap::new(),
            plugin_cfg_inputs: HashMap::new(),
            marketplaces: Vec::new(),
            active_mkt: None,
            mkt_plugins: Vec::new(),
            expanded_skills: HashSet::new(),
            query_input,
            install_repo,
            browser_mirror_input,
            cef_runtime: CefRuntimeStatus::default(),
            pw_status: PlaywrightCliStatus::default(),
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
        let (w_cp, w_cr) = (cx.entity().downgrade(), cx.entity().downgrade());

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
                                        &[(
                                            "count",
                                            (self.bundled_plugins.len() + self.plugins.len())
                                                .to_string(),
                                        )],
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
                        .child(render_skill_candidates_card(
                            &self.candidates,
                            &t,
                            cx,
                            move |name, _, cx| {
                                let _ =
                                    w_cp.update(cx, |this, cx| this.promote_candidate(name, cx));
                            },
                            move |name, _, cx| {
                                let _ = w_cr.update(cx, |this, cx| this.reject_candidate(name, cx));
                            },
                        ))
                    })
                    .when(self.tab == MarketplaceTab::Plugins, |el| {
                        let (w1, w2, w3, w4, w5, w6) = (
                            cx.entity().downgrade(),
                            cx.entity().downgrade(),
                            cx.entity().downgrade(),
                            cx.entity().downgrade(),
                            cx.entity().downgrade(),
                            cx.entity().downgrade(),
                        );
                        let (wb1, wb2, wb3) = (
                            cx.entity().downgrade(),
                            cx.entity().downgrade(),
                            cx.entity().downgrade(),
                        );
                        let (wp1, wp2, wp3) = (
                            cx.entity().downgrade(),
                            cx.entity().downgrade(),
                            cx.entity().downgrade(),
                        );
                        let cef_live = browser_store(cx)
                            .map(|s| s.cef_runtime().clone())
                            .filter(|c| {
                                c.install_progress_pct.is_some()
                                    || c.installed
                                    || c.message.is_some()
                            })
                            .unwrap_or_else(|| self.cef_runtime.clone());
                        let mut pw_live = browser_store(cx)
                            .map(|s| s.workbench().playwright_cli.clone())
                            .filter(|p| p.busy || p.cli_installed || p.message.is_some())
                            .unwrap_or_else(|| self.pw_status.clone());
                        if pw_live.node_version.is_none() {
                            pw_live.node_version = self.pw_status.node_version.clone();
                        }
                        el.child(render_browser_runtime_card(
                            &cef_live,
                            &self.browser_mirror_input,
                            &t,
                            cx,
                            BrowserRuntimeCardHandlers {
                                on_install_online: Rc::new(move |_, cx| {
                                    let _ = wb1.update(cx, |this, cx| {
                                        this.install_browser_runtime(cx);
                                    });
                                }),
                                on_import_offline: Rc::new(move |_, cx| {
                                    let _ = wb2.update(cx, |this, cx| {
                                        this.import_browser_runtime_archive(cx);
                                    });
                                }),
                                on_uninstall: Rc::new(move |_, cx| {
                                    let _ = wb3.update(cx, |this, cx| {
                                        this.uninstall_browser_runtime(cx);
                                    });
                                }),
                            },
                        ))
                        .child(render_playwright_cli_card(
                            &pw_live,
                            &t,
                            cx,
                            PlaywrightCliCardHandlers {
                                on_install_cli: Rc::new(move |_, cx| {
                                    let _ = wp1.update(cx, |this, cx| {
                                        this.install_playwright_cli_ext(cx);
                                    });
                                }),
                                on_install_browser: Rc::new(move |eng, _, cx| {
                                    let _ = wp2.update(cx, |this, cx| {
                                        this.install_playwright_browser_ext(eng, cx);
                                    });
                                }),
                                on_uninstall: Rc::new(move |_, cx| {
                                    let _ = wp3.update(cx, |this, cx| {
                                        this.uninstall_playwright_cli_ext(cx);
                                    });
                                }),
                            },
                        ))
                        .child(render_plugins_tab(
                            &self.bundled_plugins,
                            &self.plugins,
                            &self.disk_plugin_configs,
                            &self.expanded_plugin_cfg,
                            &self.plugin_bool_drafts,
                            &self.plugin_cfg_inputs,
                            &t,
                            cx,
                            PluginsTabHandlers {
                                on_install_local: Rc::new(move |_, cx| {
                                    let _ = w1.update(cx, |this, cx| this.install_local_plugin(cx));
                                }),
                                on_toggle: Rc::new(move |id, next, _, cx| {
                                    let _ =
                                        w2.update(cx, |this, cx| this.toggle_plugin(id, next, cx));
                                }),
                                on_uninstall: Rc::new(move |id, sc, _, cx| {
                                    let _ =
                                        w3.update(cx, |this, cx| this.uninstall_plugin(id, sc, cx));
                                }),
                                on_toggle_cfg: Rc::new(move |id, fields, w, cx| {
                                    let _ = w4.update(cx, |this, cx| {
                                        this.toggle_plugin_cfg_panel(id, fields, w, cx);
                                    });
                                }),
                                on_toggle_bool_field: Rc::new(move |id, key, val, _, cx| {
                                    let _ = w5.update(cx, |this, cx| {
                                        this.set_plugin_bool_field(id, key, val, cx);
                                    });
                                }),
                                on_save_cfg: Rc::new(move |id, fields, _, cx| {
                                    let _ = w6.update(cx, |this, cx| {
                                        this.save_plugin_cfg(id, fields, cx);
                                    });
                                }),
                            },
                        ))
                        .when(!self.ui_hints.is_empty(), |box_el| {
                            box_el.child(render_plugin_ui_hints_card(&self.ui_hints, &t, cx))
                        })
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
