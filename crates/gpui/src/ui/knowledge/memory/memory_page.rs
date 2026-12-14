//! 持久化记忆（user/project scopes）管理与只读会话笔记浏览视图（可供 `/memory` 与 Settings 复用）。

use std::collections::HashMap;

use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::memory::{MemoryEntry, MemoryEntryStats};
use zhuye_desktop_host::services::notes::{NoteSessionInfo, SessionNoteInfo};
use zhuye_desktop_host::services::preference::PreferenceInfo;

use crate::i18n::I18nState;
use crate::theme::tokens::RADIUS_MD;
use crate::ui::knowledge::memory_notes::{render_add_memory_form, render_notes_browser};
use crate::ui::knowledge::memory_preferences::render_preferences;
use crate::ui::nav::NavController;
use crate::ui::primitives::{badge_pill, danger_btn, pill_btn, theme, tr, tr_vars};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MemoryScopeFilter {
    All,
    User,
    Project,
    Notes,
    Preferences,
}

/// 记忆条目管理 + 会话笔记浏览器。
pub struct MemoryPageView {
    embedded: bool,
    filter: MemoryScopeFilter,
    pub(in crate::ui::knowledge) entries: Vec<MemoryEntry>,
    pub(in crate::ui::knowledge) entry_stats: HashMap<(String, String), MemoryEntryStats>,
    filter_input: Entity<InputState>,
    pub(in crate::ui::knowledge) show_add: bool,
    pub(in crate::ui::knowledge) new_scope_user: bool,
    pub(in crate::ui::knowledge) new_key: Entity<InputState>,
    pub(in crate::ui::knowledge) new_val: Entity<TextareaState>,
    pub(in crate::ui::knowledge) editing_key: Option<(String, String)>,
    pub(in crate::ui::knowledge) edit_val: Entity<TextareaState>,
    pub(in crate::ui::knowledge) note_sessions: Vec<NoteSessionInfo>,
    pub(in crate::ui::knowledge) selected_note_sid: Option<String>,
    pub(in crate::ui::knowledge) notes: Vec<SessionNoteInfo>,
    /// 偏好审批条目(pending 在前)。
    pub(in crate::ui::knowledge) prefs: Vec<PreferenceInfo>,
    pub(in crate::ui::knowledge) busy: bool,
    pub(in crate::ui::knowledge) loaded: bool,
    pub(in crate::ui::knowledge) error: Option<String>,
}

impl MemoryPageView {
    pub fn new(embedded: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ph_filter = tr("memory.filterPlaceholder", cx);
        let ph_key = tr("memory.keyPlaceholder", cx);
        let ph_body = tr("memory.bodyPlaceholder", cx);
        let filter_input = cx.new(|cx| InputState::new(window, cx).placeholder(ph_filter));
        cx.observe(&filter_input, |_, _, cx| cx.notify()).detach();
        let new_key = cx.new(|cx| InputState::new(window, cx).placeholder(ph_key));
        let new_val = cx.new(|cx| TextareaState::new(window, cx).placeholder(ph_body));
        let edit_val = cx.new(|cx| TextareaState::new(window, cx));
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let ph_filter = tr("memory.filterPlaceholder", cx);
            let ph_key = tr("memory.keyPlaceholder", cx);
            let ph_body = tr("memory.bodyPlaceholder", cx);
            this.filter_input
                .update(cx, |st, cx| st.set_placeholder(ph_filter, window, cx));
            this.new_key
                .update(cx, |st, cx| st.set_placeholder(ph_key, window, cx));
            this.new_val
                .update(cx, |st, cx| st.set_placeholder(ph_body, window, cx));
            cx.notify();
        })
        .detach();
        Self {
            embedded,
            filter: MemoryScopeFilter::All,
            entries: Vec::new(),
            entry_stats: HashMap::new(),
            filter_input,
            show_add: false,
            new_scope_user: false,
            new_key,
            new_val,
            editing_key: None,
            edit_val,
            note_sessions: Vec::new(),
            selected_note_sid: None,
            notes: Vec::new(),
            prefs: Vec::new(),
            busy: false,
            loaded: false,
            error: None,
        }
    }
}

impl Render for MemoryPageView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.loaded {
            self.loaded = true;
            self.refresh(cx);
        }
        let t = theme(cx);
        let q = self.filter_input.read(cx).value().to_lowercase();
        let filtered: Vec<_> = self
            .entries
            .iter()
            .filter(|e| match self.filter {
                MemoryScopeFilter::All => true,
                MemoryScopeFilter::User => e.scope == "user",
                MemoryScopeFilter::Project => e.scope == "project",
                MemoryScopeFilter::Notes | MemoryScopeFilter::Preferences => false,
            })
            .filter(|e| {
                q.is_empty()
                    || e.key.to_lowercase().contains(&q)
                    || e.value.to_lowercase().contains(&q)
            })
            .cloned()
            .collect();

        let weak_sc = cx.entity().downgrade();
        let weak_sv = cx.entity().downgrade();
        let weak_np = cx.entity().downgrade();

        div()
            .id("zhuye-memory-page")
            .size_full()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .bg(if self.embedded { t.bg_2 } else { t.bg })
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
                            .when(!self.embedded, |el| {
                                el.child(
                                    pill_btn("mem-back", tr("settingsPage.back", cx), false, &t)
                                        .on_click(|_, _, cx| NavController::go_chat(cx)),
                                )
                            })
                            .child(
                                pill_btn(
                                    "mem-f-all",
                                    format!(
                                        "{} ({})",
                                        tr("memory.scope.all", cx),
                                        self.entries.len()
                                    ),
                                    self.filter == MemoryScopeFilter::All,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.filter = MemoryScopeFilter::All;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                pill_btn(
                                    "mem-f-proj",
                                    tr("memory.scope.project", cx),
                                    self.filter == MemoryScopeFilter::Project,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.filter = MemoryScopeFilter::Project;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                pill_btn(
                                    "mem-f-user",
                                    tr("memory.scope.user", cx),
                                    self.filter == MemoryScopeFilter::User,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.filter = MemoryScopeFilter::User;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                pill_btn(
                                    "mem-f-notes",
                                    tr_vars(
                                        "memory.notesTab",
                                        &[("count", self.note_sessions.len().to_string())],
                                        cx,
                                    ),
                                    self.filter == MemoryScopeFilter::Notes,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.filter = MemoryScopeFilter::Notes;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                pill_btn(
                                    "mem-f-prefs",
                                    tr_vars(
                                        "memory.prefsTab",
                                        &[("count", self.prefs.len().to_string())],
                                        cx,
                                    ),
                                    self.filter == MemoryScopeFilter::Preferences,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.filter = MemoryScopeFilter::Preferences;
                                        this.load_preferences(cx);
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                pill_btn("mem-add-toggle", tr("memory.add", cx), self.show_add, &t)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_add = !this.show_add;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                pill_btn("mem-refresh", tr("common.refresh", cx), false, &t)
                                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                            ),
                    ),
            )
            .when_some(self.error.clone(), |el, e| {
                el.child(
                    div()
                        .px(px(14.0))
                        .py(px(6.0))
                        .bg(t.danger_bg)
                        .text_size(px(t.fs_xs))
                        .text_color(t.danger)
                        .child(e),
                )
            })
            .child(
                div()
                    .id("mem-scroll")
                    .debug_selector(|| "mem-scroll".into())
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_y_scrollbar()
                    .p(px(20.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .when(
                        !matches!(
                            self.filter,
                            MemoryScopeFilter::Notes | MemoryScopeFilter::Preferences
                        ),
                        |el| el.child(Input::new(&self.filter_input).cleanable(true)),
                    )
                    .when(self.show_add, |el| {
                        el.child(render_add_memory_form(
                            self.new_scope_user,
                            &self.new_key,
                            &self.new_val,
                            &t,
                            cx,
                            move |u, _, cx| {
                                let _ = weak_sc.update(cx, |this, cx| {
                                    this.new_scope_user = u;
                                    cx.notify();
                                });
                            },
                            move |w, cx| {
                                let _ = weak_sv.update(cx, |this, cx| this.add_memory(w, cx));
                            },
                        ))
                    })
                    .when(self.filter != MemoryScopeFilter::Notes, |el| {
                        el.children(filtered.into_iter().enumerate().map(|(idx, entry)| {
                            let is_ed = self
                                .editing_key
                                .as_ref()
                                .is_some_and(|(s, k)| s == &entry.scope && k == &entry.key);
                            let (e_edit, e_save, e_del) =
                                (entry.clone(), entry.clone(), entry.clone());
                            let stats = self
                                .entry_stats
                                .get(&(entry.scope.clone(), entry.key.clone()))
                                .cloned();
                            div()
                                .p(px(12.0))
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
                                        .justify_between()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_wrap()
                                                .items_center()
                                                .gap(px(8.0))
                                                .child(badge_pill(
                                                    &entry.scope,
                                                    t.surface_2,
                                                    t.accent,
                                                    &t,
                                                ))
                                                .child(
                                                    div()
                                                        .text_size(px(t.fs_sm))
                                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                                        .text_color(t.fg)
                                                        .child(entry.key.clone()),
                                                )
                                                .when_some(stats, |row, st| {
                                                    let sid_badge =
                                                        st.source_session.as_deref().map(|sid| {
                                                            let short: String =
                                                                sid.chars().take(8).collect();
                                                            format!(
                                                                "{}: {short}",
                                                                tr("memory.sourceSession", cx)
                                                            )
                                                        });
                                                    row.when_some(sid_badge, |r, s| {
                                                        r.child(badge_pill(
                                                            s,
                                                            t.surface_2,
                                                            t.fg_3,
                                                            &t,
                                                        ))
                                                    })
                                                    .when(st.read_count > 0, |r| {
                                                        r.child(badge_pill(
                                                            format!(
                                                                "{}: {}",
                                                                tr("memory.readHits", cx),
                                                                st.read_count
                                                            ),
                                                            t.ok_bg,
                                                            t.ok,
                                                            &t,
                                                        ))
                                                    })
                                                }),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(
                                                    pill_btn(
                                                        format!("mem-ed-{idx}"),
                                                        tr("common.edit", cx),
                                                        false,
                                                        &t,
                                                    )
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.editing_key = Some((
                                                                e_edit.scope.clone(),
                                                                e_edit.key.clone(),
                                                            ));
                                                            let v = e_edit.value.clone();
                                                            this.edit_val.update(cx, |s, cx| {
                                                                s.set_value(v, window, cx)
                                                            });
                                                            cx.notify();
                                                        },
                                                    )),
                                                )
                                                .child(
                                                    danger_btn(
                                                        format!("mem-del-{idx}"),
                                                        tr("common.delete", cx),
                                                        &t,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.delete_entry(e_del.clone(), cx)
                                                    })),
                                                ),
                                        ),
                                )
                                .child(if is_ed {
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.0))
                                        .child(Textarea::new(&self.edit_val).h(px(110.0)))
                                        .child(
                                            div()
                                                .flex()
                                                .justify_end()
                                                .gap(px(6.0))
                                                .child(
                                                    pill_btn(
                                                        format!("mem-cancel-{idx}"),
                                                        tr("common.cancel", cx),
                                                        false,
                                                        &t,
                                                    )
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.editing_key = None;
                                                        cx.notify();
                                                    })),
                                                )
                                                .child(
                                                    pill_btn(
                                                        format!("mem-save-{idx}"),
                                                        tr("common.save", cx),
                                                        true,
                                                        &t,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.save_edit(e_save.clone(), cx)
                                                    })),
                                                ),
                                        )
                                        .into_any_element()
                                } else {
                                    div()
                                        .text_size(px(t.fs_sm))
                                        .text_color(t.fg_2)
                                        .child(entry.value)
                                        .into_any_element()
                                })
                        }))
                    })
                    .when(self.filter == MemoryScopeFilter::Notes, |el| {
                        el.child(render_notes_browser(
                            &self.note_sessions,
                            self.selected_note_sid.as_deref(),
                            &self.notes,
                            &t,
                            move |sid, _, cx| {
                                let _ =
                                    weak_np.update(cx, |this, cx| this.load_session_notes(sid, cx));
                            },
                        ))
                    })
                    .when(self.filter == MemoryScopeFilter::Preferences, |el| {
                        el.child(render_preferences(&self.prefs, self.busy, &t, cx))
                    }),
            )
    }
}
