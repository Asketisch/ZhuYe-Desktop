//! Chat 活动区与 Dock Agents 面板共用的内置浏览器实时预览卡片（复用 GPU 零拷贝帧）。

use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled, StyledImage as _, Window, div, img,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::browser::{self, BrowserEngineKind, LeaseStateDto};

use crate::app::HostRuntime;
use crate::stores::{BrowserGpuFrame, BrowserStoreHandle, DockTabKind, browser_store};
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::nav::ShellActions;
use crate::ui::primitives::{badge_pill, danger_btn, pill_btn, status_dot, theme, tr, tr_vars};

/// 独立订阅 [`BrowserStoreHandle`] 的嵌入式实时预览卡实体（隔离 60FPS 浏览器帧重绘，不牵连外部消息流）。
pub struct BrowserLivePreviewView {
    id_prefix: &'static str,
    preview_height: f32,
}

impl BrowserLivePreviewView {
    /// 构建独立受控浏览器实时预览实体并订阅 [`BrowserStoreHandle`]。
    pub fn new(id_prefix: &'static str, preview_height: f32, cx: &mut Context<Self>) -> Self {
        if let Some(br_store) = cx.try_global::<BrowserStoreHandle>().map(|h| h.0.clone()) {
            cx.observe(&br_store, |_, _, cx| cx.notify()).detach();
        }
        Self {
            id_prefix,
            preview_height,
        }
    }
}

impl Render for BrowserLivePreviewView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        render_browser_live_preview_card(self.id_prefix, self.preview_height, &t, cx)
            .unwrap_or_else(|| div().into_any_element())
    }
}

/// 将 [`BrowserGpuFrame`] 直接渲染为 `gpui_kit::surface`（macOS 零拷贝）或 `img`。
pub fn render_browser_gpu_frame(frame: &BrowserGpuFrame) -> AnyElement {
    match frame {
        BrowserGpuFrame::Image { image, .. } => img(image.clone())
            .size_full()
            .object_fit(ObjectFit::Contain)
            .into_any_element(),
        #[cfg(target_os = "macos")]
        BrowserGpuFrame::MacSurface { pixel_buffer, .. } => gpui_kit::surface(pixel_buffer.clone())
            .object_fit(ObjectFit::Contain)
            .size_full()
            .into_any_element(),
    }
}

/// 触发「接管页面（USER_TAKEOVER）」并切换到 Browser Dock 标签查看完整交互视图。
pub fn trigger_takeover(cx: &App) {
    let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
        return;
    };
    let agent = rt.agent.clone();
    rt.spawn(async move {
        let _ = browser::take_over_tab(&agent, None, Some("用户在预览卡发起接管".into())).await;
    });
}

/// 交还控制权给 Agent。
pub fn trigger_release_takeover(cx: &App) {
    let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
        return;
    };
    let agent = rt.agent.clone();
    rt.spawn(async move {
        let _ = browser::release_takeover(&agent, None).await;
    });
}

/// 立即停止 Agent 当前正在执行的浏览器操作。
pub fn trigger_stop_agent(cx: &App) {
    let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
        return;
    };
    let agent = rt.agent.clone();
    rt.spawn(async move {
        let _ = browser::stop_agent_action(&agent, None).await;
    });
}

/// 在右侧 Dock 中打开完整受控浏览器面板。
pub fn open_browser_dock(cx: &mut App) {
    ShellActions::open_dock_tab(DockTabKind::Browser, cx);
}

/// 若受控浏览器当前正在运行，返回可在 Chat 活动组或 Dock Agents 中嵌入的实时预览卡。
pub fn render_browser_live_preview_card(
    id_prefix: &'static str,
    preview_height: f32,
    t: &ZhuyeTheme,
    cx: &App,
) -> Option<AnyElement> {
    let store = browser_store(cx)?;
    let wb = store.workbench();
    if !wb.running {
        return None;
    }

    let active = store.active_tab();
    let frame = store.frame_for_active();
    let url = active
        .map(|tab| tab.url.clone())
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| tr("browser.live", cx));
    let lease = active
        .map(|tab| tab.lease.clone())
        .unwrap_or(LeaseStateDto::Idle);
    let is_agent = matches!(lease, LeaseStateDto::AgentActive { .. });
    let is_takeover = matches!(lease, LeaseStateDto::UserTakeover { .. });
    let action_hint = match &lease {
        LeaseStateDto::AgentActive { action_label, .. } => Some(action_label.clone()),
        LeaseStateDto::ParkedOpPending { summary, .. } => Some(summary.clone()),
        LeaseStateDto::UserTakeover { reason, .. } => reason.clone(),
        LeaseStateDto::Idle => None,
    };

    let (engine_label, engine_bg, engine_fg) = match wb.engine_kind {
        BrowserEngineKind::CefOsr => (tr("browser.engineCef", cx), t.ok_bg, t.ok),
        BrowserEngineKind::ExternalCdp => (tr("browser.engineCdp", cx), t.fill, t.fg_2),
    };

    let card_border = if is_agent {
        t.accent_line
    } else if is_takeover {
        t.warn
    } else {
        t.line
    };

    Some(
        div()
            .id(gpui_kit::SharedString::from(format!(
                "{id_prefix}-br-live-card"
            )))
            .w_full()
            .rounded(px(RADIUS_MD))
            .bg(t.surface_2)
            .border_1()
            .border_color(card_border)
            .p(px(8.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(status_dot(
                                format!("{id_prefix}-br-dot"),
                                7.0,
                                if is_agent {
                                    t.accent
                                } else if is_takeover {
                                    t.warn
                                } else {
                                    t.ok
                                },
                                is_agent,
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .overflow_hidden()
                                    .text_size(px(t.fs_xs))
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .text_color(t.fg_2)
                                    .child(url),
                            ),
                    )
                    .child(badge_pill(engine_label, engine_bg, engine_fg, t)),
            )
            .when_some(action_hint, |el, hint| {
                el.child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(if is_agent { t.accent } else { t.warn })
                        .child(hint),
                )
            })
            .child(
                div()
                    .id(gpui_kit::SharedString::from(format!(
                        "{id_prefix}-br-thumb"
                    )))
                    .w_full()
                    .h(px(preview_height))
                    .rounded(px(RADIUS_SM))
                    .bg(t.bg_2)
                    .border_1()
                    .border_color(t.line)
                    .overflow_hidden()
                    .cursor_pointer()
                    .on_click(|_, _, cx| open_browser_dock(cx))
                    .map(|box_div| match frame {
                        Some(gpu_frame) => box_div.child(render_browser_gpu_frame(gpu_frame)),
                        None => box_div.child(
                            div()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_4)
                                .child(tr("browser.previewWaiting", cx)),
                        ),
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(
                        pill_btn(
                            format!("{id_prefix}-br-open"),
                            tr("browser.openDetail", cx),
                            false,
                            t,
                        )
                        .on_click(|_, _, cx| open_browser_dock(cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .when(is_agent, |row| {
                                row.child(
                                    pill_btn(
                                        format!("{id_prefix}-br-takeover"),
                                        tr("browser.takeOver", cx),
                                        true,
                                        t,
                                    )
                                    .rounded(px(RADIUS_XS))
                                    .on_click(|_, _, cx| {
                                        trigger_takeover(cx);
                                        open_browser_dock(cx);
                                    }),
                                )
                                .child(
                                    danger_btn(
                                        format!("{id_prefix}-br-stop-agent"),
                                        tr("browser.stopAgent", cx),
                                        t,
                                    )
                                    .on_click(|_, _, cx| trigger_stop_agent(cx)),
                                )
                            })
                            .when(is_takeover, |row| {
                                row.child(
                                    pill_btn(
                                        format!("{id_prefix}-br-release"),
                                        tr("browser.releaseControl", cx),
                                        true,
                                        t,
                                    )
                                    .on_click(|_, _, cx| trigger_release_takeover(cx)),
                                )
                            }),
                    ),
            )
            .into_any_element(),
    )
}

/// 在全屏/面板画布之上叠加 Agent 光标指示点与一键 Take Over / Stop / Release 控制浮条。
pub fn render_canvas_lease_overlay(
    active_lease: &LeaseStateDto,
    rect: super::input::FrameRect,
    t: &ZhuyeTheme,
    cx: &App,
) -> Vec<AnyElement> {
    let mut layers = Vec::new();
    match active_lease {
        LeaseStateDto::AgentActive {
            action_label,
            cursor_norm,
            ..
        } => {
            if let Some((nx, ny)) = cursor_norm {
                let cx_px = (rect.left + rect.width * nx.clamp(0.0, 1.0)) as f32;
                let cy_px = (rect.top + rect.height * ny.clamp(0.0, 1.0)) as f32;
                layers.push(
                    div()
                        .absolute()
                        .left(px(cx_px - 6.0))
                        .top(px(cy_px - 6.0))
                        .w(px(12.0))
                        .h(px(12.0))
                        .rounded(px(99.0))
                        .bg(t.accent)
                        .border_2()
                        .border_color(t.white)
                        .into_any_element(),
                );
            }
            layers.push(
                div()
                    .absolute()
                    .right(px(10.0))
                    .bottom(px(10.0))
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(RADIUS_SM))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.accent_line)
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.accent)
                            .child(action_label.clone()),
                    )
                    .child(
                        pill_btn("canvas-takeover", tr("browser.takeOver", cx), true, t)
                            .on_click(|_, _, cx| trigger_takeover(cx)),
                    )
                    .child(
                        danger_btn("canvas-stop-agent", tr("browser.stopAgent", cx), t)
                            .on_click(|_, _, cx| trigger_stop_agent(cx)),
                    )
                    .into_any_element(),
            );
        }
        LeaseStateDto::UserTakeover { .. } => {
            layers.push(
                div()
                    .absolute()
                    .right(px(10.0))
                    .bottom(px(10.0))
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(RADIUS_SM))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.warn)
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.warn)
                            .child(tr("browser.userTakeoverActive", cx)),
                    )
                    .child(
                        pill_btn("canvas-release", tr("browser.releaseControl", cx), true, t)
                            .on_click(|_, _, cx| trigger_release_takeover(cx)),
                    )
                    .into_any_element(),
            );
        }
        LeaseStateDto::ParkedOpPending { .. } | LeaseStateDto::Idle => {}
    }
    layers
}

/// 在画布尚未收到画面或正在连接/导航加载时渲染清晰的状态占位与顶部进度指示。
pub fn render_canvas_status_layer(
    has_frame: bool,
    pending_target: Option<&str>,
    current_url: Option<&str>,
    tab_loading: bool,
    t: &ZhuyeTheme,
    cx: &App,
) -> Option<AnyElement> {
    let is_loading = pending_target.is_some() || tab_loading;
    let target_label = pending_target
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            current_url
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != "about:blank")
        });

    if has_frame {
        if !is_loading {
            return None;
        }
        let msg = target_label
            .map(|u| tr_vars("browser.loadingUrl", &[("url", u.to_string())], cx))
            .unwrap_or_else(|| tr("browser.connecting", cx));
        return Some(
            div()
                .id("br-loading-banner")
                .debug_selector(|| "br-loading-banner".into())
                .absolute()
                .top(px(0.0))
                .left(px(0.0))
                .right(px(0.0))
                .flex()
                .flex_col()
                .child(div().w_full().h(px(2.0)).bg(t.accent))
                .child(
                    div()
                        .mt(px(6.0))
                        .ml(px(8.0))
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded(px(RADIUS_XS))
                        .bg(t.surface)
                        .border_1()
                        .border_color(t.accent_line)
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(status_dot("br-loading-dot", 6.0, t.accent, true))
                        .child(div().text_size(px(t.fs_xs)).text_color(t.fg_2).child(msg)),
                )
                .into_any_element(),
        );
    }

    let (title, subtitle) = if is_loading {
        let msg = target_label
            .map(|u| tr_vars("browser.loadingUrl", &[("url", u.to_string())], cx))
            .unwrap_or_else(|| tr("browser.connecting", cx));
        (msg, tr("browser.previewWaiting", cx))
    } else {
        (tr("browser.emptyHint", cx), tr("browser.emptySub", cx))
    };

    Some(
        div()
            .id(if is_loading {
                "br-loading-empty"
            } else {
                "br-empty-placeholder"
            })
            .debug_selector(move || {
                if is_loading {
                    "br-loading-banner".into()
                } else {
                    "br-empty-placeholder".into()
                }
            })
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.0))
            .child(
                div()
                    .max_w(px(340.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.0))
                    .when(is_loading, |col| {
                        col.child(status_dot("br-empty-spin", 8.0, t.accent, true))
                    })
                    .child(
                        div()
                            .text_size(px(t.fs_sm))
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .text_color(if is_loading { t.fg } else { t.fg_2 })
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_4)
                            .child(subtitle),
                    ),
            )
            .into_any_element(),
    )
}
