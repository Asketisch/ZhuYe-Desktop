//! KMS 本地知识库检索、Wiki/Page 管理与 `/dream` 会话洞察沉淀面板。

use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::connect::{Page, SearchResult, WikiInfo};

use crate::app::HostRuntime;
use crate::i18n::I18nState;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM};
use crate::ui::primitives::{ToastDispatch, badge_pill, icon_btn, pill_btn, theme, tr, tr_vars};

/// KMS 知识库浏览器与编辑器。
pub struct KmsPanelView {
    wikis: Vec<WikiInfo>,
    selected_wiki: Option<String>,
    pages: Vec<Page>,
    search_results: Vec<SearchResult>,
    search_in: Entity<InputState>,
    new_wiki_in: Entity<InputState>,
    page_name_in: Entity<InputState>,
    page_body_in: Entity<TextareaState>,
    dream_in: Entity<InputState>,
}

impl KmsPanelView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ph_search = tr("kms.phSearch", cx);
        let ph_wiki = tr("kms.phWiki", cx);
        let ph_page = tr("kms.phPage", cx);
        let ph_body = tr("kms.phBody", cx);
        let ph_dream = tr("kms.phDream", cx);
        let search_in = cx.new(|cx| InputState::new(window, cx).placeholder(ph_search));
        cx.subscribe(&search_in, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.run_search(cx);
            }
        })
        .detach();

        let mut this = Self {
            wikis: Vec::new(),
            selected_wiki: None,
            pages: Vec::new(),
            search_results: Vec::new(),
            search_in,
            new_wiki_in: cx.new(|cx| InputState::new(window, cx).placeholder(ph_wiki)),
            page_name_in: cx.new(|cx| InputState::new(window, cx).placeholder(ph_page)),
            page_body_in: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(6)
                    .auto_grow(4, 12)
                    .placeholder(ph_body)
            }),
            dream_in: cx.new(|cx| InputState::new(window, cx).placeholder(ph_dream)),
        };
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let ph_search = tr("kms.phSearch", cx);
            let ph_wiki = tr("kms.phWiki", cx);
            let ph_page = tr("kms.phPage", cx);
            let ph_body = tr("kms.phBody", cx);
            let ph_dream = tr("kms.phDream", cx);
            this.search_in
                .update(cx, |st, cx| st.set_placeholder(ph_search, window, cx));
            this.new_wiki_in
                .update(cx, |st, cx| st.set_placeholder(ph_wiki, window, cx));
            this.page_name_in
                .update(cx, |st, cx| st.set_placeholder(ph_page, window, cx));
            this.page_body_in
                .update(cx, |st, cx| st.set_placeholder(ph_body, window, cx));
            this.dream_in
                .update(cx, |st, cx| st.set_placeholder(ph_dream, window, cx));
            cx.notify();
        })
        .detach();
        this.refresh(cx);
        this
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>() else {
            return;
        };
        self.wikis = services::connect::list_wikis(&host.agent).unwrap_or_default();
        if self.selected_wiki.is_none() {
            self.selected_wiki = self.wikis.first().map(|w| w.name.clone());
        }
        if let Some(w) = &self.selected_wiki {
            self.pages = services::connect::list_pages(&host.agent, w).unwrap_or_default();
        } else {
            self.pages.clear();
        }
        cx.notify();
    }

    fn run_search(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>() else {
            return;
        };
        let q = self.search_in.read(cx).value().trim().to_string();
        if q.is_empty() {
            self.search_results.clear();
        } else {
            self.search_results =
                services::connect::kms_search(&host.agent, &q).unwrap_or_default();
        }
        cx.notify();
    }
}

impl Render for KmsPanelView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        div()
            .id("kms-page-root")
            .size_full()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(20.0))
                    .py(px(12.0))
                    .border_b_1()
                    .border_color(t.line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                Icon::new(IconName::BookOpen)
                                    .size(px(16.0))
                                    .text_color(t.accent),
                            )
                            .child(
                                div()
                                    .text_size(px(t.fs_md))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(tr("kms.title", cx)),
                            ),
                    )
                    .child(
                        pill_btn("kms-refresh", tr("common.refresh", cx), false, &t)
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    ),
            )
            .child(
                div()
                    .id("kms-scroll")
                    .debug_selector(|| "kms-scroll".into())
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_y_scrollbar()
                    .p(px(20.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .p(px(10.0))
                            .rounded(px(RADIUS_MD))
                            .bg(t.surface)
                            .border_1()
                            .border_color(t.line)
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        Icon::new(IconName::Search)
                                            .size(px(14.0))
                                            .text_color(t.fg_3),
                                    )
                                    .child(div().flex_1().child(Input::new(&self.search_in))),
                            )
                            .children(self.search_results.iter().take(6).map(|r| {
                                div()
                                    .p(px(6.0))
                                    .rounded(px(RADIUS_SM))
                                    .bg(t.bg_2)
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(badge_pill(
                                        format!("{}/{}", r.wiki, r.page),
                                        t.accent_soft,
                                        t.accent,
                                        &t,
                                    ))
                                    .child(
                                        div()
                                            .text_size(px(t.fs_xs))
                                            .text_color(t.fg_2)
                                            .child(r.lines.first().cloned().unwrap_or_default()),
                                    )
                            })),
                    )
                    // Wiki bar + create
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .flex_wrap()
                            .children(self.wikis.iter().map(|w| {
                                let nm = w.name.clone();
                                let nm_del = w.name.clone();
                                let active = self.selected_wiki.as_deref() == Some(w.name.as_str());
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(2.0))
                                    .child(
                                        pill_btn(
                                            gpui_kit::SharedString::from(format!(
                                                "kms-w-{}",
                                                w.name
                                            )),
                                            format!("{} ({})", w.name, w.page_count),
                                            active,
                                            &t,
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.selected_wiki = Some(nm.clone());
                                                this.refresh(cx);
                                            }),
                                        ),
                                    )
                                    .child(
                                        icon_btn(
                                            gpui_kit::SharedString::from(format!(
                                                "kms-wd-{}",
                                                w.name
                                            )),
                                            IconName::Delete,
                                            false,
                                            &t,
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                if let Some(host) = cx.try_global::<HostRuntime>() {
                                                    let _ = services::connect::delete_wiki(
                                                        &host.agent,
                                                        &nm_del,
                                                    );
                                                    if this.selected_wiki.as_deref()
                                                        == Some(nm_del.as_str())
                                                    {
                                                        this.selected_wiki = None;
                                                    }
                                                    this.refresh(cx);
                                                }
                                            }),
                                        ),
                                    )
                            }))
                            .child(div().w(px(160.0)).child(Input::new(&self.new_wiki_in)))
                            .child(
                                pill_btn("kms-create-wiki", tr("kms.newWikiBtn", cx), true, &t)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let Some(host) = cx.try_global::<HostRuntime>() else {
                                            return;
                                        };
                                        let nm =
                                            this.new_wiki_in.read(cx).value().trim().to_string();
                                        match services::connect::create_wiki(&host.agent, &nm, None)
                                        {
                                            Ok(info) => {
                                                this.selected_wiki = Some(info.name);
                                                this.new_wiki_in.update(cx, |s, cx| {
                                                    s.set_value("", window, cx)
                                                });
                                                this.refresh(cx);
                                            }
                                            Err(e) => ToastDispatch::error(cx, e.msg),
                                        }
                                    })),
                            ),
                    )
                    // Pages + editor
                    .when_some(self.selected_wiki.clone(), |d, wiki| {
                        d.child(
                            div()
                                .p(px(12.0))
                                .rounded(px(RADIUS_MD))
                                .bg(t.surface)
                                .border_1()
                                .border_color(t.line)
                                .flex()
                                .flex_col()
                                .gap(px(8.0))
                                .child(div().flex().flex_wrap().gap(px(6.0)).children(
                                    self.pages.iter().map(|p| {
                                        let pg = p.clone();
                                        pill_btn(
                                            gpui_kit::SharedString::from(format!(
                                                "kms-p-{}",
                                                p.name
                                            )),
                                            p.name.clone(),
                                            false,
                                            &t,
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                this.page_name_in.update(cx, |s, cx| {
                                                    s.set_value(pg.name.clone(), window, cx)
                                                });
                                                this.page_body_in.update(cx, |s, cx| {
                                                    s.set_value(pg.content.clone(), window, cx)
                                                });
                                                cx.notify();
                                            }),
                                        )
                                    }),
                                ))
                                .child(Input::new(&self.page_name_in))
                                .child(Textarea::new(&self.page_body_in))
                                .child(
                                    div().flex().justify_end().child(
                                        pill_btn("kms-save-page", tr("common.save", cx), true, &t)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let Some(host) = cx.try_global::<HostRuntime>()
                                                else {
                                                    return;
                                                };
                                                let name = this
                                                    .page_name_in
                                                    .read(cx)
                                                    .value()
                                                    .trim()
                                                    .to_string();
                                                let body =
                                                    this.page_body_in.read(cx).value().to_string();
                                                match services::connect::save_page(
                                                    &host.agent,
                                                    &wiki,
                                                    &name,
                                                    &body,
                                                    None,
                                                    vec![],
                                                ) {
                                                    Ok(_) => {
                                                        ToastDispatch::info(cx, "KMS 页面已保存");
                                                        this.refresh(cx);
                                                    }
                                                    Err(e) => ToastDispatch::error(cx, e.msg),
                                                }
                                            })),
                                    ),
                                ),
                        )
                    })
                    // /dream 合成入口
                    .child(
                        div()
                            .p(px(10.0))
                            .rounded(px(RADIUS_MD))
                            .bg(t.surface)
                            .border_1()
                            .border_color(t.line)
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(div().flex_1().child(Input::new(&self.dream_in)))
                            .child(
                                pill_btn("kms-dream-run", tr("kms.dreamRun", cx), false, &t)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let Some(host) = cx.try_global::<HostRuntime>() else {
                                            return;
                                        };
                                        let insights: Vec<String> = this
                                            .dream_in
                                            .read(cx)
                                            .value()
                                            .split(';')
                                            .map(|s| s.trim().to_string())
                                            .filter(|s| !s.is_empty())
                                            .collect();
                                        if insights.is_empty() {
                                            return;
                                        }
                                        match services::connect::kms_dream(&host.agent, insights, 1)
                                        {
                                            Ok(res) => {
                                                this.dream_in.update(cx, |s, cx| {
                                                    s.set_value("", window, cx)
                                                });
                                                let msg = tr_vars(
                                                    "kms.dreamSaved",
                                                    &[("wiki", res.wiki), ("page", res.page)],
                                                    cx,
                                                );
                                                ToastDispatch::info(cx, msg);
                                                this.refresh(cx);
                                            }
                                            Err(e) => ToastDispatch::error(cx, e.msg),
                                        }
                                    })),
                            ),
                    ),
            )
    }
}
