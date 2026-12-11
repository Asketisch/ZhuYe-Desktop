//! 供应商多账号凭据池管理与浏览器网页登录授权入口渲染。

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, IconName, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Styled as _, div, px,
};
use zhuye_config::schema::{CredentialConfig, ModelGroupSection};
use zhuye_desktop_host::services::auth::auth_methods_for_group;
use zhuye_desktop_host::services::models::resolve_preset_context;

#[path = "groups_credentials_ops.rs"]
mod ops;

pub use ops::CredentialQuotaState;

use crate::i18n::{I18nState, Locale};
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{tr, tr_vars};
use crate::ui::settings::groups_auth_modal::open_provider_auth_dialog;
use crate::ui::settings::groups_models_list::status_pill;
use crate::ui::settings::groups_section::GroupsSectionView;

/// 渲染浏览器网页登录授权栏与当前模型组的多账号凭据池列表。
pub(crate) fn render_credentials_and_auth_section(
    this: &GroupsSectionView,
    group: &ModelGroupSection,
    t: &ZhuyeTheme,
    cx: &mut Context<GroupsSectionView>,
) -> Option<AnyElement> {
    let gid = group.id.clone();
    let preset_id = this
        .catalog
        .providers
        .get(&gid)
        .and_then(|m| m.preset_id.clone());
    let active_region =
        resolve_preset_context(group, preset_id.as_deref()).and_then(|ctx| ctx.active_region);
    let auth_options = auth_methods_for_group(group, preset_id.as_deref(), active_region);
    let has_creds = !group.credentials.is_empty();

    if auth_options.is_empty() && !has_creds {
        return None;
    }

    let is_zh = cx
        .try_global::<I18nState>()
        .is_none_or(|st| st.locale == Locale::ZhCn);
    let groups_entity = cx.entity().clone();
    let preferred_label = if this.cfg.active.group.as_deref() == Some(gid.as_str()) {
        this.cfg.active.credential.clone()
    } else {
        None
    };

    let cred_rows: Vec<AnyElement> = if has_creds {
        group
            .credentials
            .iter()
            .enumerate()
            .map(|(idx, cred)| {
                let is_preferred = match preferred_label.as_deref() {
                    Some(pref) => cred.label == pref,
                    None => idx == 0,
                };
                render_credential_row(this, &gid, idx, cred, is_preferred, t, cx).into_any_element()
            })
            .collect()
    } else {
        Vec::new()
    };
    let cred_count = cred_rows.len();

    let auth_buttons: Vec<AnyElement> = auth_options
        .into_iter()
        .map(|opt| {
            let btn_label = if is_zh { opt.title_zh } else { opt.title_en };
            let opt_id = opt.id.clone();
            let opt_id_dbg = opt.id.clone();
            let entity_open = groups_entity.clone();
            let gid_open = gid.clone();
            let pid_open = preset_id.clone();
            Button::new(ElementId::Name(format!("grp-auth-btn-{opt_id}").into()))
                .outline()
                .small()
                .debug_selector(move || format!("grp-auth-btn-{opt_id_dbg}"))
                .label(btn_label)
                .on_click(move |_, window, cx| {
                    open_provider_auth_dialog(
                        entity_open.clone(),
                        gid_open.clone(),
                        pid_open.clone(),
                        opt.clone(),
                        window,
                        cx,
                    );
                })
                .into_any_element()
        })
        .collect();
    let has_auth_buttons = !auth_buttons.is_empty();

    Some(
        div()
            .id("grp-auth-and-creds")
            .debug_selector(|| "grp-auth-and-creds".into())
            .flex()
            .flex_col()
            .gap(px(10.0))
            .when(has_auth_buttons, |el| {
                el.child(
                    div()
                        .id("grp-browser-auth-bar")
                        .p(px(10.0))
                        .rounded(px(RADIUS_MD))
                        .bg(t.surface_2)
                        .border_1()
                        .border_color(t.line)
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(t.fs_sm))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.fg_2)
                                .child(tr("settings.auth.sectionTitle", cx)),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_4)
                                .child(tr("settings.auth.sectionHint", cx)),
                        )
                        .child(div().flex().flex_wrap().gap(px(8.0)).children(auth_buttons)),
                )
            })
            .when(has_creds, |el| {
                el.child(
                    div()
                        .id("grp-cred-pool")
                        .debug_selector(|| "grp-cred-pool".into())
                        .p(px(10.0))
                        .rounded(px(RADIUS_MD))
                        .bg(t.surface_2)
                        .border_1()
                        .border_color(t.line)
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(t.fs_sm))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.fg_2)
                                .child(tr_vars(
                                    "settings.credentials.poolTitle",
                                    &[("count", cred_count.to_string())],
                                    cx,
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_4)
                                .child(tr("settings.credentials.poolHint", cx)),
                        )
                        .children(cred_rows),
                )
            })
            .into_any_element(),
    )
}

fn render_credential_row(
    this: &GroupsSectionView,
    gid: &str,
    idx: usize,
    cred: &CredentialConfig,
    is_preferred: bool,
    t: &ZhuyeTheme,
    cx: &mut Context<GroupsSectionView>,
) -> impl IntoElement {
    let is_oauth = cred.api_key.starts_with("secret://");
    let is_team = cred.extra_headers.contains_key("Bigmodel-Organization");
    let quota_state = this.cred_quotas.get(&(gid.to_string(), cred.label.clone()));
    let has_quota = cred.quota.is_some();
    let loading_quota = matches!(quota_state, Some(CredentialQuotaState::Loading));

    let label = cred.label.clone();
    let gid_pref = gid.to_string();
    let lbl_pref = label.clone();
    let gid_quota = gid.to_string();
    let lbl_quota = label.clone();
    let gid_del = gid.to_string();
    let lbl_del = label.clone();

    let key_preview = if is_oauth {
        tr("settings.credentials.encryptedOAuth", cx)
    } else {
        mask_key_preview(&cred.api_key)
    };

    div()
        .id(("grp-cred-row", idx))
        .debug_selector(move || format!("grp-cred-row-{idx}"))
        .p(px(8.0))
        .rounded(px(RADIUS_SM))
        .bg(t.bg)
        .border_1()
        .border_color(if is_preferred { t.accent_line } else { t.line })
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .min_w(px(0.0))
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(t.fs_sm))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.fg)
                                .child(label),
                        )
                        .when(is_preferred, |el| {
                            el.child(status_pill(
                                tr("settings.credentials.preferred", cx),
                                t.accent_bg,
                                t.accent,
                                t,
                            ))
                        })
                        .child(status_pill(
                            tr(
                                if is_oauth {
                                    "settings.credentials.oauthBadge"
                                } else if is_team {
                                    "settings.credentials.teamBadge"
                                } else {
                                    "settings.credentials.keyBadge"
                                },
                                cx,
                            ),
                            t.surface_2,
                            t.fg_2,
                            t,
                        ))
                        .when_some(render_quota_badge(quota_state, t, cx), |el, badge| {
                            el.child(badge)
                        }),
                )
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_4)
                        .child(key_preview),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .when(!is_preferred, |el| {
                    el.child(
                        Button::new(("grp-cred-pref", idx))
                            .ghost()
                            .xsmall()
                            .label(tr("settings.credentials.setPreferred", cx))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.set_preferred_account(&gid_pref, &lbl_pref, window, cx);
                            })),
                    )
                })
                .when(has_quota, |el| {
                    el.child(
                        Button::new(("grp-cred-quota", idx))
                            .ghost()
                            .xsmall()
                            .disabled(loading_quota)
                            .label(tr(
                                if loading_quota {
                                    "settings.credentials.checkingQuota"
                                } else {
                                    "settings.credentials.checkQuota"
                                },
                                cx,
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.check_credential_quota(&gid_quota, &lbl_quota, cx);
                            })),
                    )
                })
                .child(
                    Button::new(("grp-cred-del", idx))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Delete)
                        .tooltip(tr("settings.credentials.remove", cx))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.delete_credential_account(&gid_del, &lbl_del, window, cx);
                        })),
                ),
        )
}

fn render_quota_badge(
    state: Option<&CredentialQuotaState>,
    t: &ZhuyeTheme,
    cx: &gpui_kit::App,
) -> Option<AnyElement> {
    match state? {
        CredentialQuotaState::Loading => None,
        CredentialQuotaState::Err(e) => {
            Some(status_pill(e.clone(), t.danger_bg, t.danger, t).into_any_element())
        }
        CredentialQuotaState::Ready(snap) => {
            if !snap.success {
                let msg = snap.error.clone().unwrap_or_else(|| "quota err".into());
                return Some(status_pill(msg, t.danger_bg, t.danger, t).into_any_element());
            }
            if let Some(u) = snap.utilization {
                let pct = format!("{u:.0}");
                return Some(
                    status_pill(
                        tr_vars("settings.credentials.quotaUsed", &[("pct", pct)], cx),
                        t.ok_bg,
                        t.ok,
                        t,
                    )
                    .into_any_element(),
                );
            }
            snap.balance.map(|b| {
                let amt = format!("{b:.2} {}", snap.currency.as_deref().unwrap_or(""));
                status_pill(
                    tr_vars(
                        "settings.credentials.quotaBalance",
                        &[("amount", amt.trim().to_string())],
                        cx,
                    ),
                    t.ok_bg,
                    t.ok,
                    t,
                )
                .into_any_element()
            })
        }
    }
}

fn mask_key_preview(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() <= 8 {
        return "••••••".into();
    }
    let head: String = trimmed.chars().take(4).collect();
    let tail: String = trimmed
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{head}••••{tail}")
}
