//! Traces 与可观测性页面（`NavRoute::Trace`）：LLM 调用记录 / Span 树 / Activity / Media。

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::plugins::PluginUiHintInfo;
use zhuye_desktop_host::services::telemetry::{
    SpanLogFile, TraceCall, TraceSessionSummary, TraceSpan,
};

use super::activity_tab::ActivityTabState;
use super::media_tab::MediaTabState;
use crate::app::HostRuntime;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::nav::NavController;
use crate::ui::primitives::{badge_pill, icon_btn, pill_btn, theme, tr, tr_vars};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TraceTab {
    Calls,
    Spans,
    Activity,
    Media,
    Plugins,
}

/// 可观测性中心实体。
pub struct TracePageView {
    embedded: bool,
    pub tab: TraceTab,
    sessions: Vec<TraceSessionSummary>,
    selected_sid: Option<String>,
    calls: Vec<TraceCall>,
    span_files: Vec<SpanLogFile>,
    selected_day: Option<String>,
    spans: Vec<TraceSpan>,
    plugin_hints: Vec<PluginUiHintInfo>,
    pub(crate) activity: Entity<ActivityTabState>,
    pub(crate) media: Entity<MediaTabState>,
    error: Option<String>,
}

impl TracePageView {
    pub fn new(embedded: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let activity = cx.new(|cx| ActivityTabState::new(window, cx));
        let media = cx.new(|cx| MediaTabState::new(window, cx));
        let mut this = Self {
            embedded,
            tab: TraceTab::Calls,
            sessions: Vec::new(),
            selected_sid: None,
            calls: Vec::new(),
            span_files: Vec::new(),
            selected_day: None,
            spans: Vec::new(),
            plugin_hints: Vec::new(),
            activity,
            media,
            error: None,
        };
        this.refresh(cx);
        this
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.sessions = services::telemetry::list_traces(Some(30));
        if self.selected_sid.is_none() {
            self.selected_sid = self.sessions.first().map(|s| s.session_id.clone());
        }
        if let Some(sid) = &self.selected_sid {
            match services::telemetry::get_trace(sid) {
                Ok(calls) => {
                    self.calls = calls;
                    self.error = None;
                }
                Err(e) => self.error = Some(e.msg),
            }
        }
        self.span_files = services::telemetry::list_span_logs(Some(7));
        if self.selected_day.is_none() {
            self.selected_day = self.span_files.first().map(|f| f.day.clone());
        }
        if let Some(day) = &self.selected_day {
            self.spans = services::telemetry::read_span_log(day, None);
        }
        self.activity.update(cx, |a, cx| a.refresh(cx));
        self.media.update(cx, |m, cx| m.scan(cx));
        if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
            cx.spawn(async move |weak, cx| {
                let res = host
                    .spawn_agent(|agent| async move {
                        services::plugins::list_plugin_ui_hints(&agent).await
                    })
                    .await;
                if let Ok(hints) = res {
                    let _ = weak.update(cx, |this, cx| {
                        this.plugin_hints = hints;
                        cx.notify();
                    });
                }
            })
            .detach();
        }
        cx.notify();
    }

    fn render_calls(&self, t: &ZhuyeTheme, cx: &mut Context<Self>) -> gpui_kit::Div {
        if self.sessions.is_empty() {
            return div()
                .p(px(16.0))
                .rounded(px(RADIUS_MD))
                .bg(t.surface)
                .text_size(px(t.fs_sm))
                .text_color(t.fg_4)
                .child(tr("traces.empty", cx));
        }
        div()
            .flex()
            .gap(px(12.0))
            .child(div().w(px(260.0)).flex().flex_col().gap(px(6.0)).children(
                self.sessions.iter().map(|s| {
                    let active = self.selected_sid.as_deref() == Some(s.session_id.as_str());
                    let sid = s.session_id.clone();
                    let row_id = gpui_kit::ElementId::Name(format!("tr-s-{}", s.session_id).into());
                    crate::ui::primitives::named_debug_selector(
                        div()
                            .id(row_id.clone())
                            .p(px(10.0))
                            .rounded(px(RADIUS_MD))
                            .bg(if active { t.accent_soft } else { t.surface })
                            .border_1()
                            .border_color(if active { t.accent_line } else { t.line })
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.selected_sid = Some(sid.clone());
                                this.refresh(cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(t.fs_xs))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(s.title.clone()),
                            )
                            .child(div().text_size(px(t.fs_xs - 1.0)).text_color(t.fg_3).child(
                                tr_vars(
                                    "trace.callsHeader",
                                    &[("calls", s.calls.to_string()), ("model", s.model.clone())],
                                    cx,
                                ),
                            )),
                        &row_id,
                    )
                }),
            ))
            .child(div().flex_1().flex().flex_col().gap(px(8.0)).children(
                self.calls.iter().enumerate().map(|(i, call)| {
                    div()
                        .p(px(10.0))
                        .rounded(px(RADIUS_MD))
                        .bg(t.surface)
                        .border_1()
                        .border_color(t.line)
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(t.fs_xs))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(t.fg)
                                        .child(format!(
                                            "#{} {} ({})",
                                            i + 1,
                                            call.model.model_id,
                                            call.query_source
                                        )),
                                )
                                .child(badge_pill(
                                    format!(
                                        "{}ms · {} tok",
                                        call.duration_ms, call.usage.total_tokens
                                    ),
                                    t.fill,
                                    t.fg_2,
                                    t,
                                )),
                        )
                        .child(div().text_size(px(t.fs_xs - 1.0)).text_color(t.fg_3).child(
                            format!("req_id={} · attempt {}", call.request_id, call.attempt),
                        ))
                }),
            ))
    }

    fn render_spans(&self, t: &ZhuyeTheme, cx: &mut Context<Self>) -> gpui_kit::Div {
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.0))
                    .children(self.span_files.iter().map(|f| {
                        let day = f.day.clone();
                        let active = self.selected_day.as_deref() == Some(day.as_str());
                        pill_btn(
                            gpui_kit::SharedString::from(format!("sp-d-{day}")),
                            day.clone(),
                            active,
                            t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selected_day = Some(day.clone());
                            this.spans = services::telemetry::read_span_log(&day, None);
                            cx.notify();
                        }))
                    })),
            )
            .when(self.spans.is_empty(), |d| {
                d.child(
                    div()
                        .p(px(14.0))
                        .rounded(px(RADIUS_MD))
                        .bg(t.surface)
                        .text_size(px(t.fs_sm))
                        .text_color(t.fg_4)
                        .child(tr("trace.spansEmpty", cx)),
                )
            })
            .children(self.spans.iter().take(120).map(|sp| {
                let indent = (sp.depth.min(6) as f32) * 14.0;
                div()
                    .pl(px(10.0 + indent))
                    .pr(px(10.0))
                    .py(px(6.0))
                    .rounded(px(RADIUS_SM))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(t.fs_xs))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .child(div().text_color(t.accent).child(sp.event.clone()))
                            .child(div().text_color(t.fg_3).child(sp.module.clone())),
                    )
                    .child(div().text_color(t.fg_4).child(format!(
                        "{} {}",
                        sp.status.clone().unwrap_or_default(),
                        sp.duration_ms.map(|d| format!("{d}ms")).unwrap_or_default()
                    )))
            }))
    }
    fn render_plugin_hints(&self, t: &ZhuyeTheme, cx: &mut Context<Self>) -> gpui_kit::Div {
        let mut root = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(crate::ui::plugins::devtools_panel::render_desktop_plugin_devtools(t, cx));
        if self.plugin_hints.is_empty() {
            return root;
        }
        root = root.child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .children(self.plugin_hints.iter().map(|h| {
                    let cmd_opt = h.command.clone();
                    div()
                        .p(px(10.0))
                        .rounded(px(RADIUS_MD))
                        .bg(t.surface)
                        .border_1()
                        .border_color(t.line)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(t.fs_xs))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(t.fg)
                                        .child(format!("{} · {}", h.plugin, h.label)),
                                )
                                .when_some(h.description.clone(), |col, desc| {
                                    col.child(
                                        div()
                                            .text_size(px(t.fs_xs - 1.0))
                                            .text_color(t.fg_3)
                                            .child(desc),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .when_some(cmd_opt, |row, cmd| {
                                    let cmd_for_click = cmd.clone();
                                    row.child(
                                        pill_btn(
                                            gpui_kit::SharedString::from(format!(
                                                "trace-hint-cmd:{}:{}",
                                                h.plugin, h.id
                                            )),
                                            cmd,
                                            false,
                                            t,
                                        )
                                        .on_click(move |_, _, cx| {
                                            NavController::open_chat_with_prefill(
                                                cmd_for_click.clone(),
                                                cx,
                                            );
                                        }),
                                    )
                                })
                                .child(badge_pill(&h.slot, t.accent_soft, t.accent, t)),
                        )
                })),
        );
        root
    }
}

impl Render for TracePageView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let tabs = [
            (TraceTab::Calls, "LLM Calls".to_string()),
            (TraceTab::Spans, "Span Tree".to_string()),
            (TraceTab::Activity, "Activity & Inbox".to_string()),
            (TraceTab::Media, tr("media.title", cx)),
            (TraceTab::Plugins, tr("traces.pluginHintsTab", cx)),
        ];
        div()
            .id("trace-page-root")
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg)
            .child(
                div()
                    .px(px(if self.embedded { 12.0 } else { 20.0 }))
                    .py(px(14.0))
                    .border_b_1()
                    .border_color(t.line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .flex_wrap()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .when(!self.embedded, |row| {
                                row.child(
                                    icon_btn("trace-back", IconName::ArrowLeft, false, &t)
                                        .on_click(|_, _, cx| NavController::go_chat(cx)),
                                )
                            })
                            .child(Icon::new(IconName::Cpu).size(px(16.0)).text_color(t.accent))
                            .child(
                                div()
                                    .text_size(px(t.fs_md))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(tr("traces.title", cx)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .children(tabs.into_iter().map(|(kind, label)| {
                                pill_btn(
                                    gpui_kit::SharedString::from(format!("tr-tab-{kind:?}")),
                                    label,
                                    self.tab == kind,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.tab = kind;
                                        this.refresh(cx);
                                    },
                                ))
                            }))
                            .child(
                                pill_btn("trace-refresh", tr("common.refresh", cx), false, &t)
                                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                            ),
                    ),
            )
            .child(
                div()
                    .id("trace-scroll")
                    .flex_1()
                    .overflow_y_scrollbar()
                    .p(px(20.0))
                    .when_some(self.error.clone(), |d, err| {
                        d.child(div().text_size(px(t.fs_xs)).text_color(t.danger).child(err))
                    })
                    .child(match self.tab {
                        TraceTab::Calls => self.render_calls(&t, cx),
                        TraceTab::Spans => self.render_spans(&t, cx),
                        TraceTab::Activity => div().child(self.activity.clone()),
                        TraceTab::Media => div().child(self.media.clone()),
                        TraceTab::Plugins => self.render_plugin_hints(&t, cx),
                    }),
            )
    }
}
