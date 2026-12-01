//! Media Studio 图片资产扫描、格式/尺寸转换与真实截屏后端面板。

use std::path::PathBuf;

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::telemetry::{ImageProcessSpec, MediaAsset, MediaCapabilities};

use crate::app::HostRuntime;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM};
use crate::ui::primitives::{ToastDispatch, badge_pill, pill_btn, theme, tr};

/// Media Studio & Computer Use 控制子页。
pub struct MediaTabState {
    caps: MediaCapabilities,
    assets: Vec<MediaAsset>,
    dir_in: Entity<InputState>,
    out_in: Entity<InputState>,
    selected_asset: Option<PathBuf>,
    last_capture_b64_len: Option<usize>,
}

impl MediaTabState {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ws = cx
            .try_global::<HostRuntime>()
            .map(|rt| rt.agent.workspace().display().to_string())
            .unwrap_or_else(|| ".".into());
        let mut this = Self {
            caps: services::telemetry::media_capabilities(),
            assets: Vec::new(),
            dir_in: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(ws)
                    .placeholder("扫描图片目录路径")
            }),
            out_in: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value("/tmp/zhuye-out.webp")
                    .placeholder("转换输出路径")
            }),
            selected_asset: None,
            last_capture_b64_len: None,
        };
        this.scan(cx);
        this
    }

    pub fn scan(&mut self, cx: &mut Context<Self>) {
        self.caps = services::telemetry::media_capabilities();
        let dir = PathBuf::from(self.dir_in.read(cx).value().trim());
        self.assets = services::telemetry::list_media(&dir).unwrap_or_default();
        cx.notify();
    }
}

impl Render for MediaTabState {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        div()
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
                    .items_center()
                    .gap(px(8.0))
                    .flex_wrap()
                    .child(
                        Icon::new(IconName::GalleryVerticalEnd)
                            .size(px(15.0))
                            .text_color(t.accent),
                    )
                    .child(badge_pill(
                        format!("image: {}", self.caps.image_backend),
                        t.fill,
                        t.fg_2,
                        &t,
                    ))
                    .child(badge_pill(
                        format!("computer: {}", self.caps.computer_backend),
                        t.fill,
                        t.fg_2,
                        &t,
                    ))
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_3)
                            .child(self.caps.note.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().flex_1().child(Input::new(&self.dir_in)))
                    .child(
                        pill_btn("media-scan", "扫描目录", false, &t)
                            .on_click(cx.listener(|this, _, _, cx| this.scan(cx))),
                    )
                    .child(
                        pill_btn("media-shot", "截取当前屏幕", true, &t).on_click(cx.listener(
                            |this, _, _, cx| match services::telemetry::screenshot_base64() {
                                Ok(b64) => {
                                    this.last_capture_b64_len = Some(b64.len());
                                    ToastDispatch::info(
                                        cx,
                                        format!("截屏成功 ({} base64 chars)", b64.len()),
                                    );
                                    cx.notify();
                                }
                                Err(e) => ToastDispatch::error(cx, e.msg),
                            },
                        )),
                    ),
            )
            .when_some(self.last_capture_b64_len, |d, len| {
                d.child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_3)
                        .child(format!("最近一次实时截屏 PNG Base64 长度: {len}")),
                )
            })
            .when_some(self.selected_asset.clone(), |d, src| {
                d.child(
                    div()
                        .p(px(10.0))
                        .rounded(px(RADIUS_MD))
                        .bg(t.surface_2)
                        .border_1()
                        .border_color(t.line)
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_2)
                                .child(format!("已选: {}", src.display())),
                        )
                        .child(div().flex_1().child(Input::new(&self.out_in)))
                        .child(
                            pill_btn("media-proc", "转换导出", true, &t).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let spec = ImageProcessSpec {
                                        input_path: src.display().to_string(),
                                        output_path: this
                                            .out_in
                                            .read(cx)
                                            .value()
                                            .trim()
                                            .to_string(),
                                        format: None,
                                        width: None,
                                        height: None,
                                        quality: Some(90),
                                    };
                                    match services::telemetry::process_image(&spec) {
                                        Ok(res) => ToastDispatch::info(
                                            cx,
                                            format!("已处理图片: {}", res.output_path),
                                        ),
                                        Err(e) => ToastDispatch::error(cx, e.msg),
                                    }
                                },
                            )),
                        ),
                )
            })
            .when(self.assets.is_empty(), |d| {
                d.child(
                    div()
                        .p(px(14.0))
                        .rounded(px(RADIUS_MD))
                        .bg(t.surface)
                        .text_size(px(t.fs_sm))
                        .text_color(t.fg_4)
                        .child(tr("media.empty", cx)),
                )
            })
            .children(self.assets.iter().map(|asset| {
                let p = asset.path.clone();
                let selected = self.selected_asset.as_ref() == Some(&p);
                div()
                    .p(px(8.0))
                    .rounded(px(RADIUS_SM))
                    .bg(if selected { t.accent_soft } else { t.surface })
                    .border_1()
                    .border_color(if selected { t.accent_line } else { t.line })
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_2)
                            .child(format!("{} ({} B)", asset.filename, asset.size_bytes)),
                    )
                    .child(
                        pill_btn(
                            gpui_kit::SharedString::from(format!("med-sel-{}", asset.filename)),
                            "选择处理",
                            selected,
                            &t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selected_asset = Some(p.clone());
                            cx.notify();
                        })),
                    )
            }))
    }
}
