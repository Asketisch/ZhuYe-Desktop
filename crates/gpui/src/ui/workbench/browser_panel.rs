//! 受控浏览器全功能面板：多标签页、地址栏、接管仲裁、设备预设、CEF 按需升级、下载栏与端口扫描。

use gpui_kit::component::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::browser::{BrowserEngineKind, LeaseStateDto};
use zhuye_desktop_host::services::preview::{self, PortProbe};

use super::browser_panel_bars::{render_cef_banner, render_downloads_bar, render_tab_strip};
use crate::app::HostRuntime;
use crate::stores::{BrowserStoreHandle, browser_store};
use crate::theme::tokens::{RADIUS_SM, RADIUS_XS};
use crate::ui::primitives::{danger_btn, icon_btn_tip, pill_btn, theme, tr};
use crate::widgets::browser::{BrowserCanvasView, BrowserDevicePreset};

/// 浏览器工具条 + 多标签页 + 本地服务端口扫描 + `BrowserCanvasView` 包装实体。
pub struct BrowserPanelView {
    browser: Entity<BrowserCanvasView>,
    url_input: Entity<InputState>,
    ports: Vec<PortProbe>,
    scanning_ports: bool,
    last_synced_url: String,
    show_cef_banner: bool,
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
        let url_input = cx.new(|cx| InputState::new(window, cx).placeholder("https://…"));
        let br_nav = browser.clone();
        cx.subscribe_in(
            &url_input,
            window,
            move |_this, ent, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    let raw = ent.read(cx).value().to_string();
                    let trimmed = raw.trim();
                    if !trimmed.is_empty() {
                        let target = trimmed.to_string();
                        br_nav.update(cx, |b, cx| b.navigate(target, cx));
                    }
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
            show_cef_banner: true,
        }
    }

    /// 外部快捷入口（如空白新标签页输入 URL）触发：同步地址栏并启动/导航至目标地址。
    pub fn open_url(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        self.last_synced_url = url.clone();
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
        let cur_url = status
            .as_ref()
            .and_then(|s| s.url.clone())
            .unwrap_or_default();
        if !cur_url.is_empty() && cur_url != self.last_synced_url {
            self.last_synced_url = cur_url.clone();
            let u = cur_url.clone();
            self.url_input
                .update(cx, |s, cx| s.set_value(u, window, cx));
        }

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
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.browser.update(cx, |b, cx| b.go_back(cx));
                        })),
                    )
                    .child(
                        icon_btn_tip(
                            "br-fwd",
                            IconName::ArrowRight,
                            false,
                            tr("browser.forward", cx),
                            &t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.browser.update(cx, |b, cx| b.go_forward(cx));
                        })),
                    )
                    .child(
                        icon_btn_tip(
                            "br-reload",
                            IconName::RotateCw,
                            false,
                            tr("browser.refresh", cx),
                            &t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.browser.update(cx, |b, cx| b.reload_page(cx));
                        })),
                    )
                    .child(div().flex_1().child(Input::new(&self.url_input)))
                    .when(is_agent, |row| {
                        row.child(
                            pill_btn("br-takeover", tr("browser.takeOver", cx), true, &t).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.browser.update(cx, |b, cx| b.take_over(cx));
                                }),
                            ),
                        )
                        .child(
                            danger_btn("br-stop-agent", tr("browser.stopAgent", cx), &t).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.browser.update(cx, |b, cx| b.stop_agent(cx));
                                }),
                            ),
                        )
                    })
                    .when(is_takeover, |row| {
                        row.child(
                            pill_btn("br-release", tr("browser.releaseControl", cx), true, &t)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.browser.update(cx, |b, cx| b.release_takeover(cx));
                                })),
                        )
                    })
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
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.browser.update(cx, |b, cx| {
                                if running {
                                    b.stop_browser(cx);
                                } else {
                                    b.start_browser(cx);
                                }
                            });
                        })),
                    )
                    .child(
                        pill_btn(
                            "br-dev-desktop",
                            tr("browser.desk", cx),
                            device == BrowserDevicePreset::Desktop,
                            &t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.browser
                                .update(cx, |b, cx| b.set_device(BrowserDevicePreset::Desktop, cx));
                        })),
                    )
                    .child(
                        pill_btn(
                            "br-dev-tab",
                            tr("browser.tab", cx),
                            device == BrowserDevicePreset::Tablet,
                            &t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.browser
                                .update(cx, |b, cx| b.set_device(BrowserDevicePreset::Tablet, cx));
                        })),
                    )
                    .child(
                        pill_btn(
                            "br-dev-mob",
                            tr("browser.mob", cx),
                            device == BrowserDevicePreset::Phone,
                            &t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.browser
                                .update(cx, |b, cx| b.set_device(BrowserDevicePreset::Phone, cx));
                        })),
                    )
                    .child(
                        pill_btn(
                            "br-scan-ports",
                            if self.scanning_ports {
                                tr("browser.portsBusy", cx)
                            } else {
                                tr("browser.ports", cx)
                            },
                            false,
                            &t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.scan_local_ports(cx))),
                    )
                    .when(wb.cef_runtime.installed, |row| {
                        let next_eng = if wb.engine_kind == BrowserEngineKind::CefOsr {
                            BrowserEngineKind::ExternalCdp
                        } else {
                            BrowserEngineKind::CefOsr
                        };
                        row.child(
                            pill_btn(
                                "br-switch-engine",
                                tr("browser.switchEngine", cx),
                                false,
                                &t,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.browser.update(cx, |b, cx| {
                                        b.switch_preferred_engine(next_eng, cx)
                                    });
                                },
                            )),
                        )
                    })
                    .when(running, |row| {
                        row.child(
                            pill_btn("br-devtools", tr("browser.devtools", cx), false, &t)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.browser.update(cx, |b, cx| b.open_devtools(cx));
                                })),
                        )
                    }),
            )
            .when(self.show_cef_banner, |el| {
                let weak_panel = cx.entity().downgrade();
                el.when_some(
                    render_cef_banner(
                        self.browser.clone(),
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
            .when(!open_ports.is_empty(), |el| {
                el.child(
                    div()
                        .px(px(10.0))
                        .py(px(4.0))
                        .border_b_1()
                        .border_color(t.line)
                        .bg(t.bg_2)
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_4)
                                .child(tr("browser.live", cx)),
                        )
                        .children(open_ports.into_iter().map(|p| {
                            let url = p.url.clone();
                            div()
                                .id(gpui_kit::SharedString::from(format!(
                                    "live-port-{}",
                                    p.port
                                )))
                                .px(px(6.0))
                                .py(px(1.0))
                                .rounded(px(RADIUS_XS))
                                .bg(t.ok_bg)
                                .text_size(px(t.fs_xs))
                                .text_color(t.ok)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let u = url.clone();
                                    this.browser.update(cx, |b, cx| b.navigate(u, cx));
                                }))
                                .child(format!(":{}", p.port))
                        })),
                )
            })
            .child(
                div()
                    .flex_1()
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
