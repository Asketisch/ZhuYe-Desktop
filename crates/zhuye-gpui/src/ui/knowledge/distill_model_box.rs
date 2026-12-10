//! 记忆蒸馏插件（`memory-distill`）配套端侧 GGUF 模型下载条与下载进度格式化工具。

use gpui_kit::{
    App, ParentElement as _, StatefulInteractiveElement as _, Styled, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::download::DownloadProgress;
use zhuye_desktop_host::services::plugins::LFM_LICENSE_NOTICE;

use crate::theme::tokens::ZhuyeTheme;
use crate::ui::knowledge::release_plugins_card::{ReleasePluginsHandlers, ReleasePluginsUiState};
use crate::ui::primitives::{badge_pill, pill_btn, tr, tr_vars};

/// 渲染 `memory-distill` 端侧 GGUF 量化预设选择、本地状态与一键下载绑定条。
pub(crate) fn render_memory_distill_model_box(
    st: &ReleasePluginsUiState,
    t: &ZhuyeTheme,
    cx: &App,
    h: &ReleasePluginsHandlers,
) -> gpui_kit::Div {
    let presets = &st.lfm_presets;
    let has_local = !st.local_models.is_empty();
    div()
        .pt(px(8.0))
        .border_t_1()
        .border_color(t.line)
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(t.fg_2)
                                .child(tr("marketplace.distillModelTitle", cx)),
                        )
                        .when(has_local, |row| {
                            let names = st
                                .local_models
                                .iter()
                                .map(|m| m.filename.as_str())
                                .collect::<Vec<_>>()
                                .join(", ");
                            row.child(badge_pill(names, t.ok_bg, t.ok, t))
                        }),
                )
                .child(
                    pill_btn(
                        "rel-dl-model",
                        if st.downloading_model {
                            tr("marketplace.downloadingShort", cx)
                        } else {
                            tr("marketplace.downloadAndBindModel", cx)
                        },
                        true,
                        t,
                    )
                    .on_click({
                        let cb = h.on_download_model.clone();
                        move |_, w, cx| cb(w, cx)
                    }),
                ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .children(presets.iter().enumerate().map(|(pi, p)| {
                    let active = st.selected_lfm_quant.eq_ignore_ascii_case(&p.quant);
                    let q = p.quant.clone();
                    let cb = h.on_select_quant.clone();
                    pill_btn(
                        format!("rel-q-{pi}"),
                        format!("{} ({} MiB)", p.quant, p.approx_size_mib),
                        active,
                        t,
                    )
                    .on_click(move |_, w, cx| cb(q.clone(), w, cx))
                })),
        )
        .when(st.downloading_model, |el| {
            let line = format_download_progress_line(st.model_progress.as_ref(), cx);
            el.child(
                div()
                    .text_size(px(t.fs_xs))
                    .text_color(t.accent)
                    .child(line),
            )
        })
        .when_some(st.last_model_outcome.as_ref(), |el, out| {
            el.child(div().text_size(px(t.fs_xs)).text_color(t.ok).child(tr_vars(
                "marketplace.modelBoundDone",
                &[
                    ("file", out.filename.clone()),
                    ("mirror", out.used_mirror.clone()),
                ],
                cx,
            )))
        })
        .child(
            div()
                .text_size(px(11.0))
                .text_color(t.fg_4)
                .child(LFM_LICENSE_NOTICE),
        )
}

/// 格式化下载进度（含已选用镜像、百分比与 KB/s 速率）。
pub(crate) fn format_download_progress_line(prog: Option<&DownloadProgress>, cx: &App) -> String {
    match prog {
        Some(p) if p.speed_kbps > 0 => tr_vars(
            "marketplace.downloadingDetail",
            &[
                ("pct", p.pct.to_string()),
                ("mirror", p.mirror.clone()),
                ("speed", p.speed_kbps.to_string()),
            ],
            cx,
        ),
        Some(p) => tr_vars(
            "marketplace.downloadingPct",
            &[("pct", p.pct.to_string())],
            cx,
        ),
        None => tr("marketplace.preparingDownload", cx),
    }
}
