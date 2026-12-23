//! Composer 选择器弹出面板（工作区列表 / Git 分支 / 权限模式 / 模型组 / 思考深度 / Prompt 预设）。

use gpui_kit::base::Popover;
use gpui_kit::component::Icon;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    Anchor, AnyElement, App, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_protocol::{ApprovalPolicy, PermissionMode};

use crate::app::HostRuntime;
use crate::stores::policy::read_approval_policy;
use crate::stores::types::ToastKind;
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::input::full_access_dialog::{
    apply_permission_selection, open_full_access_confirm_dialog,
};
use crate::ui::input::pickers::{ActivePicker, ComposerPickersState, ModelPickTarget};
use crate::ui::input::prompt_picker_popup::render_prompt_cascading_popup;
use crate::ui::nav::NavController;
use crate::ui::primitives::{badge_pill, named_debug_selector, theme, tr};

/// 构建并包装底栏选择器触发胶囊为其正上方弹出的 `Popover`。
pub(crate) fn render_footer_picker(
    pill_id: &'static str,
    label: String,
    kind: ActivePicker,
    anchor: Anchor,
    pickers: &gpui_kit::Entity<ComposerPickersState>,
    t: &ZhuyeTheme,
    cx: &App,
) -> AnyElement {
    let is_open = pickers.read(cx).active_picker == Some(kind);
    let shrinkable = kind == ActivePicker::Model;
    let hover = t.fill;
    let pill = div()
        .id(pill_id)
        .debug_selector(move || pill_id.to_string())
        .min_w(px(if shrinkable { 64.0 } else { 0.0 }))
        .max_w_full()
        .flex()
        .items_center()
        .gap(px(3.0))
        .px(px(7.0))
        .py(px(3.0))
        .rounded(px(RADIUS_SM))
        .bg(if is_open {
            t.accent_soft
        } else {
            t.bg.opacity(0.0)
        })
        .text_size(px(t.fs_xs))
        .text_color(if is_open { t.accent } else { t.fg_3 })
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(
            div()
                .min_w(px(0.0))
                .max_w(px(180.0))
                .truncate()
                .child(label),
        )
        .child(
            Icon::new(gpui_kit::component::IconName::ChevronDown)
                .size(px(10.0))
                .flex_shrink_0()
                .text_color(t.fg_4),
        );
    let pill = if shrinkable {
        pill.flex_shrink(1.0)
    } else {
        pill.flex_shrink_0()
    }
    .into_any_element();
    let popover_id = gpui_kit::SharedString::from(format!("{pill_id}-popover"));
    render_picker_popover(popover_id, kind, anchor, pickers, move |_, _| pill, cx)
}

/// 将任意选择器触发胶囊包装为紧贴其正上方弹出的 `Popover`（点击开关 / 失焦或 Esc 自动关闭）。
pub(crate) fn render_picker_popover<F>(
    popover_id: impl Into<gpui_kit::ElementId>,
    kind: ActivePicker,
    anchor: Anchor,
    pickers: &gpui_kit::Entity<ComposerPickersState>,
    trigger: F,
    cx: &App,
) -> AnyElement
where
    F: FnOnce(bool, &App) -> AnyElement + 'static,
{
    let is_open = pickers.read(cx).active_picker == Some(kind);
    let trigger_el = trigger(is_open, cx);
    let ent_open = pickers.clone();
    let ent_body = pickers.clone();
    Popover::new(popover_id)
        .anchor(anchor)
        .offset(px(6.0))
        .open(is_open)
        .on_open_change(move |open, _, cx| {
            ent_open.update(cx, |s, cx| {
                if *open {
                    s.open(kind, cx);
                } else {
                    s.close_if(kind, cx);
                }
            });
        })
        .trigger_with(move |_, _, _| trigger_el)
        .content(move |_, _, cx| render_picker_popup_body(&ent_body, kind, cx))
        .into_any_element()
}

/// 渲染具体选择器对应的浮动选择面板内容。
pub(crate) fn render_picker_popup_body(
    pickers: &gpui_kit::Entity<ComposerPickersState>,
    kind: ActivePicker,
    cx: &App,
) -> AnyElement {
    let t = theme(cx);
    let st = pickers.read(cx);
    let ent = pickers.clone();

    let mut rows: Vec<AnyElement> = Vec::new();
    match kind {
        ActivePicker::Workspace => {
            rows = super::workspace_picker::build_workspace_picker_rows(
                &ent,
                &st,
                &t,
                cx,
                |id, icon, label, theme, cb| {
                    picker_row_with_icon(id, icon, label, false, theme, move |w, cx| cb(w, cx))
                },
            );
        }
        ActivePicker::Branch => {
            for br in &st.branches {
                let bname = br.name.clone();
                let ent_c = ent.clone();
                rows.push(picker_row(
                    format!("br-{}", br.name),
                    if br.current {
                        format!("✓ {}", br.name)
                    } else {
                        br.name.clone()
                    },
                    &t,
                    move |_, cx| {
                        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
                            return;
                        };
                        let bn = bname.clone();
                        let e2 = ent_c.clone();
                        cx.spawn(async move |cx| {
                            let _ = host
                                .spawn_agent(|agent| async move {
                                    services::git::git_checkout_async(&agent, &bn).await
                                })
                                .await;
                            cx.update(|cx| {
                                e2.update(cx, |s, cx| {
                                    s.close(cx);
                                    s.refresh_all(cx);
                                });
                            });
                        })
                        .detach();
                    },
                ));
            }
        }
        ActivePicker::Permission => {
            for (wire, key, mode, policy) in [
                (
                    "prompt",
                    "composer.controls.perm.ask",
                    PermissionMode::Prompt,
                    ApprovalPolicy::Prompt,
                ),
                (
                    "auto",
                    "composer.controls.perm.auto",
                    PermissionMode::Auto,
                    ApprovalPolicy::Auto,
                ),
                (
                    "full_access",
                    "composer.controls.perm.full",
                    PermissionMode::Auto,
                    ApprovalPolicy::FullAccess,
                ),
            ] {
                let ent_c = ent.clone();
                rows.push(picker_row(
                    format!("perm-{wire}"),
                    tr(key, cx),
                    &t,
                    move |window, cx| {
                        ent_c.update(cx, |s, cx| s.close(cx));
                        let already_full = policy == ApprovalPolicy::FullAccess
                            && cx.try_global::<PreferencesStore>().is_some_and(|prefs| {
                                let sid = cx.try_global::<AgentStoreHandle>().and_then(|h| {
                                    h.0.read(cx).state().loaded_session_id().map(str::to_owned)
                                });
                                read_approval_policy(prefs, sid.as_deref())
                                    == ApprovalPolicy::FullAccess
                            });
                        if policy == ApprovalPolicy::FullAccess && !already_full {
                            open_full_access_confirm_dialog(window, cx);
                        } else {
                            apply_permission_selection(mode, policy, cx);
                        }
                    },
                ));
            }
        }
        ActivePicker::Model => {
            for (idx, tgt) in st.model_targets.iter().enumerate() {
                let tgt = tgt.clone();
                let ent_c = ent.clone();
                let active = is_active_model_target(
                    &st.current_model_spec,
                    st.current_credential.as_deref(),
                    &tgt,
                );
                let row_id = format!(
                    "mod-{idx}-{}-{}-{}",
                    tgt.group,
                    tgt.credential.as_deref().unwrap_or(""),
                    tgt.model
                );
                let label = if active {
                    format!("✓ {}", tgt.display)
                } else {
                    tgt.display.clone()
                };
                rows.push(picker_row_styled(
                    row_id,
                    label,
                    active,
                    &t,
                    move |_, cx| {
                        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
                            return;
                        };
                        let ent2 = ent_c.clone();
                        ent2.update(cx, |s, cx| s.close(cx));
                        let g = tgt.group.clone();
                        let m = tgt.model.clone();
                        let c = tgt.credential.clone();
                        let saved_new_prompt =
                            cx.try_global::<PreferencesStore>().and_then(|prefs| {
                                crate::stores::policy::read_prompt_selection(prefs, None)
                            });
                        cx.spawn(async move |cx| {
                            let res = host
                                .spawn_agent(|agent| async move {
                                    if let Some(sel) = saved_new_prompt.as_ref() {
                                        services::prompts::sync_unbound_prompt_selection(
                                            &agent, sel,
                                        );
                                    }
                                    services::config::set_model(&agent, g, m, c).await
                                })
                                .await;
                            cx.update(|cx| {
                                let ok_spec = match &res {
                                    Ok(Ok(spec)) if !spec.is_empty() => Some(spec.clone()),
                                    _ => None,
                                };
                                ent2.update(cx, |s, cx| {
                                    if let Some(spec) = ok_spec {
                                        s.current_model_spec = spec;
                                    }
                                    s.refresh_all(cx);
                                });
                                NavController::notify_model_config_changed(cx);
                                if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                                    h.0.update(cx, |st, cx| {
                                        st.refresh_goal_from_host(&host.agent, cx);
                                        if let Ok(Err(e)) = res {
                                            st.push_toast(ToastKind::Error, e.msg, cx);
                                        }
                                    });
                                }
                            });
                        })
                        .detach();
                    },
                ));
            }
        }
        ActivePicker::Effort => {
            let current_eff = st
                .effort
                .as_ref()
                .map(|e| e.requested.as_str())
                .unwrap_or("");
            let opts = st
                .effort
                .as_ref()
                .map(|e| e.supported.clone())
                .unwrap_or_else(|| vec!["low".into(), "medium".into(), "high".into()]);
            for lvl in opts {
                let active = !current_eff.is_empty() && current_eff.eq_ignore_ascii_case(&lvl);
                let label = if active {
                    format!("✓ {lvl}")
                } else {
                    lvl.clone()
                };
                let lvl_c = lvl.clone();
                let ent_c = ent.clone();
                rows.push(picker_row_styled(
                    format!("eff-{lvl}"),
                    label,
                    active,
                    &t,
                    move |_, cx| {
                        ent_c.update(cx, |s, cx| s.close(cx));
                        match services::effort::parse_effort(&lvl_c) {
                            Ok(effort) => {
                                crate::stores::session_effects::apply_effort_selection(effort, cx);
                                ent_c.update(cx, |s, cx| s.refresh_all(cx));
                            }
                            Err(err) => {
                                if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                                    h.0.update(cx, |s, cx| {
                                        s.push_toast(ToastKind::Error, err.msg, cx)
                                    });
                                }
                            }
                        }
                    },
                ));
            }
        }
        ActivePicker::Prompt => {
            return render_prompt_cascading_popup(pickers, &t, cx);
        }
    }

    if rows.is_empty() {
        rows.push(badge_pill(tr("common.none", cx), t.fill, t.fg_4, &t));
    }

    let is_model = matches!(kind, ActivePicker::Model);
    div()
        .id("composer-picker-popup")
        .debug_selector(|| "composer-picker-popup".into())
        .min_w(px(if is_model { 220.0 } else { 160.0 }))
        .max_w(px(if is_model { 400.0 } else { 340.0 }))
        .max_h(px(240.0))
        .overflow_y_scrollbar()
        .id(("composer-picker-scroll", kind as usize))
        .p(px(4.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface_2)
        .border_1()
        .border_color(t.line_2)
        .shadow_md()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .children(rows)
        .into_any_element()
}

pub(crate) fn is_active_model_target(
    current_spec: &str,
    current_credential: Option<&str>,
    tgt: &ModelPickTarget,
) -> bool {
    let (cur_group, cur_model) = current_spec.split_once('/').unwrap_or((current_spec, ""));
    let cur_cred = current_credential.map(str::trim).filter(|s| !s.is_empty());
    let tgt_cred = tgt.credential.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let cred_matches = match (tgt_cred, cur_cred) {
        (Some(tc), Some(cc)) => tc == cc,
        (Some(_), None) => false,
        (None, Some(_)) => false,
        (None, None) => true,
    };
    cur_group == tgt.group && (tgt.model.is_empty() || cur_model == tgt.model) && cred_matches
}

fn picker_row<F>(id: String, label: String, t: &ZhuyeTheme, on_click: F) -> AnyElement
where
    F: Fn(&mut Window, &mut App) + 'static,
{
    picker_row_styled(id, label, false, t, on_click)
}

fn picker_row_styled<F>(
    id: String,
    label: String,
    active: bool,
    t: &ZhuyeTheme,
    on_click: F,
) -> AnyElement
where
    F: Fn(&mut Window, &mut App) + 'static,
{
    picker_row_with_icon(id, None, label, active, t, on_click)
}

fn picker_row_with_icon<F>(
    id: String,
    icon: Option<(Icon, bool)>,
    label: String,
    active: bool,
    t: &ZhuyeTheme,
    on_click: F,
) -> AnyElement
where
    F: Fn(&mut Window, &mut App) + 'static,
{
    let hover = t.fill;
    let elem_id = gpui_kit::ElementId::from(gpui_kit::SharedString::from(id));
    named_debug_selector(
        div()
            .id(elem_id.clone())
            .px(px(8.0))
            .py(px(5.0))
            .rounded(px(RADIUS_XS))
            .flex()
            .items_center()
            .gap(px(6.0))
            .text_size(px(t.fs_xs))
            .font_weight(if active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            })
            .text_color(if active { t.accent } else { t.fg_2 })
            .bg(if active {
                t.accent_bg
            } else {
                t.surface.opacity(0.0)
            })
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_click(move |_, window, cx| on_click(window, cx))
            .when_some(icon, |row, (ic, use_accent)| {
                let tint = if use_accent { t.accent } else { t.fg_3 };
                row.child(ic.size(px(12.0)).text_color(tint))
            })
            .child(div().flex_1().min_w(px(0.0)).overflow_hidden().child(label)),
        &elem_id,
    )
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_model_target_matches_credential_dimension() {
        let cred_a = ModelPickTarget {
            group: "openai".into(),
            model: "gpt-4o".into(),
            credential: Some("key-a".into()),
            display: "OpenAI · gpt-4o (key-a)".into(),
        };
        let cred_b = ModelPickTarget {
            group: "openai".into(),
            model: "gpt-4o".into(),
            credential: Some("key-b".into()),
            display: "OpenAI · gpt-4o (key-b)".into(),
        };
        assert!(is_active_model_target(
            "openai/gpt-4o",
            Some("key-a"),
            &cred_a
        ));
        assert!(!is_active_model_target(
            "openai/gpt-4o",
            Some("key-a"),
            &cred_b
        ));
        assert!(!is_active_model_target("openai/gpt-4o", None, &cred_a));

        let no_cred = ModelPickTarget {
            group: "openai".into(),
            model: "gpt-4o".into(),
            credential: None,
            display: "OpenAI · gpt-4o".into(),
        };
        assert!(is_active_model_target("openai/gpt-4o", None, &no_cred));
        assert!(!is_active_model_target(
            "openai/gpt-4o",
            Some("key-a"),
            &no_cred
        ));
    }
}
