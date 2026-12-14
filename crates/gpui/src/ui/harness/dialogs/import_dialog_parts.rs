//! 外部 Agent 会话导入向导子组件渲染（列表行、选项行、导入结果报告卡）。

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Sizable as _, WindowExt as _};
use gpui_kit::{
    App, Entity, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::domain::session_import::{
    DiscoveredImportSession, ImportBatchReport, ImportSourceKind,
};

use crate::theme::tokens::{RADIUS_MD, RADIUS_XS, ZhuyeTheme};
use crate::ui::harness::import_dialog_state::ImportDialogState;
use crate::ui::nav::NavController;
use crate::ui::primitives::{badge_pill, tr, tr_vars};

/// 渲染外部会话可滚动列表（加载中 / 空状态 / 会话勾选行）。
pub(super) fn render_session_list(
    state: &Entity<ImportDialogState>,
    filtered: &[DiscoveredImportSession],
    loading: bool,
    t: &ZhuyeTheme,
    cx: &App,
) -> impl IntoElement {
    let selected = &state.read(cx).selected;
    let body = div()
        .id("import-dlg-list")
        .w_full()
        .max_h(px(260.0))
        .min_h(px(140.0))
        .overflow_y_scrollbar()
        .rounded(px(RADIUS_MD))
        .bg(t.surface_2)
        .border_1()
        .border_color(t.line)
        .p(px(6.0))
        .flex()
        .flex_col()
        .gap(px(4.0));

    if loading {
        return body.child(
            div()
                .py(px(40.0))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(t.fs_xs))
                .text_color(t.fg_3)
                .child(tr("import.loading", cx)),
        );
    }

    if filtered.is_empty() {
        return body.child(
            div()
                .py(px(36.0))
                .px(px(16.0))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(t.fs_xs))
                .text_color(t.fg_4)
                .child(tr("import.empty", cx)),
        );
    }

    body.children(filtered.iter().enumerate().map(|(idx, item)| {
        let checked = selected.contains(&item.path);
        let st_row = state.clone();
        let path_for_toggle = item.path.clone();
        let row_id = SharedString::from(format!("imp-row-{idx}-{}", item.thread_id));
        let chk_id = SharedString::from(format!("imp-chk-{idx}-{}", item.thread_id));
        let kind_label = source_kind_label(item.kind, cx);
        let turns_text = tr_vars(
            "import.turnsLabel",
            &[("count", &item.turns.to_string())],
            cx,
        );
        let date_str = item.started_at.format("%Y-%m-%d").to_string();
        let ws_short = item
            .workspace
            .as_deref()
            .and_then(|p| std::path::Path::new(p).file_name().and_then(|n| n.to_str()))
            .unwrap_or("-");
        let hover = t.fill;

        div()
            .id(row_id)
            .w_full()
            .px(px(8.0))
            .py(px(6.0))
            .rounded(px(RADIUS_XS))
            .flex()
            .items_start()
            .gap(px(8.0))
            .hover(move |s| s.bg(hover))
            .child(
                div()
                    .pt(px(2.0))
                    .child(
                        Checkbox::new(chk_id)
                            .checked(checked)
                            .on_click(move |next, _, cx| {
                                st_row
                                    .update(cx, |s, cx| s.toggle_item(&path_for_toggle, *next, cx));
                            }),
                    ),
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
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .truncate()
                                    .text_size(px(t.fs_sm))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.fg)
                                    .child(item.title.clone()),
                            )
                            .child(badge_pill(kind_label, t.accent_bg, t.accent, t))
                            .when(item.already_exists, |r| {
                                r.child(badge_pill(tr("import.existsBadge", cx), t.fill, t.fg_3, t))
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(t.fg_3)
                            .truncate()
                            .child(format!(
                                "{date_str} · {turns_text} · {ws_short} · {}",
                                item.model
                            )),
                    ),
            )
    }))
}

/// 渲染导入参数勾选行（预演 / 保留思考 / 强制覆盖）。
pub(super) fn render_options_row(
    state: &Entity<ImportDialogState>,
    dry_run: bool,
    include_thinking: bool,
    force: bool,
    t: &ZhuyeTheme,
    cx: &App,
) -> impl IntoElement {
    let st_dry = state.clone();
    let st_think = state.clone();
    let st_force = state.clone();
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(14.0))
        .pt(px(2.0))
        .text_size(px(t.fs_xs))
        .text_color(t.fg_2)
        .child(
            Checkbox::new("imp-opt-dry")
                .debug_selector(|| "imp-opt-dry".into())
                .checked(dry_run)
                .label(tr("import.optDryRun", cx))
                .on_click(move |next, _, cx| {
                    st_dry.update(cx, |s, cx| {
                        s.dry_run = *next;
                        cx.notify();
                    });
                }),
        )
        .child(
            Checkbox::new("imp-opt-thinking")
                .checked(include_thinking)
                .label(tr("import.optThinking", cx))
                .on_click(move |next, _, cx| {
                    st_think.update(cx, |s, cx| {
                        s.include_thinking = *next;
                        cx.notify();
                    });
                }),
        )
        .child(
            Checkbox::new("imp-opt-force")
                .checked(force)
                .label(tr("import.optForce", cx))
                .on_click(move |next, _, cx| {
                    st_force.update(cx, |s, cx| {
                        s.force = *next;
                        cx.notify();
                    });
                }),
        )
}

/// 渲染预演或真实写入后的结果摘要卡片（成功条目可一键跳转打开会话）。
pub(super) fn render_report_card(
    rep: &ImportBatchReport,
    t: &ZhuyeTheme,
    cx: &App,
) -> impl IntoElement {
    let imported_txt = tr_vars(
        "import.importedBadge",
        &[("count", &rep.imported.len().to_string())],
        cx,
    );
    let skipped_txt = tr_vars(
        "import.skippedBadge",
        &[("count", &rep.skipped.len().to_string())],
        cx,
    );
    let failed_txt = tr_vars(
        "import.failedBadge",
        &[("count", &rep.failed.len().to_string())],
        cx,
    );

    div()
        .id("import-dlg-report")
        .debug_selector(|| "import-dlg-report".into())
        .p(px(10.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.fg)
                        .child(tr("import.resultSummary", cx)),
                )
                .when(rep.dry_run, |r| {
                    r.child(badge_pill(
                        tr("import.dryRunSuffix", cx),
                        t.accent_bg,
                        t.accent,
                        t,
                    ))
                })
                .child(badge_pill(imported_txt, t.ok_bg, t.ok, t))
                .when(!rep.skipped.is_empty(), |r| {
                    r.child(badge_pill(skipped_txt, t.fill, t.fg_3, t))
                })
                .when(!rep.failed.is_empty(), |r| {
                    r.child(badge_pill(failed_txt, t.danger_bg, t.danger, t))
                }),
        )
        .children(rep.imported.iter().enumerate().take(4).map(|(idx, o)| {
            let tid_open = o.thread_id.clone();
            let can_open = !rep.dry_run;
            let turns_txt = tr_vars("import.turnsLabel", &[("count", &o.turns.to_string())], cx);
            let recs_txt = tr_vars(
                "import.recordsLabel",
                &[("count", &o.records.to_string())],
                cx,
            );
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .text_size(px(11.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_color(t.fg_2)
                        .child(format!("{} · {turns_txt} · {recs_txt}", o.title)),
                )
                .when(can_open, |row| {
                    let btn_id = format!("imp-open-{idx}-{}", o.thread_id);
                    let dbg_id = btn_id.clone();
                    row.child(
                        Button::new(SharedString::from(btn_id))
                            .ghost()
                            .xsmall()
                            .debug_selector(move || dbg_id.clone())
                            .label(tr("import.openSession", cx))
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                NavController::open_session(tid_open.clone(), cx);
                            }),
                    )
                })
        }))
        .children(rep.failed.iter().take(3).map(|f| {
            div()
                .text_size(px(11.0))
                .text_color(t.danger)
                .truncate()
                .child(format!("{}: {}", f.source, f.error))
        }))
}

/// 将来源枚举转换为多语言展示名称。
fn source_kind_label(kind: ImportSourceKind, cx: &App) -> String {
    match kind {
        ImportSourceKind::ClaudeCode => tr("import.source.claudeCode", cx),
        ImportSourceKind::Codex => tr("import.source.codex", cx),
        ImportSourceKind::ZhuyeJsonl | ImportSourceKind::Auto => tr("import.source.zhuyeJsonl", cx),
    }
}
