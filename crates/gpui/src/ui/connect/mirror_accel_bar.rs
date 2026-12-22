//! 可复用 GitHub / `gh-proxy` 下载镜像加速配置条（共用于「设置」与「远程设备」页）。

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled, Window, div, px,
};
use zhuye_desktop_host::domain::download_mirrors::{DownloadAccelerationOptions, MirrorMode};

use crate::i18n::I18nState;
use crate::stores::PreferencesStore;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{ToastDispatch, pill_btn, theme, tr};

const PRESET_MIRRORS: [&str; 3] = [
    "https://gh-proxy.com/",
    "https://gh-proxy.org/",
    "https://ghfast.top/",
];

/// 全局镜像加速配置面板实体（支持自定义前缀与预设镜像切换，实时同步至 `PreferencesStore`）。
pub(crate) struct MirrorAccelBar {
    auto_id: &'static str,
    direct_id: &'static str,
    custom_in: Entity<InputState>,
}

fn read_accel(cx: &App) -> DownloadAccelerationOptions {
    cx.try_global::<PreferencesStore>()
        .map(|p| p.snapshot().download_accel)
        .unwrap_or_else(zhuye_desktop_host::services::download::global_accel_options)
}

impl MirrorAccelBar {
    pub(crate) fn new(
        auto_id: &'static str,
        direct_id: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let cur = read_accel(cx);
        let ph = tr("mirror.accel.customPlaceholder", cx);
        let custom_in = cx.new(|cx| {
            let mut st = InputState::new(window, cx).placeholder(ph);
            if let Some(m) = cur.custom_mirror.as_deref()
                && !m.trim().is_empty()
            {
                st.set_value(m, window, cx);
            }
            st
        });
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let ph = tr("mirror.accel.customPlaceholder", cx);
            this.custom_in
                .update(cx, |st, cx| st.set_placeholder(ph, window, cx));
            cx.notify();
        })
        .detach();
        Self {
            auto_id,
            direct_id,
            custom_in,
        }
    }

    fn apply_accel(&self, mode: MirrorMode, custom_raw: Option<String>, cx: &mut Context<Self>) {
        let custom = custom_raw
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let next = DownloadAccelerationOptions {
            mode,
            custom_mirror: custom,
        };
        if let Some(p) = cx.try_global::<PreferencesStore>() {
            p.set_download_accel(next);
        } else {
            zhuye_desktop_host::services::download::set_global_accel_options(next);
        }
        let msg = tr("mirror.accel.savedToast", cx);
        ToastDispatch::info(cx, msg);
        cx.notify();
    }
}

impl Render for MirrorAccelBar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t: ZhuyeTheme = theme(cx);
        let accel = read_accel(cx);

        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(10.0))
            .rounded(px(RADIUS_SM))
            .bg(t.bg_2)
            .border_1()
            .border_color(t.line)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(t.fg_2)
                            .child(tr("mirror.accel.title", cx)),
                    )
                    .child(
                        div()
                            .p(px(2.0))
                            .rounded(px(RADIUS_MD))
                            .bg(t.bg)
                            .border_1()
                            .border_color(t.line)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(2.0))
                            .child(
                                pill_btn(
                                    self.auto_id,
                                    tr("mirror.accel.modeAuto", cx),
                                    accel.mode == MirrorMode::AutoFailover,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let cur = this.custom_in.read(cx).value().to_string();
                                        this.apply_accel(MirrorMode::AutoFailover, Some(cur), cx);
                                    },
                                )),
                            )
                            .child(
                                pill_btn(
                                    self.direct_id,
                                    tr("mirror.accel.modeDirect", cx),
                                    accel.mode == MirrorMode::DirectFirst,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let cur = this.custom_in.read(cx).value().to_string();
                                        this.apply_accel(MirrorMode::DirectFirst, Some(cur), cx);
                                    },
                                )),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(Input::new(&self.custom_in).small()),
                    )
                    .child(
                        pill_btn(
                            format!("{}-apply", self.auto_id),
                            tr("mirror.accel.saveCustom", cx),
                            false,
                            &t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            let cur = this.custom_in.read(cx).value().to_string();
                            let mode = read_accel(cx).mode;
                            this.apply_accel(mode, Some(cur), cx);
                        })),
                    ),
            )
            .child(div().flex().flex_row().flex_wrap().gap(px(6.0)).children(
                PRESET_MIRRORS.into_iter().enumerate().map(|(idx, preset)| {
                    let active = accel.custom_mirror.as_deref() == Some(preset);
                    pill_btn(format!("{}-preset-{idx}", self.auto_id), preset, active, &t).on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.custom_in
                                .update(cx, |st, cx| st.set_value(preset, window, cx));
                            this.apply_accel(
                                MirrorMode::AutoFailover,
                                Some(preset.to_string()),
                                cx,
                            );
                        }),
                    )
                }),
            ))
    }
}
