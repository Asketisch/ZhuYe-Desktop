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
use zhuye_desktop_host::domain::download_mirrors::MirrorMode;
use zhuye_desktop_host::services::browser::{CefRuntimeStatus, PlaywrightCliStatus};
use zhuye_desktop_host::services::plugins::{
    AddMarketplaceKind, BundledPluginInfo, DiscoveredMarketplaceInfo, MarketplaceInfo,
    MarketplacePluginInfo, PluginInfo, PluginProfile, PluginUiHintInfo, PluginUserConfigField,
    PluginsConfiguredEvent,
};
use zhuye_desktop_host::services::skills::{SkillCandidateInfo, SkillInfo, SkillMarketEntryInfo};

use crate::i18n::I18nState;
use crate::stores::PreferencesStore;
use crate::ui::knowledge::marketplace_candidates::render_skill_candidates_card;
use crate::ui::knowledge::release_plugins_card::ReleasePluginsUiState;
use crate::ui::knowledge::skills_tab::{SkillsTabHandlers, SkillsTabState, render_skills_tab};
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
    pub(in crate::ui::knowledge) skills: Vec<SkillInfo>,
    pub(in crate::ui::knowledge) candidates: Vec<SkillCandidateInfo>,
    pub(in crate::ui::knowledge) ui_hints: Vec<PluginUiHintInfo>,
    pub(in crate::ui::knowledge) market_hits: Vec<SkillMarketEntryInfo>,
    pub(in crate::ui::knowledge) bundled_plugins: Vec<BundledPluginInfo>,
    pub(in crate::ui::knowledge) plugin_profile: PluginProfile,
    pub(in crate::ui::knowledge) plugin_caps: Option<PluginsConfiguredEvent>,
    pub(in crate::ui::knowledge) plugins: Vec<PluginInfo>,
    pub(in crate::ui::knowledge) disk_plugin_configs: HashMap<String, Vec<PluginUserConfigField>>,
    pub(in crate::ui::knowledge) disk_plugin_current_configs: HashMap<String, serde_json::Value>,
    pub(in crate::ui::knowledge) expanded_plugin_cfg: HashSet<String>,
    pub(in crate::ui::knowledge) plugin_bool_drafts: HashMap<(String, String), bool>,
    pub(in crate::ui::knowledge) plugin_cfg_inputs: HashMap<(String, String), Entity<InputState>>,
    pub(in crate::ui::knowledge) marketplaces: Vec<MarketplaceInfo>,
    pub(in crate::ui::knowledge) discovered_mkts: Vec<DiscoveredMarketplaceInfo>,
    pub(in crate::ui::knowledge) active_mkt: Option<String>,
    pub(in crate::ui::knowledge) mkt_plugins: Vec<MarketplacePluginInfo>,
    pub(in crate::ui::knowledge) mkt_add_kind: AddMarketplaceKind,
    pub(in crate::ui::knowledge) mkt_add_name: Entity<InputState>,
    pub(in crate::ui::knowledge) mkt_add_target: Entity<InputState>,
    expanded_skills: HashSet<String>,
    query_input: Entity<InputState>,
    install_repo: Entity<InputState>,
    pub(in crate::ui::knowledge) browser_mirror_input: Entity<InputState>,
    pub(in crate::ui::knowledge) mirror_mode: MirrorMode,
    pub(in crate::ui::knowledge) release_state: ReleasePluginsUiState,
    pub(in crate::ui::knowledge) cef_runtime: CefRuntimeStatus,
    pub(in crate::ui::knowledge) pw_status: PlaywrightCliStatus,
    pub(in crate::ui::knowledge) code_search:
        zhuye_desktop_host::services::plugins::CodeSearchStatusSnapshot,
    pub(in crate::ui::knowledge) installing_code_search: bool,
    pub(in crate::ui::knowledge) remote_connect:
        zhuye_desktop_host::services::plugins::RemoteConnectStatusSnapshot,
    pub(in crate::ui::knowledge) installing_remote_connect: bool,
    pub(in crate::ui::knowledge) busy: bool,
    pub(in crate::ui::knowledge) loaded: bool,
    pub(in crate::ui::knowledge) error: Option<String>,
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
        let initial_accel = cx
            .try_global::<PreferencesStore>()
            .map(|p| p.read(|d| d.download_accel.clone()))
            .unwrap_or_default();
        let mirror_ph = tr("marketplace.browserMirrorPh", cx);
        let initial_custom_mirror = initial_accel.custom_mirror.clone();
        let browser_mirror_input = cx.new(|cx| {
            let st = InputState::new(window, cx).placeholder(mirror_ph);
            match initial_custom_mirror.as_deref().filter(|s| !s.is_empty()) {
                Some(v) => st.default_value(v),
                None => st,
            }
        });
        cx.subscribe_in(
            &browser_mirror_input,
            window,
            |this, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    this.persist_download_accel(cx);
                }
            },
        )
        .detach();
        let mkt_name_ph = tr("marketplace.mktNamePh", cx);
        let mkt_target_ph = tr("marketplace.mktTargetPh", cx);
        let mkt_add_name = cx.new(|cx| InputState::new(window, cx).placeholder(mkt_name_ph));
        let mkt_add_target = cx.new(|cx| InputState::new(window, cx).placeholder(mkt_target_ph));
        if let Some(store_handle) = cx
            .try_global::<crate::stores::BrowserStoreHandle>()
            .map(|h| h.0.clone())
        {
            cx.observe(&store_handle, |_, _, cx| cx.notify()).detach();
        }
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let q_ph = tr("marketplace.searchPh", cx);
            let r_ph = tr("marketplace.repoPh", cx);
            let m_ph = tr("marketplace.browserMirrorPh", cx);
            let mn_ph = tr("marketplace.mktNamePh", cx);
            let mt_ph = tr("marketplace.mktTargetPh", cx);
            this.query_input
                .update(cx, |st, cx| st.set_placeholder(q_ph, window, cx));
            this.install_repo
                .update(cx, |st, cx| st.set_placeholder(r_ph, window, cx));
            this.browser_mirror_input
                .update(cx, |st, cx| st.set_placeholder(m_ph, window, cx));
            this.mkt_add_name
                .update(cx, |st, cx| st.set_placeholder(mn_ph, window, cx));
            this.mkt_add_target
                .update(cx, |st, cx| st.set_placeholder(mt_ph, window, cx));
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
            plugin_profile: PluginProfile::Standard,
            plugin_caps: None,
            plugins: Vec::new(),
            disk_plugin_configs: HashMap::new(),
            disk_plugin_current_configs: HashMap::new(),
            expanded_plugin_cfg: HashSet::new(),
            plugin_bool_drafts: HashMap::new(),
            plugin_cfg_inputs: HashMap::new(),
            marketplaces: Vec::new(),
            discovered_mkts: Vec::new(),
            active_mkt: None,
            mkt_plugins: Vec::new(),
            mkt_add_kind: AddMarketplaceKind::Github,
            mkt_add_name,
            mkt_add_target,
            expanded_skills: HashSet::new(),
            query_input,
            install_repo,
            browser_mirror_input,
            mirror_mode: initial_accel.mode,
            release_state: ReleasePluginsUiState::default(),
            cef_runtime: CefRuntimeStatus::default(),
            pw_status: PlaywrightCliStatus::default(),
            code_search: zhuye_desktop_host::services::plugins::CodeSearchStatusSnapshot::default(),
            installing_code_search: false,
            remote_connect: zhuye_desktop_host::services::plugins::RemoteConnectStatusSnapshot {
                version: env!("CARGO_PKG_VERSION").to_string(),
                description: String::new(),
                capabilities: "Sidecar + MCP + Skill + /remote /tailscale".to_string(),
                installed_id: None,
                installed_version: None,
                enabled: false,
                install_path: None,
                sidecar_running: false,
                sidecar_bin_path: None,
                status_port: None,
                target_triple: None,
                platform_supported: false,
                source_build_available: false,
                prebuilt_bin_path: None,
                status_message: String::new(),
            },
            installing_remote_connect: false,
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
                        el.child(self.render_plugins_section_tab(&t, cx))
                    })
                    .when(self.tab == MarketplaceTab::Marketplaces, |el| {
                        el.child(self.render_marketplaces_section_tab(&t, cx))
                    }),
            )
    }
}
