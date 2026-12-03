//! 两栏系统设置主壳视图：右侧分区路由与配置保存协调（导航栏拆至 `nav_sidebar`）。

use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_config::{ZhuyeConfig, load_from_str};
use zhuye_desktop_host::services;

use crate::app::HostRuntime;
use crate::i18n::I18nState;
use crate::stores::types::ToastKind;
use crate::stores::{AgentStoreHandle, ShellUiHandle};
use crate::theme::tokens::RADIUS_MD;
use crate::ui::connect::{HooksPageView, KmsPanelView};
use crate::ui::knowledge::{
    MarketplacePageView, MarketplaceTab, McpPageView, MemoryPageView, PermissionsPageView,
};
use crate::ui::orchestration::AutomationPageView;
use crate::ui::orchestration::agents_tab::AgentsTabState;
use crate::ui::primitives::{theme, tr};
use crate::ui::settings::groups_section::GroupsSectionView;
use crate::ui::settings::nav_sidebar::render_settings_nav;
use crate::ui::settings::sections::{
    SettingsSectionState, render_advanced_section, render_appearance_section,
    render_behavior_section, render_general_section, render_personalization_section,
    serialize_and_validate_cfg,
};
use crate::ui::telemetry::UsagePageView;
use crate::widgets::code_diff::CodeViewerView;

/// 全屏两栏系统设置视图。
pub struct SettingsView {
    pub(crate) active_section: String,
    search_input: Entity<InputState>,
    state: SettingsSectionState,
    pub(crate) groups: Entity<GroupsSectionView>,
    memory: Entity<MemoryPageView>,
    mcp: Entity<McpPageView>,
    plugins: Entity<MarketplacePageView>,
    skills: Entity<MarketplacePageView>,
    agents: Option<Entity<AgentsTabState>>,
    automation: Option<Entity<AutomationPageView>>,
    kms: Option<Entity<KmsPanelView>>,
    hooks: Option<Entity<HooksPageView>>,
    usage: Option<Entity<UsagePageView>>,
    error: Option<String>,
    loaded: bool,
}

impl SettingsView {
    /// 构造系统设置页面并预创建核心子面板实体。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search_ph = tr("settingsPage.searchPlaceholder", cx);
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder(search_ph));
        cx.observe(&search_input, |_, _, cx| cx.notify()).detach();
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let ph = tr("settingsPage.searchPlaceholder", cx);
            this.search_input
                .update(cx, |st, cx| st.set_placeholder(ph, window, cx));
            cx.notify();
        })
        .detach();
        let instructions = cx.new(|cx| TextareaState::new(window, cx));
        let raw_toml_editor =
            cx.new(|cx| CodeViewerView::new("config.toml", "", false, window, cx));
        let permissions = cx.new(|cx| PermissionsPageView::new(true, window, cx));
        let groups = cx.new(|cx| GroupsSectionView::new(window, cx));
        let memory = cx.new(|cx| MemoryPageView::new(true, window, cx));
        let mcp = cx.new(|cx| McpPageView::new(true, window, cx));
        let plugins =
            cx.new(|cx| MarketplacePageView::new(true, MarketplaceTab::Plugins, window, cx));
        let skills =
            cx.new(|cx| MarketplacePageView::new(true, MarketplaceTab::Skills, window, cx));

        Self {
            active_section: "general".into(),
            search_input,
            state: SettingsSectionState {
                cfg: ZhuyeConfig::default(),
                cfg_info: None,
                pool_status: Vec::new(),
                update_info: None,
                instructions,
                raw_toml_editor,
                permissions,
            },
            groups,
            memory,
            mcp,
            plugins,
            skills,
            agents: None,
            automation: None,
            kms: None,
            hooks: None,
            usage: None,
            error: None,
            loaded: false,
        }
    }

    /// 从宿主机重新拉取配置文本、用户指令与运行状态。
    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.loaded = true;
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let raw = services::config::get_config(&host.agent).unwrap_or_default();
        self.state.cfg = load_from_str(&raw).unwrap_or_else(|_| host.agent.cfg().read().clone());
        self.state.raw_toml_editor.update(cx, |ed, cx| {
            ed.set_document("config.toml", &raw, window, cx)
        });
        let inst = services::config::get_user_instructions().unwrap_or_default();
        self.state
            .instructions
            .update(cx, |ta, cx| ta.set_value(inst, window, cx));
        self.state.cfg_info = Some(services::runtime_status::config_info(&host.agent));
        self.state.pool_status = services::runtime_status::credential_pool_status(&host.agent);
        self.groups
            .update(cx, |g, cx| g.reload_from_host(window, cx));
        cx.notify();
    }

    fn commit_cfg(&mut self, cfg: ZhuyeConfig, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let raw = match serialize_and_validate_cfg(&cfg) {
            Ok(s) => s,
            Err(e) => {
                self.error = Some(e);
                cx.notify();
                return;
            }
        };
        self.state.cfg = cfg;
        self.state.raw_toml_editor.update(cx, |ed, cx| {
            ed.set_document("config.toml", &raw, window, cx)
        });
        self.save_raw_toml(host, raw, cx);
    }

    fn save_raw_toml(&mut self, host: HostRuntime, raw: String, cx: &mut Context<Self>) {
        self.error = None;
        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(async move { services::config::save_config(&host.agent, &raw).await })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Ok(Err(e)) = res {
                    this.error = Some(e.msg);
                } else if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                    h.0.update(cx, |s, cx| {
                        crate::stores::reducer::push_toast(
                            &mut s.state,
                            ToastKind::Success,
                            tr("common.saved", cx),
                        );
                        cx.notify();
                    });
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn check_updates(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(async move {
                    services::maintenance::check_update(env!("CARGO_PKG_VERSION")).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Ok(info) = res {
                    this.state.update_info = Some(info);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_section_body(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let t = theme(cx);
        let weak_upd = cx.entity().downgrade();
        let weak_save_inst = cx.entity().downgrade();
        let weak_pers = cx.entity().downgrade();
        let weak_beh = cx.entity().downgrade();
        let weak_toml_save = cx.entity().downgrade();
        let weak_toml_rel = cx.entity().downgrade();

        match self.active_section.as_str() {
            "general" => render_general_section(&self.state, &t, cx, move |_, cx| {
                let _ = weak_upd.update(cx, |this, cx| this.check_updates(cx));
            }),
            "appearance" => render_appearance_section(&t, cx),
            "groups" => self.groups.clone().into_any_element(),
            "personalization" => render_personalization_section(
                &self.state,
                &t,
                cx,
                move |_, cx| {
                    let _ = weak_save_inst.update(cx, |this, cx| {
                        let txt = this.state.instructions.read(cx).value().to_string();
                        if let Err(e) = services::config::save_user_instructions(&txt) {
                            this.error = Some(e.msg);
                        } else if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                            h.0.update(cx, |s, cx| {
                                crate::stores::reducer::push_toast(
                                    &mut s.state,
                                    ToastKind::Success,
                                    tr("common.saved", cx),
                                );
                                cx.notify();
                            });
                        }
                        cx.notify();
                    });
                },
                move |on, w, cx| {
                    let _ = weak_pers.update(cx, |this, cx| {
                        let mut next = this.state.cfg.clone();
                        next.active.persona = Some(on);
                        this.commit_cfg(next, w, cx);
                    });
                },
            ),
            "behavior" => render_behavior_section(&self.state, &t, cx, move |next, w, cx| {
                let _ = weak_beh.update(cx, |this, cx| this.commit_cfg(next, w, cx));
            }),
            "memory" => div()
                .size_full()
                .min_h(px(0.0))
                .child(self.memory.clone())
                .into_any_element(),
            "mcp" => div()
                .size_full()
                .min_h(px(0.0))
                .child(self.mcp.clone())
                .into_any_element(),
            "plugins" => div()
                .size_full()
                .min_h(px(0.0))
                .child(self.plugins.clone())
                .into_any_element(),
            "skills" => div()
                .size_full()
                .min_h(px(0.0))
                .child(self.skills.clone())
                .into_any_element(),
            "advanced" => render_advanced_section(
                &self.state,
                &t,
                cx,
                move |_, cx| {
                    let _ = weak_toml_save.update(cx, |this, cx| {
                        if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
                            let raw = this
                                .state
                                .raw_toml_editor
                                .read(cx)
                                .current_text(cx)
                                .to_string();
                            this.save_raw_toml(host, raw, cx);
                        }
                    });
                },
                move |w, cx| {
                    let _ = weak_toml_rel.update(cx, |this, cx| this.reload(w, cx));
                },
            ),
            "agents" => {
                let v = self
                    .agents
                    .get_or_insert_with(|| cx.new(|cx| AgentsTabState::new(window, cx)))
                    .clone();
                div().size_full().min_h(px(0.0)).child(v).into_any_element()
            }
            "automation" => {
                let v = self
                    .automation
                    .get_or_insert_with(|| cx.new(|cx| AutomationPageView::new(true, window, cx)))
                    .clone();
                div().size_full().min_h(px(0.0)).child(v).into_any_element()
            }
            "kms" => {
                let v = self
                    .kms
                    .get_or_insert_with(|| cx.new(|cx| KmsPanelView::new(window, cx)))
                    .clone();
                div().size_full().min_h(px(0.0)).child(v).into_any_element()
            }
            "hooks" => {
                let v = self
                    .hooks
                    .get_or_insert_with(|| cx.new(|cx| HooksPageView::new(true, cx)))
                    .clone();
                div().size_full().min_h(px(0.0)).child(v).into_any_element()
            }
            "usage" => {
                let v = self
                    .usage
                    .get_or_insert_with(|| cx.new(|cx| UsagePageView::new(true, cx)))
                    .clone();
                div().size_full().min_h(px(0.0)).child(v).into_any_element()
            }
            _ => div().into_any_element(),
        }
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.loaded {
            self.reload(window, cx);
        }
        if let Some(tab) = cx
            .try_global::<ShellUiHandle>()
            .and_then(|h| h.0.read(cx).settings_tab.clone())
        {
            self.active_section = tab;
            if let Some(h) = cx.try_global::<ShellUiHandle>().cloned() {
                h.0.update(cx, |s, _| s.settings_tab = None);
            }
        }
        let t = theme(cx);
        let nav = render_settings_nav(&self.active_section, &self.search_input, &t, cx);

        let is_full_pane = matches!(
            self.active_section.as_str(),
            "memory"
                | "mcp"
                | "plugins"
                | "skills"
                | "agents"
                | "automation"
                | "kms"
                | "hooks"
                | "usage"
        );
        div()
            .id("zhuye-settings-page")
            .debug_selector(|| "zhuye-settings-page".into())
            .size_full()
            .flex()
            .bg(t.bg)
            .child(nav)
            .child(if self.active_section == "groups" {
                div()
                    .flex_1()
                    .h_full()
                    .overflow_hidden()
                    .px(px(26.0))
                    .py(px(22.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .when_some(self.error.clone(), |el, e| {
                        el.child(
                            div()
                                .px(px(14.0))
                                .py(px(8.0))
                                .rounded(px(RADIUS_MD))
                                .bg(t.danger_bg)
                                .text_size(px(t.fs_xs))
                                .text_color(t.danger)
                                .child(e),
                        )
                    })
                    .child(div().flex_1().min_h(px(0.0)).child(self.groups.clone()))
                    .into_any_element()
            } else {
                div()
                    .flex_1()
                    .h_full()
                    .overflow_hidden()
                    .p(px(18.0))
                    .child(
                        div()
                            .size_full()
                            .rounded(px(RADIUS_MD))
                            .bg(t.bg_2)
                            .border_1()
                            .border_color(t.line)
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .when_some(self.error.clone(), |el, e| {
                                el.child(
                                    div()
                                        .px(px(14.0))
                                        .py(px(8.0))
                                        .bg(t.danger_bg)
                                        .text_size(px(t.fs_xs))
                                        .text_color(t.danger)
                                        .child(e),
                                )
                            })
                            .child(if is_full_pane {
                                div()
                                    .flex_1()
                                    .min_h(px(0.0))
                                    .w_full()
                                    .overflow_hidden()
                                    .child(self.render_section_body(window, cx))
                                    .into_any_element()
                            } else {
                                div()
                                    .id("set-body-scroll")
                                    .flex_1()
                                    .min_h(px(0.0))
                                    .overflow_y_scrollbar()
                                    .p(px(20.0))
                                    .child(self.render_section_body(window, cx))
                                    .into_any_element()
                            }),
                    )
                    .into_any_element()
            })
    }
}
