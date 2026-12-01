//! Composer 选择器弹出面板（工作区列表 / Git 分支 / 权限模式 / 模型组 / 思考深度 / Prompt 预设）。

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, Window, div, px,
};
use zhuye_desktop_host::services;
use zhuye_protocol::{PermissionMode, PromptAction, PromptSelection};

use crate::app::HostRuntime;
use crate::stores::policy::{write_permission_preference, write_prompt_selection};
use crate::stores::types::ToastKind;
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::theme::tokens::{RADIUS_MD, RADIUS_XS, ZhuyeTheme};
use crate::ui::input::pickers::{ActivePicker, ComposerPickersState};
use crate::ui::nav::NavController;
use crate::ui::primitives::{badge_pill, theme, tr};

/// 若有打开的选择器，渲染紧贴输入卡的浮动选择面板。
pub(crate) fn render_active_picker_popup(
    pickers: &gpui_kit::Entity<ComposerPickersState>,
    cx: &App,
) -> AnyElement {
    let t = theme(cx);
    let st = pickers.read(cx);
    let Some(kind) = st.active_picker else {
        return div().into_any_element();
    };
    let ent = pickers.clone();

    let mut rows: Vec<AnyElement> = Vec::new();
    match kind {
        ActivePicker::Workspace => {
            for ws in &st.workspaces {
                let p = ws.path.clone();
                let ent_c = ent.clone();
                rows.push(picker_row(
                    format!("ws-{}", ws.path),
                    format!("{} ({})", ws.label, ws.path),
                    &t,
                    move |_, cx| {
                        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
                            return;
                        };
                        let p2 = p.clone();
                        let e2 = ent_c.clone();
                        cx.spawn(async move |cx| {
                            let _ = host
                                .tokio
                                .spawn(async move {
                                    services::workspaces::set_workspace(&host.agent, p2, Some(true))
                                        .await
                                })
                                .await;
                            cx.update(|cx| {
                                e2.update(cx, |s, cx| {
                                    s.close(cx);
                                    s.refresh_all(cx);
                                });
                                NavController::trigger_session_refresh(cx);
                            });
                        })
                        .detach();
                    },
                ));
            }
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
                                .tokio
                                .spawn(async move { services::git::git_checkout(&bn) })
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
            for (wire, key, mode) in [
                ("auto", "composer.controls.perm.auto", PermissionMode::Auto),
                (
                    "prompt",
                    "composer.controls.perm.ask",
                    PermissionMode::Prompt,
                ),
                ("plan", "composer.controls.perm.plan", PermissionMode::Plan),
            ] {
                let ent_c = ent.clone();
                rows.push(picker_row(
                    format!("perm-{wire}"),
                    tr(key, cx),
                    &t,
                    move |_, cx| {
                        ent_c.update(cx, |s, cx| s.close(cx));
                        let sid = cx
                            .try_global::<AgentStoreHandle>()
                            .and_then(|h| h.0.read(cx).state.loaded_session_id.clone());
                        if let Some(prefs) = cx.try_global::<PreferencesStore>() {
                            write_permission_preference(prefs, sid.as_deref(), wire);
                        }
                        if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                            h.0.update(cx, |s, cx| {
                                s.state.permission_mode = wire.to_string();
                                cx.notify();
                            });
                        }
                        if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
                            cx.spawn(async move |_| {
                                let _ = host
                                    .tokio
                                    .spawn(async move {
                                        services::agent::set_permission_mode_typed(
                                            &host.agent,
                                            mode,
                                        )
                                        .await
                                    })
                                    .await;
                            })
                            .detach();
                        }
                    },
                ));
            }
        }
        ActivePicker::Model => {
            for tgt in &st.model_targets {
                let tgt = tgt.clone();
                let ent_c = ent.clone();
                rows.push(picker_row(
                    format!(
                        "mod-{}-{}",
                        tgt.group,
                        tgt.credential.as_deref().unwrap_or("")
                    ),
                    tgt.display.clone(),
                    &t,
                    move |_, cx| {
                        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
                            return;
                        };
                        let ent2 = ent_c.clone();
                        let g = tgt.group.clone();
                        let m = tgt.model.clone();
                        let c = tgt.credential.clone();
                        cx.spawn(async move |cx| {
                            let res = host
                                .tokio
                                .spawn(async move {
                                    services::config::set_model(&host.agent, g, m, c).await
                                })
                                .await;
                            cx.update(|cx| {
                                ent2.update(cx, |s, cx| {
                                    s.close(cx);
                                    s.refresh_all(cx);
                                });
                                if let Ok(Err(e)) = res
                                    && let Some(h) = cx.try_global::<AgentStoreHandle>().cloned()
                                {
                                    h.0.update(cx, |st, cx| {
                                        crate::stores::reducer::push_toast(
                                            &mut st.state,
                                            ToastKind::Error,
                                            e.msg,
                                        );
                                        cx.notify();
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
            let opts = st
                .effort
                .as_ref()
                .map(|e| e.supported.clone())
                .unwrap_or_else(|| vec!["low".into(), "medium".into(), "high".into()]);
            for lvl in opts {
                let lvl_c = lvl.clone();
                let ent_c = ent.clone();
                rows.push(picker_row(format!("eff-{lvl}"), lvl, &t, move |_, cx| {
                    let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
                        return;
                    };
                    let lv = lvl_c.clone();
                    let ent2 = ent_c.clone();
                    cx.spawn(async move |cx| {
                        let _ = host
                            .tokio
                            .spawn(
                                async move { services::effort::set_effort(&host.agent, &lv).await },
                            )
                            .await;
                        cx.update(|cx| {
                            ent2.update(cx, |s, cx| {
                                s.close(cx);
                                s.refresh_all(cx);
                            });
                        });
                    })
                    .detach();
                }));
            }
        }
        ActivePicker::Prompt => {
            let sid = cx
                .try_global::<AgentStoreHandle>()
                .and_then(|h| h.0.read(cx).state.loaded_session_id.clone());
            let layers = cx
                .try_global::<AgentStoreHandle>()
                .and_then(|h| {
                    h.0.read(cx)
                        .state
                        .prompt
                        .as_ref()
                        .map(|p| p.available.clone())
                })
                .unwrap_or_default();
            for (id_s, label, sel) in [
                ("default", "Default".to_string(), PromptSelection::Default),
                (
                    "auto",
                    "Auto match model".to_string(),
                    PromptSelection::Auto,
                ),
            ] {
                let ent_c = ent.clone();
                let sid_c = sid.clone();
                rows.push(picker_row(format!("pr-{id_s}"), label, &t, move |_, cx| {
                    apply_prompt_pick(sid_c.as_deref(), sel.clone(), &ent_c, cx);
                }));
            }
            for layer in layers {
                let ent_c = ent.clone();
                let sid_c = sid.clone();
                let layer_name = layer.clone();
                rows.push(picker_row(
                    format!("pr-layer-{layer}"),
                    layer_name.clone(),
                    &t,
                    move |_, cx| {
                        apply_prompt_pick(
                            sid_c.as_deref(),
                            PromptSelection::Manual {
                                profile: layer_name.clone(),
                            },
                            &ent_c,
                            cx,
                        );
                    },
                ));
            }
        }
    }

    if rows.is_empty() {
        rows.push(badge_pill(tr("common.none", cx), t.fill, t.fg_4, &t));
    }

    div()
        .id("composer-picker-popup")
        .max_h(px(220.0))
        .overflow_y_scrollbar()
        .p(px(4.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface_2)
        .border_1()
        .border_color(t.line_2)
        .flex()
        .flex_col()
        .gap(px(2.0))
        .children(rows)
        .into_any_element()
}

fn apply_prompt_pick(
    session_id: Option<&str>,
    selection: PromptSelection,
    ent: &gpui_kit::Entity<ComposerPickersState>,
    cx: &mut App,
) {
    ent.update(cx, |s, cx| s.close(cx));
    if let Some(prefs) = cx.try_global::<PreferencesStore>() {
        write_prompt_selection(prefs, session_id, selection.clone());
    }
    if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
        cx.spawn(async move |_| {
            let _ = host
                .tokio
                .spawn(async move {
                    services::prompts::prompt_command(
                        &host.agent,
                        PromptAction::Select {
                            selection: Some(selection),
                        },
                    )
                    .await
                })
                .await;
        })
        .detach();
    }
}

fn picker_row<F>(id: String, label: String, t: &ZhuyeTheme, on_click: F) -> AnyElement
where
    F: Fn(&mut Window, &mut App) + 'static,
{
    let hover = t.fill;
    div()
        .id(gpui_kit::SharedString::from(id))
        .px(px(8.0))
        .py(px(5.0))
        .rounded(px(RADIUS_XS))
        .text_size(px(t.fs_xs))
        .text_color(t.fg_2)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(label)
        .into_any_element()
}
