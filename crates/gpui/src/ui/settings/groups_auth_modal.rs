//! 浏览器网页登录授权弹窗状态机（系统浏览器调起、异步轮询与回调确认）。

use std::collections::HashSet;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{Disableable as _, Sizable as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, Focusable, ParentElement as _, Styled as _, Window, div, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::auth::{
    AuthMethodOption, ProviderAuthStage, ProviderAuthStatus, StartProviderAuthRequest,
};

#[path = "groups_auth_modal_views.rs"]
mod views;

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::ui::primitives::{theme, tr};
use crate::ui::settings::groups_section::GroupsSectionView;
use views::render_auth_modal_body;

/// 单次网页授权弹窗的受控状态实体。
pub struct AuthModalState {
    groups_entity: Entity<GroupsSectionView>,
    group_id: String,
    preset_id: Option<String>,
    option: AuthMethodOption,
    flow_id: Option<String>,
    status: Option<ProviderAuthStatus>,
    action_error: Option<String>,
    pub(super) selected_candidates: HashSet<String>,
    committing: bool,
    opened_url_for_flow: Option<String>,
    synced_done_for_flow: Option<String>,
    pub(super) in_custom_host: Entity<InputState>,
    in_pasted_url: Entity<InputState>,
    poll_generation: u64,
}

impl Focusable for AuthModalState {
    fn focus_handle(&self, cx: &gpui_kit::App) -> gpui_kit::FocusHandle {
        self.in_pasted_url.focus_handle(cx)
    }
}

impl AuthModalState {
    fn new(
        groups_entity: Entity<GroupsSectionView>,
        group_id: String,
        preset_id: Option<String>,
        option: AuthMethodOption,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let ph_host = tr("settings.auth.customHostPh", cx);
        let ph_cb = tr("settings.auth.pastedPh", cx);
        let in_custom_host = cx.new(|cx| InputState::new(window, cx).placeholder(ph_host));
        let in_pasted_url = cx.new(|cx| InputState::new(window, cx).placeholder(ph_cb));
        let mut this = Self {
            groups_entity,
            group_id,
            preset_id,
            option,
            flow_id: None,
            status: None,
            action_error: None,
            selected_candidates: HashSet::new(),
            committing: false,
            opened_url_for_flow: None,
            synced_done_for_flow: None,
            in_custom_host,
            in_pasted_url,
            poll_generation: 0,
        };
        this.start_flow(None, window, cx);
        this
    }

    pub(crate) fn start_flow(
        &mut self,
        custom_host: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_active();
        self.action_error = None;
        self.selected_candidates.clear();
        self.committing = false;
        self.opened_url_for_flow = None;
        self.synced_done_for_flow = None;
        self.poll_generation = self.poll_generation.saturating_add(1);
        let poll_gen = self.poll_generation;

        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            self.action_error = Some("HostRuntime 未初始化".into());
            cx.notify();
            return;
        };
        let is_zh = cx
            .try_global::<I18nState>()
            .is_none_or(|st| st.locale == Locale::ZhCn);
        let req = StartProviderAuthRequest {
            group_id: self.group_id.clone(),
            preset_id: self.preset_id.clone(),
            method: self.option.method.clone(),
            custom_host: custom_host.filter(|h| !h.trim().is_empty()),
            zh_cn: is_zh,
        };
        match services::auth::start_provider_auth(host.agent.clone(), req) {
            Ok(initial) => {
                let fid = initial.flow_id.clone();
                self.flow_id = Some(fid.clone());
                self.status = Some(initial);
                self.spawn_poller(fid, poll_gen, window, cx);
            }
            Err(err) => {
                self.action_error = Some(err.msg);
            }
        }
        cx.notify();
    }

    fn spawn_poller(
        &self,
        flow_id: String,
        poll_gen: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(160))
                    .await;
                let Some(snapshot) = services::auth::poll_provider_auth(&flow_id) else {
                    break;
                };
                let mut should_stop = false;
                let updated = weak.update_in(cx, |this, window, cx| {
                    if this.poll_generation != poll_gen {
                        should_stop = true;
                        return;
                    }
                    this.apply_polled_status(snapshot, window, cx);
                    if let Some(ref st) = this.status {
                        should_stop = matches!(
                            st.state,
                            ProviderAuthStage::Succeeded { .. }
                                | ProviderAuthStage::Failed { .. }
                                | ProviderAuthStage::Canceled
                        );
                    }
                });
                if updated.is_err() || should_stop {
                    break;
                }
            }
        })
        .detach();
    }

    fn apply_polled_status(
        &mut self,
        snapshot: ProviderAuthStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let flow_id = snapshot.flow_id.clone();
        match &snapshot.state {
            ProviderAuthStage::AwaitingBrowser { authorize_url, .. } => {
                if self.opened_url_for_flow.as_deref() != Some(flow_id.as_str()) {
                    self.opened_url_for_flow = Some(flow_id.clone());
                    crate::os::open_safe_external_url(authorize_url, cx);
                }
            }
            ProviderAuthStage::AwaitingDeviceCode {
                verification_uri, ..
            } => {
                if self.opened_url_for_flow.as_deref() != Some(flow_id.as_str()) {
                    self.opened_url_for_flow = Some(flow_id.clone());
                    crate::os::open_safe_external_url(verification_uri, cx);
                }
            }
            ProviderAuthStage::AwaitingCandidateChoice { candidates, .. } => {
                if self.selected_candidates.is_empty() {
                    for c in candidates {
                        if c.selected_by_default {
                            self.selected_candidates.insert(c.candidate_id.clone());
                        }
                    }
                }
            }
            ProviderAuthStage::Succeeded {
                updated_group_id,
                message,
                ..
            } => {
                if self.synced_done_for_flow.as_deref() != Some(flow_id.as_str()) {
                    self.synced_done_for_flow = Some(flow_id.clone());
                    let gid = updated_group_id.clone();
                    let notice = message.clone();
                    self.groups_entity.update(cx, |view, cx| {
                        view.selected_id = Some(gid);
                        view.reload_from_host(window, cx);
                        view.notice = Some(notice);
                        cx.notify();
                    });
                }
            }
            _ => {}
        }
        self.status = Some(snapshot);
        cx.notify();
    }

    pub(super) fn submit_pasted_url(&mut self, cx: &mut Context<Self>) {
        let Some(ref fid) = self.flow_id else {
            return;
        };
        let url = self.in_pasted_url.read(cx).value().trim().to_string();
        match services::auth::submit_provider_auth_callback(fid, &url) {
            Ok(()) => self.action_error = None,
            Err(err) => self.action_error = Some(err.msg),
        }
        cx.notify();
    }

    fn confirm_candidates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fid) = self.flow_id.clone() else {
            return;
        };
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let ids: Vec<String> = self.selected_candidates.iter().cloned().collect();
        self.committing = true;
        self.action_error = None;
        cx.notify();

        cx.spawn_in(window, async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::auth::confirm_provider_auth_candidates(&agent, &fid, &ids).await
                })
                .await;
            let _ = weak.update_in(cx, |this, window, cx| {
                this.committing = false;
                match res {
                    Ok(Ok(done)) => this.apply_polled_status(done, window, cx),
                    Ok(Err(e)) => this.action_error = Some(e.msg),
                    Err(e) => this.action_error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn cancel_active(&self) {
        if let Some(ref fid) = self.flow_id {
            services::auth::cancel_provider_auth(fid);
        }
    }
}

/// 打开提供商网页登录授权模态弹窗。
pub(crate) fn open_provider_auth_dialog(
    groups_entity: Entity<GroupsSectionView>,
    group_id: String,
    preset_id: Option<String>,
    option: AuthMethodOption,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    let is_zh = cx
        .try_global::<I18nState>()
        .is_none_or(|st| st.locale == Locale::ZhCn);
    let title = if is_zh {
        option.title_zh
    } else {
        option.title_en
    };
    let state = cx.new(|cx| {
        AuthModalState::new(
            groups_entity,
            group_id,
            preset_id,
            option.clone(),
            window,
            cx,
        )
    });

    let cancel_state = state.clone();
    window.open_dialog(cx, move |dialog, _window, cx| {
        let t = theme(cx);
        let cancel_on_close = cancel_state.clone();
        let st_body = state.read(cx);
        let stage = st_body
            .status
            .as_ref()
            .map(|s| s.state.clone())
            .unwrap_or(ProviderAuthStage::Initializing);
        let action_err = st_body.action_error.clone();
        let committing = st_body.committing;
        let selected = st_body.selected_candidates.clone();
        let in_host = st_body.in_custom_host.clone();
        let in_pasted = st_body.in_pasted_url.clone();
        let supports_custom_host = st_body.option.supports_custom_host;

        let is_terminal = matches!(
            stage,
            ProviderAuthStage::Succeeded { .. }
                | ProviderAuthStage::Failed { .. }
                | ProviderAuthStage::Canceled
        );
        let is_choice = matches!(stage, ProviderAuthStage::AwaitingCandidateChoice { .. });

        let st_retry = state.clone();
        let st_cancel = state.clone();
        let st_confirm = state.clone();

        dialog
            .title(title.to_string())
            .width(px(520.0))
            .on_cancel(move |_, _window, cx| {
                cancel_on_close.read(cx).cancel_active();
                true
            })
            .child(render_auth_modal_body(
                &state,
                &stage,
                action_err.as_deref(),
                committing,
                &selected,
                &in_host,
                &in_pasted,
                supports_custom_host,
                &t,
                cx,
            ))
            .footer(
                DialogFooter::new()
                    .w_full()
                    .justify_between()
                    .child(div().when(
                        matches!(
                            stage,
                            ProviderAuthStage::Failed { .. } | ProviderAuthStage::Canceled
                        ),
                        |el| {
                            el.child(
                                Button::new("auth-dlg-retry")
                                    .outline()
                                    .small()
                                    .label(tr("settings.auth.retry", cx))
                                    .on_click(move |_, window, cx| {
                                        st_retry.update(cx, |this, cx| {
                                            let host = this
                                                .in_custom_host
                                                .read(cx)
                                                .value()
                                                .trim()
                                                .to_string();
                                            this.start_flow(Some(host), window, cx);
                                        });
                                    }),
                            )
                        },
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .when(is_choice, |el| {
                                let disabled = committing || selected.is_empty();
                                el.child(
                                    Button::new("auth-dlg-import")
                                        .primary()
                                        .small()
                                        .disabled(disabled)
                                        .label(tr("settings.auth.importSelected", cx))
                                        .on_click(move |_, window, cx| {
                                            st_confirm.update(cx, |this, cx| {
                                                this.confirm_candidates(window, cx);
                                            });
                                        }),
                                )
                            })
                            .child(
                                Button::new("auth-dlg-close")
                                    .ghost()
                                    .small()
                                    .label(tr(
                                        if is_terminal {
                                            "settings.auth.close"
                                        } else {
                                            "settings.auth.cancel"
                                        },
                                        cx,
                                    ))
                                    .on_click(move |_, window, cx| {
                                        if !is_terminal {
                                            st_cancel.read(cx).cancel_active();
                                        }
                                        window.close_dialog(cx);
                                    }),
                            ),
                    ),
            )
    });
}
