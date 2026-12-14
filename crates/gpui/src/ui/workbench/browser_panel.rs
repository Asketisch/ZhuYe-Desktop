//! 受控浏览器全功能面板：多标签页、地址栏、接管仲裁、设备预设、CEF 按需升级、下载栏与端口扫描。

use gpui_kit::component::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::browser::{self, LeaseStateDto};
use zhuye_desktop_host::services::preview::{self, PortProbe};

use super::browser_panel_bars::{
    render_cef_banner, render_downloads_bar, render_ports_bar, render_secondary_toolbar,
    render_tab_strip,
};
use crate::app::HostRuntime;
use crate::stores::{BrowserStoreHandle, browser_store};
use crate::theme::tokens::{RADIUS_SM, RADIUS_XS};
use crate::ui::primitives::{icon_btn_tip, named_debug_selector, pill_btn, theme, tr};
use crate::widgets::browser::BrowserCanvasView;

/// 浏览器工具条 + 多标签页 + 本地服务端口扫描 + `BrowserCanvasView` 包装实体。
pub struct BrowserPanelView {
    browser: Entity<BrowserCanvasView>,
    url_input: Entity<InputState>,
    ports: Vec<PortProbe>,
    scanning_ports: bool,
    last_synced_url: String,
    last_submitted_raw: Option<String>,
    show_cef_banner: bool,
    has_system_browser: bool,
}

impl BrowserPanelView {
    pub fn new(
        browser: Entity<BrowserCanvasView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        if let Some(store_handle) = cx.try_global::<BrowserStoreHandle>().map(|h| h.0.clone()) {
            cx.observe(&store_handle, |_, _, cx| cx.notify()).detach();
        }
        cx.observe(&browser, |_, _, cx| cx.notify()).detach();
        let url_input = cx.new(|cx| InputState::new(window, cx).placeholder("https://…"));
        cx.subscribe_in(
            &url_input,
            window,
            move |this, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.submit_url_input(cx);
                }
            },
        )
        .detach();

        Self {
            browser,
            url_input,
            ports: Vec::new(),
            scanning_ports: false,
            last_synced_url: String::new(),
            last_submitted_raw: None,
            show_cef_banner: true,
            has_system_browser: browser::has_system_browser(),
        }
    }

    fn submit_url_input(&mut self, cx: &mut Context<Self>) {
        let raw = self.url_input.read(cx).value().to_string();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let target = trimmed.to_string();
        self.last_submitted_raw = Some(target.clone());
        self.browser.update(cx, |b, cx| b.navigate(target, cx));
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn set_has_system_browser(&mut self, available: bool) {
        self.has_system_browser = available;
    }

    #[cfg(test)]
    pub(crate) fn url_input_set_for_test(
        &mut self,
        url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let u = url.to_string();
        self.url_input
            .update(cx, |s, cx| s.set_value(u, window, cx));
    }

    /// 外部快捷入口（如空白新标签页输入 URL）触发：同步地址栏并启动/导航至目标地址。
    pub fn open_url(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        self.last_synced_url = url.clone();
        self.last_submitted_raw = None;
        let url_input_val = url.clone();
        self.url_input
            .update(cx, |s, cx| s.set_value(url_input_val, window, cx));
        self.browser.update(cx, |b, cx| b.open_url(url, cx));
        cx.notify();
    }

    pub fn scan_local_ports(&mut self, cx: &mut Context<Self>) {
        if self.scanning_ports {
            return;
        }
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.scanning_ports = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn(async move { preview::scan_ports(&[], &[]) })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.scanning_ports = false;
                if let Ok(list) = res {
                    this.ports = list.into_iter().filter(|p| p.open).collect();
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for BrowserPanelView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let status = self.browser.read(cx).status_snapshot(cx);
        let wb = browser_store(cx)
            .map(|s| s.workbench().clone())
            .unwrap_or_default();
        let device = self.browser.read(cx).device();
        let running = status.as_ref().is_some_and(|s| s.running);
        let is_busy = self.browser.read(cx).pending_action().is_some()
            || wb
                .active_tab_id
                .as_ref()
                .and_then(|id| wb.tabs.iter().find(|tab| &tab.tab_id == id))
                .is_some_and(|tab| tab.loading);
        let cur_url = status
            .as_ref()
            .and_then(|s| s.url.clone())
            .unwrap_or_default();
        let input_focused = self.url_input.focus_handle(cx).is_focused(window);
        let submit_settled = !is_busy
            && self
                .last_submitted_raw
                .as_deref()
                .is_some_and(|raw| raw == self.url_input.read(cx).value().trim());
        if !cur_url.is_empty()
            && cur_url != self.last_synced_url
            && (!input_focused || submit_settled)
        {
            self.last_synced_url = cur_url.clone();
            self.last_submitted_raw = None;
            let u = cur_url.clone();
            self.url_input
                .update(cx, |s, cx| s.set_value(u, window, cx));
        }

        let nav_error = self.browser.read(cx).last_error().map(str::to_string);
        let should_show_cef_banner = self.show_cef_banner
            && (wb.cef_runtime.has_error
                || (!wb.cef_runtime.installed && !self.has_system_browser));

        let active_lease = wb
            .active_tab_id
            .as_ref()
            .and_then(|id| wb.tabs.iter().find(|tab| &tab.tab_id == id))
            .map(|tab| tab.lease.clone())
            .unwrap_or(LeaseStateDto::Idle);
        let is_agent = matches!(active_lease, LeaseStateDto::AgentActive { .. });
        let is_takeover = matches!(active_lease, LeaseStateDto::UserTakeover { .. });
        let open_ports = self.ports.clone();

        div()
            .id("zhuye-browser-panel")
            .debug_selector(|| "zhuye-browser-panel".into())
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg)
            .when(!wb.tabs.is_empty(), |el| {
                el.child(render_tab_strip(self.browser.clone(), &wb, &t, cx))
            })
            .child(
                div()
                    .px(px(8.0))
                    .py(px(6.0))
                    .border_b_1()
                    .border_color(t.line)
                    .bg(t.surface)
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                icon_btn_tip(
                                    "br-back",
                                    IconName::ArrowLeft,
                                    false,
                                    tr("browser.back", cx),
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.browser.update(cx, |b, cx| b.go_back(cx));
                                    },
                                )),
                            )
                            .child(
                                icon_btn_tip(
                                    "br-fwd",
                                    IconName::ArrowRight,
                                    false,
                                    tr("browser.forward", cx),
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.browser.update(cx, |b, cx| b.go_forward(cx));
                                    },
                                )),
                            )
                            .child(
                                icon_btn_tip(
                                    "br-reload",
                                    IconName::RotateCw,
                                    false,
                                    tr("browser.refresh", cx),
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.browser.update(cx, |b, cx| b.reload_page(cx));
                                    },
                                )),
                            )
                            .child(named_debug_selector(
                                div()
                                    .id("br-url-input")
                                    .flex_1()
                                    .min_w(px(120.0))
                                    .child(Input::new(&self.url_input)),
                                &gpui_kit::ElementId::from("br-url-input"),
                            ))
                            .child(
                                pill_btn(
                                    if is_busy { "br-stop-load" } else { "br-go" },
                                    if is_busy {
                                        tr("browser.stopLoading", cx)
                                    } else {
                                        tr("browser.go", cx)
                                    },
                                    is_busy,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        if is_busy {
                                            this.browser.update(cx, |b, cx| b.stop_loading(cx));
                                        } else {
                                            this.submit_url_input(cx);
                                        }
                                    },
                                )),
                            )
                            .child(
                                pill_btn(
                                    "br-start-stop",
                                    if running {
                                        tr("browser.stop", cx)
                                    } else {
                                        tr("browser.start", cx)
                                    },
                                    running && !is_agent && !is_takeover,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.browser.update(cx, |b, cx| {
                                            if running {
                                                b.stop_browser(cx);
                                            } else {
                                                b.start_browser(cx);
                                            }
                                        });
                                    },
                                )),
                            ),
                    )
                    .child({
                        let weak_panel = cx.entity().downgrade();
                        render_secondary_toolbar(
                            self.browser.clone(),
                            &wb,
                            device,
                            self.scanning_ports,
                            running,
                            is_agent,
                            is_takeover,
                            move |_, cx| {
                                let _ = weak_panel.update(cx, |p, cx| p.scan_local_ports(cx));
                            },
                            &t,
                            cx,
                        )
                    }),
            )
            .when(should_show_cef_banner, |el| {
                let weak_panel = cx.entity().downgrade();
                el.when_some(
                    render_cef_banner(
                        &wb,
                        move |_, cx| {
                            let _ = weak_panel.update(cx, |p, cx| {
                                p.show_cef_banner = false;
                                cx.notify();
                            });
                        },
                        &t,
                        cx,
                    ),
                    |container, banner| container.child(banner),
                )
            })
            .when_some(nav_error, |el, err_msg| {
                let bar_id = gpui_kit::ElementId::from("br-error-bar");
                let dismiss_id = gpui_kit::ElementId::from("br-error-dismiss");
                el.child(named_debug_selector(
                    div()
                        .id(bar_id.clone())
                        .px(px(10.0))
                        .py(px(5.0))
                        .border_b_1()
                        .border_color(t.line)
                        .bg(t.danger_bg)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(t.fs_xs))
                                .text_color(t.danger)
                                .child(err_msg),
                        )
                        .child(named_debug_selector(
                            div()
                                .id(dismiss_id.clone())
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded(px(RADIUS_XS))
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_4)
                                .cursor_pointer()
                                .hover(|s| s.bg(t.fill).text_color(t.fg))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.browser.update(cx, |b, cx| b.clear_last_error(cx));
                                }))
                                .child("×"),
                            &dismiss_id,
                        )),
                    &bar_id,
                ))
            })
            .when(!open_ports.is_empty(), |el| {
                el.child(render_ports_bar(self.browser.clone(), open_ports, &t, cx))
            })
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .flex()
                    .flex_col()
                    .p(px(6.0))
                    .rounded(px(RADIUS_SM))
                    .overflow_hidden()
                    .child(self.browser.clone()),
            )
            .when_some(render_downloads_bar(&wb, &t, cx), |el, shelf| {
                el.child(shelf)
            })
    }
}
