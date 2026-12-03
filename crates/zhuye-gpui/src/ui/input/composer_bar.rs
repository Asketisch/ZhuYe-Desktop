//! Composer 底部控制栏（加号弹层、权限/提示词/模型/思考强度胶囊、停止与一体化分体发送/锁定按钮）。
//!
//! 将发送与回车锁定收敛为一个分体按钮：左侧直接发送并直观展示当前回车/锁定状态，右侧箭头向上弹出模式菜单。
//! 当右侧 Dock 展开导致对话栏收窄时，底栏与左右分组支持自适应换行，确保分体发送按钮始终完整可见。

use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::Popover;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    Anchor, AnyElement, App, ClickEvent, ElementId, FocusHandle, FontWeight,
    InteractiveElement as _, IntoElement as _, ParentElement as _, StatefulInteractiveElement as _,
    Styled, Window, div, prelude::FluentBuilder as _, px,
};

use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::primitives::{icon_btn_tip, named_debug_selector, tr, with_tooltip};

/// 单击事件回调类型别名（避免深层泛型膨胀并消除 `clippy::type_complexity`）。
pub(super) type ClickCb = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
/// 弹层开关状态回调类型别名。
pub(super) type MenuOpenCb = Rc<dyn Fn(&bool, &mut Window, &mut App)>;
/// 发送模式选择回调类型别名。
pub(super) type SendModeCb = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// Composer 底栏渲染入参（与 `ComposerView` 内部字段解耦）。
pub(super) struct BottomBarProps<'a> {
    pub(super) plus_popover: AnyElement,
    pub(super) left_pickers: AnyElement,
    pub(super) right_pickers: AnyElement,
    pub(super) textarea_focus: FocusHandle,
    pub(super) send_on_enter: bool,
    pub(super) send_menu_open: bool,
    pub(super) is_running: bool,
    pub(super) is_steer: bool,
    pub(super) worktree_creating: bool,
    pub(super) can_send: bool,
    pub(super) t: &'a ZhuyeTheme,
}

/// Composer 底栏事件回调集合。
pub(super) struct BottomBarActions {
    pub(super) on_select_steer: SendModeCb,
    pub(super) on_send: ClickCb,
    pub(super) on_menu_open_change: MenuOpenCb,
    pub(super) on_select_send_on_enter: SendModeCb,
}

/// 渲染响应式 Composer 底部控制栏，防止窄栏场景下控件错位及分体发送按钮被裁切遮挡。
pub(super) fn render_composer_bottom_bar(
    props: BottomBarProps<'_>,
    actions: BottomBarActions,
    cx: &App,
) -> AnyElement {
    let t = props.t;
    let send_split = render_split_send_button(
        &props,
        actions.on_send,
        actions.on_menu_open_change,
        actions.on_select_send_on_enter,
        actions.on_select_steer,
        cx,
    );

    let action_btns = div()
        .ml_auto()
        .flex()
        .items_center()
        .gap(px(6.0))
        .flex_shrink_0()
        .when(props.is_running, |row| {
            row.child(
                icon_btn_tip(
                    "comp-stop",
                    IconName::Square,
                    true,
                    tr("composer.stop", cx),
                    t,
                )
                .on_click(|_, _, cx| {
                    if let (Some(host), Some(h)) = (
                        cx.try_global::<HostRuntime>().cloned(),
                        cx.try_global::<AgentStoreHandle>().cloned(),
                    ) {
                        h.0.update(cx, |s, _| {
                            s.interrupt(None, host.agent.clone());
                        });
                    }
                }),
            )
        })
        .child(send_split);

    div()
        .id("comp-bottom-bar")
        .debug_selector(|| "comp-bottom-bar".into())
        .w_full()
        .min_w(px(0.0))
        .px(px(10.0))
        .pt(px(4.0))
        .pb(px(8.0))
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .child(
            div()
                .flex_grow(1.0)
                .flex_shrink(1.0)
                .min_w(px(0.0))
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(4.0))
                .child(
                    div()
                        .min_w(px(0.0))
                        .flex()
                        .flex_nowrap()
                        .items_center()
                        .gap(px(4.0))
                        .flex_shrink_0()
                        .child(props.plus_popover)
                        .child(props.left_pickers),
                )
                .child(props.right_pickers),
        )
        .child(action_btns)
        .into_any_element()
}

/// 渲染一体化分体发送按钮：`[ (🔒) 发送 ⌘⏎ | ⌃ ]`，左侧提交并显示当前发送状态，右侧箭头向上弹出切换菜单。
fn render_split_send_button(
    props: &BottomBarProps<'_>,
    on_send: ClickCb,
    on_menu_open_change: MenuOpenCb,
    on_select_send_on_enter: SendModeCb,
    on_select_steer: SendModeCb,
    cx: &App,
) -> AnyElement {
    let t = props.t;
    let enabled = props.can_send && !props.worktree_creating;
    let locked = !props.send_on_enter;
    let send_label = if props.worktree_creating {
        tr("composer.worktree.creating", cx)
    } else if props.is_running {
        tr(
            if props.is_steer {
                "composer.mode.steer"
            } else {
                "composer.mode.queue"
            },
            cx,
        )
    } else {
        tr("composer.send", cx)
    };
    let shortcut_badge = if props.send_on_enter {
        "⏎"
    } else if cfg!(target_os = "macos") {
        "⌘⏎"
    } else {
        "Ctrl⏎"
    };
    let send_tip = if locked {
        tr("composer.sendHintLocked", cx)
    } else if cfg!(target_os = "macos") {
        tr("composer.sendHintMac", cx)
    } else {
        tr("composer.sendHintOther", cx)
    };

    let (split_bg, split_border, left_fg, left_hover, div_color, right_bg, right_fg, right_hover) =
        if enabled {
            (
                t.accent,
                t.accent,
                t.on_white,
                t.accent_hover,
                t.on_white.opacity(0.24),
                if props.send_menu_open {
                    t.accent_hover
                } else {
                    t.accent
                },
                t.on_white,
                t.accent_hover,
            )
        } else {
            (
                t.surface_2,
                t.line,
                t.fg_2,
                t.surface_2,
                t.line,
                if props.send_menu_open {
                    t.fill
                } else {
                    t.surface_2
                },
                if props.send_menu_open {
                    t.accent
                } else {
                    t.fg_2
                },
                t.fill,
            )
        };

    let send_btn = with_tooltip(
        named_debug_selector(
            div()
                .id("comp-send-btn")
                .flex()
                .items_center()
                .gap(px(4.0))
                .px(px(9.0))
                .py(px(4.0))
                .rounded_l(px(RADIUS_SM))
                .text_color(left_fg)
                .text_size(px(t.fs_sm))
                .font_weight(FontWeight::MEDIUM)
                .when(enabled, |s| {
                    s.cursor_pointer().hover(move |h| h.bg(left_hover))
                })
                .on_click(move |ev, w, cx| on_send(ev, w, cx))
                .when(locked, |b| {
                    b.child(
                        Icon::new(AssetIconName::Lock)
                            .size(px(11.0))
                            .text_color(left_fg),
                    )
                })
                .child(send_label)
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(left_fg.opacity(0.85))
                        .child(shortcut_badge),
                ),
            &ElementId::from("comp-send-btn"),
        ),
        send_tip,
    );

    let arrow_trigger = with_tooltip(
        named_debug_selector(
            div()
                .id("comp-send-menu-btn")
                .px(px(7.0))
                .py(px(4.0))
                .h_full()
                .rounded_r(px(RADIUS_SM))
                .bg(right_bg)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |s| s.bg(right_hover))
                .child(
                    Icon::new(AssetIconName::ChevronUp)
                        .size(px(12.0))
                        .text_color(right_fg),
                ),
            &ElementId::from("comp-send-menu-btn"),
        ),
        tr("composer.sendMenu.tip", cx),
    )
    .into_any_element();

    let t_pop = t.clone();
    let send_on_enter = props.send_on_enter;
    let is_running = props.is_running;
    let is_steer = props.is_steer;
    let menu_popover = Popover::new("comp-send-menu-popover")
        .anchor(Anchor::BottomRight)
        .offset(px(6.0))
        .open(props.send_menu_open)
        .track_focus(&props.textarea_focus)
        .on_open_change(move |open, w, cx| on_menu_open_change(open, w, cx))
        .trigger_with(move |_, _, _| arrow_trigger)
        .content(move |_, _, cx| {
            render_send_mode_menu(
                send_on_enter,
                is_running,
                is_steer,
                &t_pop,
                on_select_send_on_enter.clone(),
                on_select_steer.clone(),
                cx,
            )
        });

    named_debug_selector(
        div()
            .id("comp-send-split")
            .h(px(26.0))
            .flex()
            .items_stretch()
            .flex_shrink_0()
            .rounded(px(RADIUS_SM))
            .bg(split_bg)
            .border_1()
            .border_color(split_border)
            .child(send_btn)
            .child(
                div()
                    .w(px(1.0))
                    .h(px(16.0))
                    .my_auto()
                    .bg(div_color)
                    .flex_shrink_0(),
            )
            .child(menu_popover),
        &ElementId::from("comp-send-split"),
    )
    .into_any_element()
}

/// 渲染发送按钮上方弹出的发送模式（运行态排队/转向 + 回车/锁定）切换菜单。
fn render_send_mode_menu(
    send_on_enter: bool,
    is_running: bool,
    is_steer: bool,
    t: &ZhuyeTheme,
    on_select: SendModeCb,
    on_select_steer: SendModeCb,
    cx: &App,
) -> AnyElement {
    let lock_title = if cfg!(target_os = "macos") {
        tr("composer.sendMode.lockTitleMac", cx)
    } else {
        tr("composer.sendMode.lockTitleOther", cx)
    };
    let on_enter = on_select.clone();
    let on_lock = on_select;
    let on_queue = on_select_steer.clone();
    let on_steer = on_select_steer;

    div()
        .id("comp-send-menu-popup")
        .debug_selector(|| "comp-send-menu-popup".into())
        .w(px(268.0))
        .p(px(4.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface_2)
        .border_1()
        .border_color(t.line_2)
        .shadow_md()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .when(is_running, |col| {
            col.child(send_mode_menu_row(
                "comp-send-opt-queue",
                AssetIconName::GalleryVerticalEnd,
                tr("composer.mode.queue", cx),
                tr("composer.mode.queueHint", cx),
                !is_steer,
                t,
                move |w, cx| on_queue(false, w, cx),
            ))
            .child(send_mode_menu_row(
                "comp-send-opt-steer",
                AssetIconName::Play,
                tr("composer.mode.steer", cx),
                tr("composer.mode.steerHint", cx),
                is_steer,
                t,
                move |w, cx| on_steer(true, w, cx),
            ))
            .child(div().h(px(1.0)).mx(px(6.0)).my(px(2.0)).bg(t.line))
        })
        .child(send_mode_menu_row(
            "comp-send-opt-enter",
            AssetIconName::CornerDownLeft,
            tr("composer.sendMode.enterTitle", cx),
            tr("composer.sendMode.enterSub", cx),
            send_on_enter,
            t,
            move |w, cx| on_enter(true, w, cx),
        ))
        .child(send_mode_menu_row(
            "comp-send-opt-lock",
            AssetIconName::Lock,
            lock_title,
            tr("composer.sendMode.lockSub", cx),
            !send_on_enter,
            t,
            move |w, cx| on_lock(false, w, cx),
        ))
        .into_any_element()
}

fn send_mode_menu_row<F>(
    row_id: &'static str,
    icon: AssetIconName,
    title: String,
    subtitle: String,
    active: bool,
    t: &ZhuyeTheme,
    on_pick: F,
) -> AnyElement
where
    F: Fn(&mut Window, &mut App) + 'static,
{
    let id = ElementId::from(row_id);
    let hover = t.fill;
    let base_bg = if active {
        t.accent_soft
    } else {
        t.bg.opacity(0.0)
    };
    let icon_color = if active { t.accent } else { t.fg_3 };
    let title_color = if active { t.fg } else { t.fg_2 };

    named_debug_selector(
        div()
            .id(id.clone())
            .px(px(8.0))
            .py(px(6.0))
            .rounded(px(RADIUS_XS))
            .bg(base_bg)
            .flex()
            .items_start()
            .gap(px(8.0))
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_click(move |_, w, cx| on_pick(w, cx))
            .child(
                div()
                    .pt(px(2.0))
                    .flex_shrink_0()
                    .child(Icon::new(icon).size(px(13.0)).text_color(icon_color)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .font_weight(if active {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(title_color)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px((t.fs_xs - 1.0).max(10.0)))
                            .text_color(t.fg_3)
                            .child(subtitle),
                    ),
            )
            .when(active, |row| {
                row.child(
                    div().pt(px(2.0)).flex_shrink_0().child(
                        Icon::new(IconName::Check)
                            .size(px(12.0))
                            .text_color(t.accent),
                    ),
                )
            }),
        &id,
    )
    .into_any_element()
}
