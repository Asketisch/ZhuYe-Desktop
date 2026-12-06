//! 用户偏好审批的渲染与操作 —— Memory 页「偏好」页签。
//!
//! 模型侧 `preference` 工具观察到的 pending 偏好在这里接受 / 拒绝 / 忘记;
//! 判定源是宿主 `services::preference`(与 CLI 同一份 `preferences.json`,
//! 跨进程锁共享)。active 之前偏好不参与注入。

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, IntoElement, ParentElement as _, StatefulInteractiveElement as _, Styled, div, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::preference::PreferenceInfo;

use crate::app::HostRuntime;
use crate::stores::types::ToastKind;
use crate::theme::tokens::{RADIUS_MD, ZhuyeTheme};
use crate::ui::knowledge::memory_page::MemoryPageView;
use crate::ui::primitives::{badge_pill, danger_btn, pill_btn, tr, tr_vars};

impl MemoryPageView {
    /// 异步加载偏好列表(pending 在前,与审批优先级一致)。
    pub(super) fn load_preferences(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let rt = host.tokio.clone();
        cx.spawn(async move |weak, cx| {
            let res = rt
                .spawn(async move { services::preference::list_preferences() })
                .await;
            let _ = weak.update(cx, |this, cx| {
                match res {
                    Ok(Ok(list)) => {
                        let mut list = list;
                        list.sort_by_key(|p| services::preference::status_rank(&p.status));
                        this.prefs = list;
                    }
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 提交一条审批动作(accept / reject / forget)后刷新。
    pub(super) fn review_preference(
        &mut self,
        action: &'static str,
        key: String,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.busy = true;
        cx.notify();
        let rt = host.tokio.clone();
        cx.spawn(async move |weak, cx| {
            let res = rt
                .spawn(async move {
                    match action {
                        "accept" => services::preference::accept_preference(&key),
                        "reject" => services::preference::reject_preference(&key),
                        _ => services::preference::forget_preference(&key),
                    }
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                if let Ok(Err(e)) = res {
                    this.error = Some(e.msg);
                } else {
                    if action == "accept"
                        && let Some(h) = cx.try_global::<crate::stores::AgentStoreHandle>().cloned()
                    {
                        h.0.update(cx, |s, cx| {
                            s.push_toast(ToastKind::Success, tr("common.saved", cx), cx);
                        });
                    }
                    this.load_preferences(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// 状态徽标(pending 强调色,active 正色,rejected 弱化)。
fn status_badge(status: &str, t: &ZhuyeTheme, cx: &gpui_kit::App) -> gpui_kit::AnyElement {
    let (label, bg, fg) = match status {
        "active" => ("pref.status.active", t.accent_bg, t.accent),
        "rejected" => ("pref.status.rejected", t.fill, t.fg_3),
        _ => ("pref.status.pending", t.warn_bg, t.warn),
    };
    badge_pill(tr(label, cx), bg, fg, t).into_any_element()
}

/// 偏好列表:每条含状态徽标、观察次数、证据与审批按钮。
pub(super) fn render_preferences(
    prefs: &[PreferenceInfo],
    busy: bool,
    t: &ZhuyeTheme,
    cx: &mut Context<MemoryPageView>,
) -> gpui_kit::AnyElement {
    if prefs.is_empty() {
        return div()
            .p(px(20.0))
            .text_size(px(t.fs_sm))
            .text_color(t.fg_3)
            .child(tr("pref.empty", cx))
            .into_any_element();
    }
    let mut col = div().flex().flex_col().gap(px(10.0));
    for (idx, pref) in prefs.iter().enumerate() {
        let (p_accept, p_reject, p_forget) = (
            (pref.key.clone(), "accept"),
            (pref.key.clone(), "reject"),
            (pref.key.clone(), "forget"),
        );
        let evidence = pref.evidence.clone();
        col = col.child(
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
                        .gap(px(8.0))
                        .child(status_badge(&pref.status, t, cx))
                        .child(
                            div()
                                .text_size(px(t.fs_sm))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(t.fg)
                                .child(pref.key.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_3)
                                .child(tr_vars(
                                    "pref.observations",
                                    &[("count", pref.observations.to_string())],
                                    cx,
                                )),
                        ),
                )
                .child(
                    div()
                        .text_size(px(t.fs_sm))
                        .text_color(t.fg_2)
                        .child(pref.value.clone()),
                )
                .when_some(
                    (!evidence.is_empty()).then_some(evidence),
                    |el, evidence| {
                        el.child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_3)
                                .child(format!(
                                    "{}: {}",
                                    tr("pref.evidenceLabel", cx),
                                    evidence.join("；")
                                )),
                        )
                    },
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .when(pref.status == "pending" && !busy, |el| {
                            el.child(
                                pill_btn(
                                    format!("pref-accept-{idx}"),
                                    tr("pref.accept", cx),
                                    true,
                                    t,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.review_preference(p_accept.1, p_accept.0.clone(), cx)
                                    },
                                )),
                            )
                            .child(
                                danger_btn(format!("pref-reject-{idx}"), tr("pref.reject", cx), t)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.review_preference(p_reject.1, p_reject.0.clone(), cx)
                                    })),
                            )
                        })
                        .when(!busy, |el| {
                            el.child(
                                pill_btn(
                                    format!("pref-forget-{idx}"),
                                    tr("pref.forget", cx),
                                    false,
                                    t,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.review_preference(p_forget.1, p_forget.0.clone(), cx)
                                    },
                                )),
                            )
                        }),
                ),
        );
    }
    col.into_any_element()
}
