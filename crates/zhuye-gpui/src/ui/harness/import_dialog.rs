//! 外部 Agent 会话导入向导原生 Dialog 视图（支持来源切换、手动选文件、勾选、预演与一键打开）。

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::Input;
use gpui_kit::component::{Disableable as _, Icon, IconName, Sizable as _, WindowExt as _};
use gpui_kit::{
    App, AppContext as _, Entity, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::domain::session_import::{DiscoveredImportSession, ImportSourceKind};

use crate::theme::tokens::{RADIUS_SM, ZhuyeTheme};
use crate::ui::harness::import_dialog_parts::{
    render_options_row, render_report_card, render_session_list,
};
use crate::ui::harness::import_dialog_state::ImportDialogState;
use crate::ui::primitives::{icon_btn_tip, pill_btn, theme, tr, tr_vars};

/// 打开外部 Agent 会话导入原生 Dialog（扫描本机 `$HOME/.claude` 与 `$HOME/.codex`）。
pub fn open_import_sessions_dialog(window: &mut Window, cx: &mut App) {
    open_import_sessions_dialog_scoped(None, None, !cfg!(test), window, cx);
}

/// 打开外部 Agent 会话导入原生 Dialog（可由测试显式指定隔离路径与是否启动即扫描）。
pub(crate) fn open_import_sessions_dialog_scoped(
    base_override: Option<std::path::PathBuf>,
    home_override: Option<std::path::PathBuf>,
    auto_discover: bool,
    window: &mut Window,
    cx: &mut App,
) -> Entity<ImportDialogState> {
    let return_focus = window.focused(cx);
    let state = cx.new(|cx| ImportDialogState::new(base_override, home_override, window, cx));
    if auto_discover {
        state.update(cx, |s, cx| s.discover(ImportSourceKind::Auto, cx));
    }
    let focused_once = std::cell::Cell::new(true);
    let state_ret = state.clone();

    window.open_dialog(cx, move |dialog, window, cx| {
        if focused_once.replace(false) {
            state.focus_handle(cx).focus(window, cx);
        }
        let t = theme(cx);
        let filtered = state.read(cx).filtered_items(cx);
        let selected_count = state.read(cx).selected.len();
        let total_count = state.read(cx).items.len();
        let loading = state.read(cx).loading;
        let running = state.read(cx).running;
        let dry_run = state.read(cx).dry_run;
        let has_selection = selected_count > 0;

        let st_cancel = return_focus.clone();
        let st_btn_cancel = return_focus.clone();
        let st_ok = state.clone();
        let st_btn_run = state.clone();
        let count_str = selected_count.to_string();
        let commit_label = if running {
            tr("import.btnRunning", cx)
        } else if dry_run {
            tr_vars("import.btnPreview", &[("count", &count_str)], cx)
        } else {
            tr_vars("import.btnImport", &[("count", &count_str)], cx)
        };

        dialog
            .centered()
            .width(px(640.0))
            .overlay_closable(false)
            .title(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Icon::new(gpui_kit::assets::IconName::Download)
                            .size(px(16.0))
                            .text_color(t.accent),
                    )
                    .child(tr("import.title", cx)),
            )
            .on_cancel(move |_, window, cx| {
                if let Some(handle) = &st_cancel {
                    handle.focus(window, cx);
                }
                true
            })
            .on_ok(move |_, _, cx| {
                st_ok.update(cx, |s, cx| s.run_import(cx));
                false
            })
            .child(render_dialog_body(&state, &filtered, &t, cx))
            .footer(
                DialogFooter::new()
                    .w_full()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_3)
                            .child(tr_vars(
                                "import.selectedSummary",
                                &[
                                    ("selected", &selected_count.to_string()),
                                    ("total", &total_count.to_string()),
                                ],
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                Button::new("import-dlg-close")
                                    .ghost()
                                    .debug_selector(|| "import-dlg-close".into())
                                    .label(tr("common.close", cx))
                                    .on_click(move |_, window, cx| {
                                        window.close_dialog(cx);
                                        if let Some(handle) = &st_btn_cancel {
                                            handle.focus(window, cx);
                                        }
                                    }),
                            )
                            .child(
                                Button::new("import-dlg-run")
                                    .primary()
                                    .disabled(loading || running || !has_selection)
                                    .debug_selector(|| "import-dlg-run".into())
                                    .label(commit_label)
                                    .on_click(move |_, _, cx| {
                                        st_btn_run.update(cx, |s, cx| s.run_import(cx));
                                    }),
                            ),
                    ),
            )
    });

    state_ret
}

fn render_dialog_body(
    state: &Entity<ImportDialogState>,
    filtered: &[DiscoveredImportSession],
    t: &ZhuyeTheme,
    cx: &App,
) -> impl IntoElement {
    let snap = state.read(cx);
    let source_filter = snap.source_filter;
    let search_input = snap.search_input.clone();
    let loading = snap.loading;
    let dry_run = snap.dry_run;
    let include_thinking = snap.include_thinking;
    let force = snap.force;
    let error = snap.error.clone();
    let report = snap.report.clone();
    let total_items = snap.items.len();

    div()
        .id("import-dlg-root")
        .debug_selector(|| "import-dlg-root".into())
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .text_size(px(t.fs_xs))
                .text_color(t.fg_3)
                .child(tr("import.subtitle", cx)),
        )
        .child(render_source_toolbar(state, source_filter, loading, t, cx))
        .child(render_filter_bar(state, &search_input, total_items, cx))
        .when_some(error, |el, msg| {
            el.child(
                div()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(RADIUS_SM))
                    .bg(t.danger_bg)
                    .text_size(px(t.fs_xs))
                    .text_color(t.danger)
                    .child(msg),
            )
        })
        .child(render_session_list(state, filtered, loading, t, cx))
        .child(render_options_row(
            state,
            dry_run,
            include_thinking,
            force,
            t,
            cx,
        ))
        .when_some(report, |el, rep| el.child(render_report_card(&rep, t, cx)))
}

fn render_source_toolbar(
    state: &Entity<ImportDialogState>,
    active_kind: ImportSourceKind,
    loading: bool,
    t: &ZhuyeTheme,
    cx: &App,
) -> gpui_kit::Div {
    let st_pick = state.clone();
    let st_refresh = state.clone();
    let sources = [
        (
            "imp-kind-auto",
            ImportSourceKind::Auto,
            tr("import.all", cx),
        ),
        (
            "imp-kind-claude",
            ImportSourceKind::ClaudeCode,
            tr("import.source.claudeCode", cx),
        ),
        (
            "imp-kind-codex",
            ImportSourceKind::Codex,
            tr("import.source.codex", cx),
        ),
    ];

    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .children(sources.into_iter().map(|(id, kind, label)| {
                    let st = state.clone();
                    pill_btn(id, label, active_kind == kind, t).on_click(move |_, _, cx| {
                        st.update(cx, |s, cx| s.discover(kind, cx));
                    })
                })),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .child(
                    Button::new("import-dlg-pick")
                        .ghost()
                        .small()
                        .debug_selector(|| "import-dlg-pick".into())
                        .label(tr("import.pickFiles", cx))
                        .on_click(move |_, _, cx| {
                            st_pick.update(cx, |s, cx| s.pick_and_inspect(cx));
                        }),
                )
                .child(
                    icon_btn_tip(
                        "import-dlg-refresh",
                        IconName::RefreshCw,
                        loading,
                        tr("import.refresh", cx),
                        t,
                    )
                    .on_click(move |_, _, cx| {
                        st_refresh.update(cx, |s, cx| s.discover(active_kind, cx));
                    }),
                ),
        )
}

fn render_filter_bar(
    state: &Entity<ImportDialogState>,
    search_input: &Entity<gpui_kit::component::input::InputState>,
    total_items: usize,
    cx: &App,
) -> gpui_kit::Div {
    let st_all = state.clone();
    let st_new = state.clone();
    let st_clr = state.clone();
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .child(Input::new(search_input)),
        )
        .when(total_items > 0, |row| {
            row.child(
                Button::new("imp-sel-all")
                    .ghost()
                    .small()
                    .label(tr("import.selectAll", cx))
                    .on_click(move |_, _, cx| {
                        st_all.update(cx, |s, cx| s.select_filtered(false, false, cx));
                    }),
            )
            .child(
                Button::new("imp-sel-new")
                    .ghost()
                    .small()
                    .label(tr("import.selectNew", cx))
                    .on_click(move |_, _, cx| {
                        st_new.update(cx, |s, cx| s.select_filtered(true, false, cx));
                    }),
            )
            .child(
                Button::new("imp-sel-clr")
                    .ghost()
                    .small()
                    .label(tr("import.clearSelection", cx))
                    .on_click(move |_, _, cx| {
                        st_clr.update(cx, |s, cx| s.select_filtered(false, true, cx));
                    }),
            )
        })
}
