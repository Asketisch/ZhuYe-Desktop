//! 「完全访问（FullAccess）」权限安全确认弹窗与风险勾选护栏。

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::{Disableable as _, Icon, IconName, WindowExt as _};
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, FontWeight, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, Window, div, px,
};
use zhuye_desktop_host::services;
use zhuye_protocol::{ApprovalPolicy, PermissionMode};

use crate::app::HostRuntime;
use crate::stores::policy::{write_approval_policy, write_permission_preference};
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::theme::tokens::{RADIUS_MD, ZhuyeTheme};
use crate::ui::primitives::{theme, tr};

/// 「完全访问」确认弹窗受控状态（持有风险已阅勾选框与键盘焦点句柄）。
pub(crate) struct FullAccessConfirmState {
    acknowledged: bool,
    focus_handle: FocusHandle,
}

impl FullAccessConfirmState {
    fn new(cx: &mut Context<Self>) -> Self {
        Self {
            acknowledged: false,
            focus_handle: cx.focus_handle(),
        }
    }
}

impl Focusable for FullAccessConfirmState {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// 将用户选择的权限档位（工作模式 + 回合审批策略）持久化并同步到当前会话。
pub(crate) fn apply_permission_selection(
    mode: PermissionMode,
    policy: ApprovalPolicy,
    cx: &mut App,
) {
    let sid = cx
        .try_global::<AgentStoreHandle>()
        .and_then(|h| h.0.read(cx).state.loaded_session_id.clone());
    if let Some(prefs) = cx.try_global::<PreferencesStore>() {
        write_approval_policy(prefs, sid.as_deref(), policy);
        write_permission_preference(prefs, sid.as_deref(), mode.as_str());
    }
    if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
        h.0.update(cx, |s, cx| {
            s.state.permission_mode = mode.as_str().to_string();
            cx.notify();
        });
    }
    if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
        cx.spawn(async move |_| {
            let _ = host
                .tokio
                .spawn(async move {
                    if policy == ApprovalPolicy::FullAccess {
                        let _ = services::connect::ensure_full_access_network(&host.agent).await;
                    }
                    services::agent::set_permission_mode_typed(&host.agent, mode).await
                })
                .await;
        })
        .detach();
    }
}

/// 打开切换为「完全访问（FullAccess）」前的风险提示确认弹窗；仅在勾选风险确认并点击「确认启用」后生效。
pub(crate) fn open_full_access_confirm_dialog(window: &mut Window, cx: &mut App) {
    let return_focus = window.focused(cx);
    let state = cx.new(FullAccessConfirmState::new);
    let focused_once = std::cell::Cell::new(true);

    window.open_dialog(cx, move |dialog, window, cx| {
        if focused_once.replace(false) {
            state.focus_handle(cx).focus(window, cx);
        }
        let t = theme(cx);
        let acknowledged = state.read(cx).acknowledged;
        let st_check = state.clone();
        let st_ok = state.clone();
        let rf_cancel = return_focus.clone();
        let rf_btn_cancel = return_focus.clone();
        let rf_confirm = return_focus.clone();

        dialog
            .centered()
            .width(px(476.0))
            .overlay_closable(false)
            .title(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Icon::new(IconName::TriangleAlert)
                            .size(px(16.0))
                            .text_color(t.warn),
                    )
                    .child(tr("composer.controls.perm.fullConfirm.title", cx)),
            )
            .on_cancel(move |_, window, cx| {
                if let Some(handle) = &rf_cancel {
                    handle.focus(window, cx);
                }
                true
            })
            .on_ok(move |_, _, cx| {
                if !st_ok.read(cx).acknowledged {
                    return false;
                }
                apply_permission_selection(PermissionMode::Auto, ApprovalPolicy::FullAccess, cx);
                true
            })
            .child(render_warning_body(&st_check, acknowledged, &t, cx))
            .footer(
                DialogFooter::new()
                    .w_full()
                    .justify_end()
                    .gap(px(8.0))
                    .child(
                        Button::new("full-access-cancel-btn")
                            .ghost()
                            .debug_selector(|| "full-access-cancel-btn".into())
                            .label(tr("common.cancel", cx))
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                if let Some(handle) = &rf_btn_cancel {
                                    handle.focus(window, cx);
                                }
                            }),
                    )
                    .child(
                        Button::new("full-access-confirm-btn")
                            .danger()
                            .disabled(!acknowledged)
                            .debug_selector(|| "full-access-confirm-btn".into())
                            .label(tr("composer.controls.perm.fullConfirm.confirm", cx))
                            .on_click(move |_, window, cx| {
                                if !acknowledged {
                                    return;
                                }
                                apply_permission_selection(
                                    PermissionMode::Auto,
                                    ApprovalPolicy::FullAccess,
                                    cx,
                                );
                                window.close_dialog(cx);
                                if let Some(handle) = &rf_confirm {
                                    handle.focus(window, cx);
                                }
                            }),
                    ),
            )
    });
}

fn render_warning_body(
    state: &Entity<FullAccessConfirmState>,
    acknowledged: bool,
    t: &ZhuyeTheme,
    cx: &App,
) -> impl IntoElement {
    let st_toggle = state.clone();
    let card = div()
        .w_full()
        .rounded(px(RADIUS_MD))
        .bg(t.surface_2)
        .border_1()
        .border_color(t.line)
        .flex()
        .flex_col()
        .child(capability_row(
            IconName::Folder,
            t.accent,
            tr("composer.controls.perm.fullConfirm.filesTitle", cx),
            tr("composer.controls.perm.fullConfirm.filesDesc", cx),
            t,
        ))
        .child(div().h(px(1.0)).w_full().bg(t.line))
        .child(capability_row(
            IconName::SquareTerminal,
            t.warn,
            tr("composer.controls.perm.fullConfirm.termTitle", cx),
            tr("composer.controls.perm.fullConfirm.termDesc", cx),
            t,
        ))
        .child(div().h(px(1.0)).w_full().bg(t.line))
        .child(capability_row(
            IconName::Globe,
            t.accent,
            tr("composer.controls.perm.fullConfirm.netTitle", cx),
            tr("composer.controls.perm.fullConfirm.netDesc", cx),
            t,
        ));

    div()
        .id("full-access-confirm-dialog")
        .track_focus(&state.focus_handle(cx))
        .debug_selector(|| "full-access-confirm-dialog".into())
        .w_full()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .pb(px(4.0))
        .child(
            div()
                .text_size(px(t.fs_sm))
                .text_color(t.fg_2)
                .child(tr("composer.controls.perm.fullConfirm.subtitle", cx)),
        )
        .child(card)
        .child(
            div()
                .text_size(px(t.fs_xs))
                .text_color(t.fg_3)
                .child(tr("composer.controls.perm.fullConfirm.footerNote", cx)),
        )
        .child(
            Checkbox::new("full-access-ack-checkbox")
                .debug_selector(|| "full-access-ack-checkbox".into())
                .checked(acknowledged)
                .label(tr("composer.controls.perm.fullConfirm.ack", cx))
                .on_click(move |next, _, cx| {
                    st_toggle.update(cx, |this, cx| {
                        this.acknowledged = *next;
                        cx.notify();
                    });
                }),
        )
}

fn capability_row(
    icon: IconName,
    icon_color: Hsla,
    title: String,
    desc: String,
    t: &ZhuyeTheme,
) -> gpui_kit::Div {
    div()
        .w_full()
        .px(px(12.0))
        .py(px(10.0))
        .flex()
        .items_start()
        .gap(px(10.0))
        .child(
            div()
                .pt(px(2.0))
                .flex_shrink_0()
                .child(Icon::new(icon).size(px(16.0)).text_color(icon_color)),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(t.fs_sm))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.fg)
                        .child(title),
                )
                .child(div().text_size(px(t.fs_xs)).text_color(t.fg_3).child(desc)),
        )
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, px};
    use zhuye_protocol::ApprovalPolicy;

    use crate::i18n::{I18nState, Locale};
    use crate::stores::PreferencesStore;
    use crate::stores::policy::read_approval_policy;
    use crate::ui::tests::boot_ui_harness;

    fn settle(vcx: &mut VisualTestContext) {
        vcx.run_until_parked();
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        vcx.run_until_parked();
    }

    fn click(vcx: &mut VisualTestContext, sel: &'static str) {
        let b = vcx
            .debug_bounds(sel)
            .unwrap_or_else(|| panic!("missing `{sel}`"));
        vcx.simulate_click(b.center(), Modifiers::default());
        settle(vcx);
    }

    #[gpui_kit::test]
    async fn full_access_confirm_dialog_blocks_until_acknowledged_and_supports_cancel(
        cx: &mut TestAppContext,
    ) {
        let _shell = boot_ui_harness(cx);
        let win = cx.windows()[0];
        let mut vcx = VisualTestContext::from_window(win, cx);
        vcx.update(|_, cx| {
            cx.set_global(I18nState {
                locale: Locale::ZhCn,
            });
            cx.set_reduce_motion(true);
        });
        vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
        settle(&mut vcx);

        // 1. 选择「完全访问」时先弹出风险确认窗，且尚未切换策略
        click(&mut vcx, "pick-perm");
        click(&mut vcx, "perm-full_access");
        assert!(
            vcx.debug_bounds("full-access-confirm-dialog").is_some(),
            "切换到完全访问时必须弹出安全风险提示弹窗"
        );
        vcx.read(|cx| {
            assert_eq!(
                read_approval_policy(cx.global::<PreferencesStore>(), None),
                ApprovalPolicy::Auto
            );
        });

        // 2. 未勾选风险确认时，点击禁用态「确认启用」不应关闭或生效
        click(&mut vcx, "full-access-confirm-btn");
        vcx.update(|window, cx| assert!(window.has_active_dialog(cx)));
        vcx.read(|cx| {
            assert_eq!(
                read_approval_policy(cx.global::<PreferencesStore>(), None),
                ApprovalPolicy::Auto
            );
        });

        // 3. 点击「取消」关闭弹窗并保持原权限
        click(&mut vcx, "full-access-cancel-btn");
        vcx.update(|window, cx| assert!(!window.has_active_dialog(cx)));

        // 4. 再次打开后按 Escape 关闭，仍保持原权限
        click(&mut vcx, "pick-perm");
        click(&mut vcx, "perm-full_access");
        vcx.simulate_keystrokes("escape");
        settle(&mut vcx);
        vcx.update(|window, cx| assert!(!window.has_active_dialog(cx)));
        vcx.read(|cx| {
            assert_eq!(
                read_approval_policy(cx.global::<PreferencesStore>(), None),
                ApprovalPolicy::Auto
            );
        });

        // 5. 勾选风险已知晓并点击「确认启用」，切换为 FullAccess 并同步放行沙箱出站网络
        click(&mut vcx, "pick-perm");
        click(&mut vcx, "perm-full_access");
        click(&mut vcx, "full-access-ack-checkbox");
        click(&mut vcx, "full-access-confirm-btn");
        vcx.update(|window, cx| assert!(!window.has_active_dialog(cx)));
        let rt = vcx.read(|cx| cx.global::<crate::app::HostRuntime>().tokio.clone());
        for _ in 0..8 {
            rt.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            });
            settle(&mut vcx);
        }
        vcx.read(|cx| {
            assert_eq!(
                read_approval_policy(cx.global::<PreferencesStore>(), None),
                ApprovalPolicy::FullAccess
            );
            assert!(
                cx.global::<crate::app::HostRuntime>()
                    .agent
                    .cfg()
                    .read()
                    .sandbox
                    .allow_network,
                "确认启用完全访问后应放行 [sandbox].allow_network，避免 bash 出站请求 EPERM"
            );
        });

        // 6. 已处于 FullAccess 时重复点击不再弹出确认框
        click(&mut vcx, "pick-perm");
        click(&mut vcx, "perm-full_access");
        vcx.update(|window, cx| assert!(!window.has_active_dialog(cx)));
    }
}
