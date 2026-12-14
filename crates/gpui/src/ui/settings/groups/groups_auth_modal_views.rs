//! 浏览器网页登录授权弹窗各阶段主体与候选项视图渲染。

use std::collections::HashSet;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    ClipboardItem, ElementId, Entity, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Styled as _, div, px,
};
use zhuye_desktop_host::services::auth::{AuthorizedAccountCandidate, ProviderAuthStage};

use super::AuthModalState;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{tr, tr_vars};
use crate::ui::settings::groups_models_list::status_pill;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_auth_modal_body(
    state: &Entity<AuthModalState>,
    stage: &ProviderAuthStage,
    action_err: Option<&str>,
    _committing: bool,
    selected: &HashSet<String>,
    in_host: &Entity<InputState>,
    in_pasted: &Entity<InputState>,
    supports_custom_host: bool,
    t: &ZhuyeTheme,
    cx: &gpui_kit::App,
) -> impl IntoElement {
    let mono_font = cx.theme().mono_font_family.clone();
    div()
        .id("auth-modal-body")
        .debug_selector(|| "auth-modal-body".into())
        .flex()
        .flex_col()
        .gap(px(12.0))
        .when_some(action_err.map(str::to_string), |el, msg| {
            el.child(alert_box(msg, true, t))
        })
        .child(match stage {
            ProviderAuthStage::Initializing => {
                stage_text_box(tr("settings.auth.preparing", cx), t).into_any_element()
            }
            ProviderAuthStage::Exchanging { detail } => {
                stage_text_box(detail.clone(), t).into_any_element()
            }
            ProviderAuthStage::AwaitingBrowser {
                authorize_url,
                supports_pasted_callback,
                pasted_hint,
                ..
            } => {
                let open_url = authorize_url.clone();
                let copy_url = authorize_url.clone();
                let target_host = extract_url_host(authorize_url);
                let st_paste = state.clone();
                let hint = pasted_hint.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(stage_text_box(tr("settings.auth.waitingBrowser", cx), t))
                    .when_some(target_host, |el, host| {
                        el.child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_3)
                                .child(tr_vars(
                                    "settings.auth.browserHostHint",
                                    &[("host", host)],
                                    cx,
                                )),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                Button::new("auth-reopen-browser")
                                    .primary()
                                    .small()
                                    .label(tr("settings.auth.reopenBrowser", cx))
                                    .on_click(move |_, _, cx| {
                                        crate::os::open_safe_external_url(&open_url, cx);
                                    }),
                            )
                            .child(
                                Button::new("auth-copy-url")
                                    .outline()
                                    .small()
                                    .label(tr("settings.auth.copyUrl", cx))
                                    .on_click(move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            copy_url.clone(),
                                        ));
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_4)
                            .child(tr("settings.auth.browserSwitchHint", cx)),
                    )
                    .when(*supports_pasted_callback, |el| {
                        el.child(
                            div()
                                .p(px(10.0))
                                .rounded(px(RADIUS_MD))
                                .bg(t.surface_2)
                                .border_1()
                                .border_color(t.line)
                                .flex()
                                .flex_col()
                                .gap(px(8.0))
                                .child(div().text_size(px(t.fs_xs)).text_color(t.fg_3).child(hint))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(div().flex_1().child(Input::new(in_pasted)))
                                        .child(
                                            Button::new("auth-submit-pasted")
                                                .outline()
                                                .small()
                                                .label(tr("settings.auth.submitPasted", cx))
                                                .on_click(move |_, _, cx| {
                                                    st_paste.update(cx, |this, cx| {
                                                        this.submit_pasted_url(cx);
                                                    });
                                                }),
                                        ),
                                ),
                        )
                    })
                    .into_any_element()
            }
            ProviderAuthStage::AwaitingDeviceCode {
                verification_uri,
                user_code,
                ..
            } => {
                let open_url = verification_uri.clone();
                let copy_code = user_code.clone();
                let code_txt = user_code.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(px(t.fs_sm))
                            .text_color(t.fg_2)
                            .child(tr("settings.auth.devicePrompt", cx)),
                    )
                    .child(
                        div()
                            .px(px(14.0))
                            .py(px(12.0))
                            .rounded(px(RADIUS_MD))
                            .bg(t.surface_2)
                            .border_1()
                            .border_color(t.accent_line)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .font_family(mono_font)
                                    .text_size(px(t.fs_2xl))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(t.fg)
                                    .child(code_txt),
                            )
                            .child(
                                Button::new("auth-copy-code")
                                    .outline()
                                    .small()
                                    .label(tr("settings.auth.copyCode", cx))
                                    .on_click(move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            copy_code.clone(),
                                        ));
                                    }),
                            ),
                    )
                    .child(
                        div().flex().items_center().gap(px(8.0)).child(
                            Button::new("auth-open-device-page")
                                .primary()
                                .small()
                                .label(tr("settings.auth.openDevicePage", cx))
                                .on_click(move |_, _, cx| {
                                    crate::os::open_safe_external_url(&open_url, cx);
                                }),
                        ),
                    )
                    .into_any_element()
            }
            ProviderAuthStage::AwaitingCandidateChoice {
                account_label,
                candidates,
            } => render_candidates_step(state, account_label, candidates, selected, t, cx)
                .into_any_element(),
            ProviderAuthStage::Succeeded { message, .. } => {
                alert_box(message.clone(), false, t).into_any_element()
            }
            ProviderAuthStage::Failed { error } => {
                alert_box(error.clone(), true, t).into_any_element()
            }
            ProviderAuthStage::Canceled => {
                stage_text_box(tr("settings.auth.cancel", cx), t).into_any_element()
            }
        })
        .when(supports_custom_host, |el| {
            let st_host = state.clone();
            el.child(
                div()
                    .pt(px(4.0))
                    .border_t_1()
                    .border_color(t.line)
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().flex_1().child(Input::new(in_host).small()))
                    .child(
                        Button::new("auth-switch-host")
                            .ghost()
                            .small()
                            .label(tr("settings.auth.switchHost", cx))
                            .on_click(move |_, window, cx| {
                                st_host.update(cx, |this, cx| {
                                    let host =
                                        this.in_custom_host.read(cx).value().trim().to_string();
                                    this.start_flow(Some(host), window, cx);
                                });
                            }),
                    ),
            )
        })
}

fn render_candidates_step(
    state: &Entity<AuthModalState>,
    account_label: &str,
    candidates: &[AuthorizedAccountCandidate],
    selected: &HashSet<String>,
    t: &ZhuyeTheme,
    cx: &gpui_kit::App,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .text_size(px(t.fs_sm))
                .text_color(t.fg_2)
                .child(tr_vars(
                    "settings.auth.chooseCandidates",
                    &[("account", account_label.to_string())],
                    cx,
                )),
        )
        .children(candidates.iter().enumerate().map(|(idx, cand)| {
            let checked = selected.contains(&cand.candidate_id);
            let cid = cand.candidate_id.clone();
            let st_chk = state.clone();
            div()
                .p(px(10.0))
                .rounded(px(RADIUS_SM))
                .bg(t.surface_2)
                .border_1()
                .border_color(if checked { t.accent_line } else { t.line })
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    Checkbox::new(ElementId::Name(format!("auth-cand-{idx}").into()))
                        .checked(checked)
                        .label(format!("{} — {}", cand.label, cand.plan_name))
                        .on_change(move |next, _, cx| {
                            let id_copy = cid.clone();
                            st_chk.update(cx, |this, cx| {
                                if *next {
                                    this.selected_candidates.insert(id_copy);
                                } else {
                                    this.selected_candidates.remove(&id_copy);
                                }
                                cx.notify();
                            });
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .when(cand.is_team_plan, |el| {
                            el.child(status_pill(
                                tr("settings.auth.planTeamTag", cx),
                                t.accent_bg,
                                t.accent,
                                t,
                            ))
                        })
                        .when(cand.is_coding_plan && !cand.is_team_plan, |el| {
                            el.child(status_pill(
                                tr("settings.auth.planCodingTag", cx),
                                t.ok_bg,
                                t.ok,
                                t,
                            ))
                        }),
                )
        }))
}

fn stage_text_box(text: String, t: &ZhuyeTheme) -> impl IntoElement {
    div()
        .p(px(12.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface_2)
        .border_1()
        .border_color(t.line)
        .text_size(px(t.fs_sm))
        .text_color(t.fg_2)
        .child(text)
}

fn alert_box(text: String, is_err: bool, t: &ZhuyeTheme) -> impl IntoElement {
    div()
        .p(px(12.0))
        .rounded(px(RADIUS_MD))
        .bg(if is_err { t.danger_bg } else { t.ok_bg })
        .border_1()
        .border_color(if is_err { t.danger } else { t.ok })
        .text_size(px(t.fs_sm))
        .text_color(if is_err { t.danger } else { t.ok })
        .child(text)
}

fn extract_url_host(url: &str) -> Option<String> {
    let rest = url.split("://").nth(1)?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.split('@').next_back()?.split(':').next()?;
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}
