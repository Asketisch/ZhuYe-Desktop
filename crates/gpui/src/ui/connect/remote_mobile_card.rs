//! 移动端 Web 控制端点卡片（双栏配对工作室：静区 QR、等宽地址、一键复制与 HTTPS 命令）。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    ClipboardItem, Context, ParentElement as _, StatefulInteractiveElement as _, Styled, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::connect::{QrMatrix, TailscaleTrustMode, encode_qr};

use super::remote_page::RemotePageView;
use super::remote_tailscale_peer::switch_item;
use crate::app::HostRuntime;
use crate::theme::tokens::{
    QR_BG_HEX, QR_INK_HEX, RADIUS_LG, RADIUS_MD, RADIUS_SM, ZhuyeTheme, rgb_hex,
};
use crate::ui::primitives::{ToastDispatch, badge_pill, pill_btn, tr, tr_vars};

fn encode_query_val(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 8);
    for b in raw.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// 将纯 Rust `QrMatrix` 以水平游程合并块渲染到高对比白底静区容器中，保证高 DPI 清晰可扫。
fn render_qr_matrix(matrix: &QrMatrix, module_px: f32) -> gpui_kit::Div {
    let quiet = 3usize;
    let total_px = (matrix.size + quiet * 2) as f32 * module_px;
    let mut rows = Vec::with_capacity(matrix.size);
    for r in 0..matrix.size {
        let mut row = div()
            .flex()
            .flex_row()
            .h(px(module_px))
            .w(px(matrix.size as f32 * module_px));
        let mut c = 0;
        while c < matrix.size {
            let dark = matrix.get(r, c);
            let start = c;
            while c < matrix.size && matrix.get(r, c) == dark {
                c += 1;
            }
            let span_w = (c - start) as f32 * module_px;
            let seg = div().h(px(module_px)).w(px(span_w));
            row = row.child(if dark {
                seg.bg(rgb_hex(QR_INK_HEX))
            } else {
                seg
            });
        }
        rows.push(row);
    }
    div()
        .w(px(total_px))
        .h(px(total_px))
        .p(px(quiet as f32 * module_px))
        .rounded(px(RADIUS_MD))
        .bg(rgb_hex(QR_BG_HEX))
        .flex()
        .flex_col()
        .flex_shrink_0()
        .children(rows)
}

impl RemotePageView {
    fn derive_mobile_url(&self, port: u16, include_token: Option<&str>) -> String {
        let host = self
            .tailscale
            .as_ref()
            .and_then(|ts| {
                ts.dns_name
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| ts.ipv4.first().map(String::as_str))
            })
            .unwrap_or("127.0.0.1");
        let base = format!("http://{host}:{port}/mobile");
        match include_token.filter(|t| !t.trim().is_empty()) {
            Some(tok) => format!("{base}?token={}", encode_query_val(tok.trim())),
            None => base,
        }
    }

    pub(super) fn render_mobile_web_card(
        &mut self,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let auth_token = cx
            .try_global::<HostRuntime>()
            .and_then(|h| h.agent.remote_config().auth_token)
            .filter(|tok| !tok.trim().is_empty());
        let port = self.status_port;
        let enabled = self.enable_mobile_web;
        let active_url = port.filter(|_| enabled).map(|p| {
            let tok = if self.qr_include_token {
                auth_token.as_deref()
            } else {
                None
            };
            self.derive_mobile_url(p, tok)
        });
        let clean_url = port
            .filter(|_| enabled)
            .map(|p| self.derive_mobile_url(p, None));
        let qr_res = active_url.as_deref().map(encode_qr);
        let badge_text = match (enabled, port) {
            (true, Some(p)) => tr_vars(
                "remote.mobile.badgeListening",
                &[("port", p.to_string())],
                cx,
            ),
            (true, None) => tr("remote.mobile.badgeStopped", cx),
            (false, _) => tr("remote.mobile.badgeDisabled", cx),
        };
        let (badge_bg, badge_fg) = match (enabled, port) {
            (true, Some(_)) => (t.ok_bg, t.ok),
            (true, None) => (t.warn_bg, t.warn),
            (false, _) => (t.fill, t.fg_3),
        };
        let has_token = auth_token.is_some();

        div()
            .p(px(16.0))
            .rounded(px(RADIUS_LG))
            .bg(t.surface)
            .border_1()
            .border_color(t.line)
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .min_w(px(220.0))
                            .flex_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        Icon::new(IconName::Globe)
                                            .size(px(15.0))
                                            .text_color(t.accent),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(t.fs_md))
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(t.fg)
                                            .child(tr("remote.mobile.title", cx)),
                                    )
                                    .child(badge_pill(badge_text, badge_bg, badge_fg, t)),
                            )
                            .child(
                                div()
                                    .text_size(px(t.fs_xs))
                                    .text_color(t.fg_3)
                                    .child(tr("remote.mobile.desc", cx)),
                            ),
                    )
                    .child(switch_item(
                        "mobile-web-enable-sw",
                        enabled,
                        tr("remote.mobile.enableToggle", cx),
                        t,
                        cx.listener(|this, next: &bool, _, cx| {
                            let v = *next;
                            this.update_sharing_policy(|c| c.enable_mobile_web = v, cx);
                        }),
                    )),
            )
            .when_some(active_url, |card, url| {
                let copy_target = url.clone();
                let copy_clean = clean_url.clone().unwrap_or_else(|| url.clone());
                let https_cmd = port
                    .map(|p| format!("tailscale serve --bg {p}"))
                    .unwrap_or_default();
                let https_copy = https_cmd.clone();
                let module_px = match &qr_res {
                    Some(Ok(m)) if m.size <= 33 => 4.0,
                    _ => 3.0,
                };
                card.child(
                    div()
                        .p(px(14.0))
                        .rounded(px(RADIUS_MD))
                        .bg(t.bg_2)
                        .border_1()
                        .border_color(t.line)
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(18.0))
                        .child(
                            div()
                                .p(px(6.0))
                                .rounded(px(RADIUS_MD))
                                .bg(t.surface)
                                .border_1()
                                .border_color(t.line)
                                .flex_shrink_0()
                                .child(match qr_res {
                                    Some(Ok(mat)) => render_qr_matrix(&mat, module_px),
                                    Some(Err(err)) => div()
                                        .p(px(10.0))
                                        .text_size(px(t.fs_xs))
                                        .text_color(t.warn)
                                        .child(tr_vars(
                                            "remote.mobile.qrError",
                                            &[("err", err)],
                                            cx,
                                        )),
                                    None => div(),
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(240.0))
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .text_size(px(t.fs_xs))
                                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                                .text_color(t.fg_3)
                                                .child(tr("remote.mobile.urlLabel", cx)),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w(px(0.0))
                                                        .px(px(10.0))
                                                        .py(px(7.0))
                                                        .rounded(px(RADIUS_SM))
                                                        .bg(t.bg)
                                                        .border_1()
                                                        .border_color(t.line)
                                                        .text_size(px(t.fs_xs))
                                                        .text_color(t.fg)
                                                        .truncate()
                                                        .child(copy_clean),
                                                )
                                                .child(
                                                    pill_btn(
                                                        "mobile-web-copy-url",
                                                        tr("remote.mobile.copyUrl", cx),
                                                        true,
                                                        t,
                                                    )
                                                    .on_click(cx.listener(move |_, _, _, cx| {
                                                        cx.write_to_clipboard(
                                                            ClipboardItem::new_string(
                                                                copy_target.clone(),
                                                            ),
                                                        );
                                                        let msg =
                                                            tr("remote.mobile.copiedToast", cx);
                                                        ToastDispatch::info(cx, msg);
                                                    })),
                                                ),
                                        ),
                                )
                                .when(has_token, |col| {
                                    col.child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .flex_wrap()
                                            .gap(px(10.0))
                                            .child(switch_item(
                                                "mobile-web-qr-tok-sw",
                                                self.qr_include_token,
                                                tr("remote.mobile.includeTokenToggle", cx),
                                                t,
                                                cx.listener(|this, next: &bool, _, cx| {
                                                    this.qr_include_token = *next;
                                                    cx.notify();
                                                }),
                                            )),
                                    )
                                })
                                .child({
                                    let serve_ready = has_token
                                        && matches!(
                                            self.trust_mode,
                                            TailscaleTrustMode::TokenOnly
                                                | TailscaleTrustMode::SameUserAuto
                                        );
                                    if serve_ready {
                                        div()
                                            .px(px(10.0))
                                            .py(px(6.0))
                                            .rounded(px(RADIUS_SM))
                                            .bg(t.surface)
                                            .border_1()
                                            .border_color(t.line)
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w(px(0.0))
                                                    .text_size(px(t.fs_xs))
                                                    .text_color(t.fg_3)
                                                    .truncate()
                                                    .child(tr_vars(
                                                        "remote.mobile.httpsHint",
                                                        &[("cmd", https_cmd)],
                                                        cx,
                                                    )),
                                            )
                                            .child(
                                                pill_btn(
                                                    "mobile-web-copy-https",
                                                    tr("common.copy", cx),
                                                    false,
                                                    t,
                                                )
                                                .on_click(cx.listener(move |_, _, _, cx| {
                                                    cx.write_to_clipboard(
                                                        ClipboardItem::new_string(
                                                            https_copy.clone(),
                                                        ),
                                                    );
                                                    let msg = tr("common.copied", cx);
                                                    ToastDispatch::info(cx, msg);
                                                })),
                                            )
                                    } else {
                                        div()
                                            .px(px(10.0))
                                            .py(px(6.0))
                                            .rounded(px(RADIUS_SM))
                                            .bg(t.warn_bg)
                                            .border_1()
                                            .border_color(t.line)
                                            .text_size(px(t.fs_xs))
                                            .text_color(t.warn)
                                            .child(tr("remote.mobile.httpsRequiresToken", cx))
                                    }
                                }),
                        ),
                )
            })
    }
}
