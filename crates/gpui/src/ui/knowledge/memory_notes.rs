//! 记忆页附属子视图：新增表单与只读会话笔记列表（从 `memory_page.rs` 拆出，守 500 行预算）。

use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::{
    AnyElement, App, Entity, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled, Window, div, px,
};
use zhuye_desktop_host::services::notes::{NoteSessionInfo, SessionNoteInfo};

use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{pill_btn, tr};

/// 渲染「新增记忆条目」折叠表单。
pub(crate) fn render_add_memory_form<FScope, FSave>(
    scope_user: bool,
    new_key: &Entity<InputState>,
    new_val: &Entity<TextareaState>,
    t: &ZhuyeTheme,
    cx: &App,
    on_scope: FScope,
    on_save: FSave,
) -> AnyElement
where
    FScope: Fn(bool, &mut Window, &mut App) + Clone + 'static,
    FSave: Fn(&mut Window, &mut App) + 'static,
{
    let cb1 = on_scope.clone();
    div()
        .p(px(12.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.accent_line)
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    pill_btn(
                        "new-sc-proj",
                        tr("memory.scope.project", cx),
                        !scope_user,
                        t,
                    )
                    .on_click(move |_, w, cx| cb1(false, w, cx)),
                )
                .child(
                    pill_btn("new-sc-user", tr("memory.scope.user", cx), scope_user, t)
                        .on_click(move |_, w, cx| on_scope(true, w, cx)),
                ),
        )
        .child(Input::new(new_key))
        .child(Textarea::new(new_val).h(px(90.0)))
        .child(
            div().flex().justify_end().child(
                pill_btn("mem-save-new", tr("common.save", cx), true, t)
                    .on_click(move |_, w, cx| on_save(w, cx)),
            ),
        )
        .into_any_element()
}

/// 渲染只读会话笔记浏览列表。
pub(crate) fn render_notes_browser<FPick>(
    sessions: &[NoteSessionInfo],
    selected_sid: Option<&str>,
    notes: &[SessionNoteInfo],
    t: &ZhuyeTheme,
    on_pick: FPick,
) -> AnyElement
where
    FPick: Fn(String, &mut Window, &mut App) + Clone + 'static,
{
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.0))
                .children(sessions.iter().map(|ns| {
                    let sid = ns.session_id.clone();
                    let active = selected_sid == Some(sid.as_str());
                    let cb = on_pick.clone();
                    pill_btn(
                        format!("ns-{sid}"),
                        format!("{} ({})", sid.chars().take(8).collect::<String>(), ns.count),
                        active,
                        t,
                    )
                    .on_click(move |_, w, cx| cb(sid.clone(), w, cx))
                })),
        )
        .children(notes.iter().map(|n| {
            div()
                .p(px(10.0))
                .rounded(px(RADIUS_SM))
                .bg(t.surface)
                .border_1()
                .border_color(t.line)
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(t.fg_4)
                        .child(n.created_at.clone()),
                )
                .child(
                    div()
                        .text_size(px(t.fs_sm))
                        .text_color(t.fg_2)
                        .child(n.text.clone()),
                )
        }))
        .into_any_element()
}
