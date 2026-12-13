//! 首次 SSH 连接 `known_hosts` 主机公钥指纹核验确认弹窗。

use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::connect::HostKeyFingerprint;

use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{badge_pill, pill_btn, tr, tr_vars};

/// 挂起的 `known_hosts` 指纹信任上下文（点击「信任并继续」后无感续跑原操作）。
#[derive(Debug, Clone)]
pub(crate) struct KnownHostsPrompt {
    pub entry: String,
    pub host: String,
    pub port: u16,
    pub known_hosts_path: String,
    pub fingerprints: Vec<HostKeyFingerprint>,
    pub mismatch: bool,
    pub action: PendingRemoteAction,
}

/// 等待主机密钥确认后再自动重试的 SSH 动作。
#[derive(Debug, Clone)]
pub(crate) enum PendingRemoteAction {
    Test {
        host_name: Option<String>,
        host: String,
        port: u16,
        user: Option<String>,
        password: Option<String>,
    },
    Bootstrap {
        host_name: String,
        password: Option<String>,
    },
    Connect {
        host_name: String,
        cwd: String,
        password: Option<String>,
    },
    Resume {
        host_name: String,
        sid: String,
        cwd: Option<String>,
        password: Option<String>,
        open_chat: bool,
    },
    History {
        host_name: String,
        password: Option<String>,
    },
}

/// 渲染 `known_hosts` 指纹核验模态浮层（消费 `ZhuyeTheme` 语义令牌）。
pub(crate) fn render_known_hosts_modal<F1, F2>(
    prompt: &KnownHostsPrompt,
    t: &ZhuyeTheme,
    cx: &App,
    on_cancel: F1,
    on_trust: F2,
) -> AnyElement
where
    F1: Fn(&mut gpui_kit::App) + 'static,
    F2: Fn(&mut gpui_kit::App) + 'static,
{
    let title = tr("remote.kh.title", cx);
    let desc = if prompt.mismatch {
        tr("remote.kh.mismatchWarn", cx)
    } else {
        tr_vars(
            "remote.kh.desc",
            &[
                ("entry", prompt.entry.clone()),
                ("path", prompt.known_hosts_path.clone()),
            ],
            cx,
        )
    };
    let mut backdrop = t.bg;
    backdrop.a = if t.is_dark { 0.72 } else { 0.55 };
    div()
        .id("known-hosts-backdrop")
        .absolute()
        .inset_0()
        .bg(backdrop)
        .flex()
        .items_center()
        .justify_center()
        .p(px(20.0))
        .on_click(|_, _, _| {})
        .child(
            div()
                .id("known-hosts-dialog")
                .w(px(520.0))
                .max_w_full()
                .p(px(16.0))
                .rounded(px(RADIUS_MD))
                .bg(t.surface)
                .border_1()
                .border_color(if prompt.mismatch { t.danger } else { t.line })
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(t.fs_md))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(if prompt.mismatch { t.danger } else { t.fg })
                                .child(title),
                        )
                        .child(badge_pill(
                            format!("{}:{}", prompt.host, prompt.port),
                            t.bg_2,
                            t.fg_2,
                            t,
                        )),
                )
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(if prompt.mismatch { t.danger } else { t.fg_2 })
                        .child(desc),
                )
                .child(
                    div()
                        .p(px(10.0))
                        .rounded(px(RADIUS_SM))
                        .bg(t.bg_2)
                        .border_1()
                        .border_color(t.line)
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .children(prompt.fingerprints.iter().map(|fp| {
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(badge_pill(fp.key_type.clone(), t.surface_2, t.fg_2, t))
                                .child(
                                    div()
                                        .flex_1()
                                        .text_size(px(t.fs_xs))
                                        .text_color(t.fg)
                                        .child(fp.fingerprint.clone()),
                                )
                        })),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(px(8.0))
                        .child(
                            pill_btn("kh-cancel", tr("remote.kh.cancel", cx), false, t)
                                .on_click(move |_, _, cx| on_cancel(cx)),
                        )
                        .when(!prompt.mismatch, |row| {
                            row.child(
                                pill_btn("kh-trust", tr("remote.kh.trust", cx), true, t)
                                    .on_click(move |_, _, cx| on_trust(cx)),
                            )
                        }),
                ),
        )
        .into_any_element()
}
