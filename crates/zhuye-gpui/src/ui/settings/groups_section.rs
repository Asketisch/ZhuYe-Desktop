//! 模型组（`[[model_group]]`）全功能配置与表单视图（持久化与探活异步逻辑拆至 `groups_ops`）。

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_config::{ZhuyeConfig, load_from_str};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::models::ProviderModelInfo;

use crate::app::HostRuntime;
use crate::stores::PreferencesStore;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::primitives::{badge_pill, danger_btn, pill_btn, theme, tr};

const ENDPOINTS: &[&str] = &["openai", "anthropic", "ollama", "google"];

/// `[[model_group]]` 编辑器实体（支持增删改设默认、列表探活、测试对话与故障切换偏好）。
pub struct GroupsSectionView {
    pub(crate) cfg: ZhuyeConfig,
    pub(crate) selected_id: Option<String>,
    pub(crate) creating_new: bool,
    pub(crate) endpoint: String,
    pub(crate) in_id: Entity<InputState>,
    pub(crate) in_label: Entity<InputState>,
    pub(crate) in_base_url: Entity<InputState>,
    pub(crate) in_api_key: Entity<InputState>,
    pub(crate) in_model: Entity<InputState>,
    pub(crate) in_auto_compact: Entity<InputState>,
    pub(crate) fetched_models: Vec<ProviderModelInfo>,
    pub(crate) chat_reply: Option<String>,
    pub(crate) busy: bool,
    pub(crate) error: Option<String>,
    loaded: bool,
}

impl GroupsSectionView {
    /// 构造模型组配置面板实体。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let in_id = cx.new(|cx| InputState::new(window, cx).placeholder("group-id (e.g. openai)"));
        let in_label =
            cx.new(|cx| InputState::new(window, cx).placeholder("Display label (optional)"));
        let in_base_url =
            cx.new(|cx| InputState::new(window, cx).placeholder("https://api.openai.com/v1"));
        let in_api_key =
            cx.new(|cx| InputState::new(window, cx).placeholder("sk-… (empty = no auth)"));
        let in_model = cx.new(|cx| InputState::new(window, cx).placeholder("Model ID or \"free\""));
        let in_auto_compact = cx.new(|cx| InputState::new(window, cx).placeholder("0.85"));

        Self {
            cfg: ZhuyeConfig::default(),
            selected_id: None,
            creating_new: false,
            endpoint: "openai".into(),
            in_id,
            in_label,
            in_base_url,
            in_api_key,
            in_model,
            in_auto_compact,
            fetched_models: Vec::new(),
            chat_reply: None,
            busy: false,
            error: None,
            loaded: false,
        }
    }

    /// 从宿主机重新载入配置并同步当前选中的模型组。
    pub fn reload_from_host(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.loaded = true;
        if let Some(host) = cx.try_global::<HostRuntime>() {
            let parsed = services::config::get_config(&host.agent)
                .ok()
                .and_then(|raw| load_from_str(&raw).ok())
                .unwrap_or_else(|| host.agent.cfg().read().clone());
            self.cfg = parsed;
            let active = self.cfg.active.group.clone();
            let first = self.cfg.model_group.first().map(|g| g.id.clone());
            let target = self
                .selected_id
                .clone()
                .filter(|id| self.cfg.model_group.iter().any(|g| &g.id == id))
                .or_else(|| active.filter(|id| self.cfg.model_group.iter().any(|g| &g.id == id)))
                .or(first);
            if let Some(id) = target {
                self.select_group(id, window, cx);
            } else {
                self.start_new(window, cx);
            }
        }
    }

    pub(crate) fn select_group(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.creating_new = false;
        self.selected_id = Some(id.clone());
        self.fetched_models.clear();
        self.chat_reply = None;
        self.error = None;
        if let Some(g) = self.cfg.model_group.iter().find(|g| g.id == id).cloned() {
            self.endpoint = g.endpoint.clone();
            self.in_id.update(cx, |s, cx| s.set_value(g.id, window, cx));
            self.in_label.update(cx, |s, cx| {
                s.set_value(g.label.unwrap_or_default(), window, cx)
            });
            self.in_base_url.update(cx, |s, cx| {
                s.set_value(g.base_url.unwrap_or_default(), window, cx)
            });
            self.in_api_key.update(cx, |s, cx| {
                s.set_value(g.api_key.unwrap_or_default(), window, cx)
            });
            self.in_model.update(cx, |s, cx| {
                s.set_value(g.model.unwrap_or_default(), window, cx)
            });
            let ac = g
                .auto_compact
                .map(|v| format!("{v:.2}"))
                .unwrap_or_else(|| "0.85".into());
            self.in_auto_compact
                .update(cx, |s, cx| s.set_value(ac, window, cx));
        }
        cx.notify();
    }

    pub(crate) fn start_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.creating_new = true;
        self.selected_id = None;
        self.endpoint = "openai".into();
        self.fetched_models.clear();
        self.chat_reply = None;
        self.error = None;
        self.in_id.update(cx, |s, cx| s.set_value("", window, cx));
        self.in_label
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.in_base_url
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.in_api_key
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.in_model
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.in_auto_compact
            .update(cx, |s, cx| s.set_value("0.85", window, cx));
        cx.notify();
    }
}

impl Render for GroupsSectionView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.loaded {
            self.reload_from_host(window, cx);
        }
        let t = theme(cx);
        let active_id = self.cfg.active.group.clone().unwrap_or_default();
        let failover_on = cx
            .try_global::<PreferencesStore>()
            .map(|p| p.snapshot().auto_failover)
            .unwrap_or(true);
        let sel_creds = self
            .selected_id
            .as_ref()
            .and_then(|sid| self.cfg.model_group.iter().find(|g| &g.id == sid))
            .map(|g| g.credentials.clone())
            .unwrap_or_default();

        div()
            .flex()
            .gap(px(14.0))
            .child(
                div()
                    .w(px(210.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        pill_btn("mg-add-new", "+ New Group", self.creating_new, &t).on_click(
                            cx.listener(|this, _, window, cx| this.start_new(window, cx)),
                        ),
                    )
                    .children(self.cfg.model_group.iter().map(|g| {
                        let gid = g.id.clone();
                        let selected =
                            self.selected_id.as_deref() == Some(&g.id) && !self.creating_new;
                        let lbl = if active_id == g.id {
                            format!("★ {}", g.display_label())
                        } else {
                            g.display_label().to_string()
                        };
                        pill_btn(format!("mg-nav-{}", g.id), lbl, selected, &t).on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.select_group(gid.clone(), window, cx)
                            }),
                        )
                    }))
                    .child(
                        div()
                            .mt(px(8.0))
                            .p(px(8.0))
                            .rounded(px(RADIUS_SM))
                            .bg(t.surface)
                            .border_1()
                            .border_color(t.line)
                            .child(
                                pill_btn("mg-failover", "Auto Failover", failover_on, &t).on_click(
                                    move |_, _, cx| {
                                        if let Some(p) = cx.try_global::<PreferencesStore>() {
                                            p.update(|d| d.auto_failover = !failover_on);
                                        }
                                        cx.refresh_windows();
                                    },
                                ),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .p(px(14.0))
                    .rounded(px(RADIUS_MD))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.line)
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .when_some(self.error.clone(), |el, e| {
                        el.child(
                            div()
                                .p(px(8.0))
                                .rounded(px(RADIUS_XS))
                                .bg(t.danger_bg)
                                .text_size(px(t.fs_xs))
                                .text_color(t.danger)
                                .child(e),
                        )
                    })
                    .when_some(self.chat_reply.clone(), |el, rep| {
                        el.child(
                            div()
                                .p(px(8.0))
                                .rounded(px(RADIUS_XS))
                                .bg(t.ok_bg)
                                .text_size(px(t.fs_xs))
                                .text_color(t.ok)
                                .child(format!("Chat OK: {rep}")),
                        )
                    })
                    .child(field_row("Group ID", Input::new(&self.in_id), &t))
                    .child(field_row("Label", Input::new(&self.in_label), &t))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(t.fs_xs))
                                    .text_color(t.fg_3)
                                    .child("Endpoint"),
                            )
                            .child(div().flex().items_center().gap(px(4.0)).children(
                                ENDPOINTS.iter().map(|ep| {
                                    pill_btn(format!("mg-ep-{ep}"), *ep, self.endpoint == *ep, &t)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.endpoint = (*ep).to_string();
                                            cx.notify();
                                        }))
                                }),
                            )),
                    )
                    .child(field_row("Base URL", Input::new(&self.in_base_url), &t))
                    .child(field_row(
                        "API Key",
                        Input::new(&self.in_api_key).mask_toggle(),
                        &t,
                    ))
                    .child(field_row("Default Model", Input::new(&self.in_model), &t))
                    .child(field_row(
                        "Auto Compact",
                        Input::new(&self.in_auto_compact),
                        &t,
                    ))
                    .when(!self.fetched_models.is_empty(), |el| {
                        el.child(
                            div()
                                .max_h(px(120.0))
                                .overflow_y_scrollbar()
                                .flex()
                                .flex_wrap()
                                .gap(px(4.0))
                                .children(self.fetched_models.iter().take(40).enumerate().map(
                                    |(i, m)| {
                                        let id = m.id.clone();
                                        pill_btn(format!("mg-pick-m-{i}"), &m.id, false, &t)
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                let id_c = id.clone();
                                                this.in_model.update(cx, |s, cx| {
                                                    s.set_value(id_c, window, cx)
                                                });
                                            }))
                                    },
                                )),
                        )
                    })
                    .when(!sel_creds.is_empty(), |el| {
                        el.child(div().flex().flex_wrap().gap(px(4.0)).children(
                            sel_creds.iter().map(|c| {
                                badge_pill(
                                    format!("cred:{} (w={})", c.label, c.weight),
                                    t.surface_2,
                                    t.fg_2,
                                    &t,
                                )
                            }),
                        ))
                    })
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        pill_btn("mg-test-m", "Fetch Models", false, &t).on_click(
                                            cx.listener(|this, _, _, cx| this.test_models(cx)),
                                        ),
                                    )
                                    .child(pill_btn("mg-test-c", "Test Chat", false, &t).on_click(
                                        cx.listener(|this, _, _, cx| this.test_chat(cx)),
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .when(self.selected_id.is_some() && !self.creating_new, |r| {
                                        let gid = self.selected_id.clone().unwrap_or_default();
                                        r.child(
                                            danger_btn("mg-del", tr("common.delete", cx), &t)
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.delete_selected(window, cx)
                                                })),
                                        )
                                        .child(
                                            pill_btn("mg-set-act", "Set Default", false, &t)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.persist_cfg(Some(gid.clone()), cx)
                                                })),
                                        )
                                    })
                                    .child(
                                        pill_btn(
                                            "mg-save",
                                            if self.busy {
                                                "Saving…"
                                            } else {
                                                "Save & Reload"
                                            },
                                            true,
                                            &t,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.persist_cfg(None, cx)
                                            }),
                                        ),
                                    ),
                            ),
                    ),
            )
    }
}

fn field_row(label: &str, input: impl IntoElement, t: &ZhuyeTheme) -> gpui_kit::Div {
    div()
        .flex()
        .items_center()
        .gap(px(10.0))
        .child(
            div()
                .w(px(110.0))
                .text_size(px(t.fs_xs))
                .text_color(t.fg_3)
                .child(label.to_string()),
        )
        .child(div().flex_1().child(input))
}
