//! Composer 剪贴板粘贴编排与图片转码（原生图像 / TIFF 转 PNG / 文件路径 / macOS 图文兜底）。

use std::io::Cursor;
use std::path::Path;
#[cfg(all(test, feature = "test-support"))]
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{
    App, ClipboardEntry, ClipboardItem, Context, Focusable as _, ImageFormat, RenderImage, Window,
};
use image::ImageFormat as CrateImageFormat;
use image::RgbaImage;
use zhuye_desktop_host::services::agent::base64_encode;

use crate::os::pasteboard::read_macos_clipboard_image_fallback;
use crate::stores::AgentStoreHandle;
use crate::stores::types::ToastKind;
use crate::ui::input::composer::{ComposerView, StagedAttachment};
use crate::ui::primitives::tr_vars;
use crate::widgets::{rasterize_svg_pixmap, rgba_to_render_image};

/// 单张附件/剪贴板图片的大小上限（64 MiB，与 `composer.upload.tooLarge` 对齐）。
pub(crate) const MAX_IMAGE_BYTES: usize = 64 * 1024 * 1024;

/// 预览缩略图最长边像素（适配 22pt Retina 2x 展示且内存占用极小）。
const THUMB_MAX_EDGE: u32 = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PasteError {
    TooLarge { size: usize },
    DecodeFailed(String),
}

#[cfg(all(test, feature = "test-support"))]
#[derive(Debug)]
pub(crate) enum ClipboardExtract {
    Paths(Vec<PathBuf>),
    Images(Vec<Result<StagedAttachment, PasteError>>),
    None,
}

impl PasteError {
    fn into_toast_message(self, cx: &App) -> String {
        match self {
            Self::TooLarge { size } => tr_vars(
                "composer.upload.tooLarge",
                &[("size", size.to_string())],
                cx,
            ),
            Self::DecodeFailed(msg) => tr_vars("composer.drop.imageFailed", &[("msg", msg)], cx),
        }
    }
}

/// 生成小尺寸 BGRA `RenderImage` 缩略图（解码失败时安全降级为 `None`）。
pub(crate) fn build_thumbnail_render_image(bytes: &[u8], mime: &str) -> Option<Arc<RenderImage>> {
    if bytes.is_empty() {
        return None;
    }
    let hint = mime_to_crate_format(mime);
    let dyn_img = hint
        .and_then(|fmt| image::load_from_memory_with_format(bytes, fmt).ok())
        .or_else(|| image::load_from_memory(bytes).ok())?;
    let rgba = dyn_img.into_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let scaled = if w > THUMB_MAX_EDGE || h > THUMB_MAX_EDGE {
        let ratio = (THUMB_MAX_EDGE as f64) / (w.max(h) as f64);
        let nw = ((w as f64 * ratio).round() as u32).max(1);
        let nh = ((h as f64 * ratio).round() as u32).max(1);
        image::imageops::resize(&rgba, nw, nh, image::imageops::FilterType::Triangle)
    } else {
        rgba
    };
    Some(rgba_to_render_image(scaled))
}

/// 构造 `StagedAttachment::Image`，统一附带 `data_url` 与一次性解码缩略图。
pub(crate) fn build_staged_image(name: String, mime: &str, bytes: Vec<u8>) -> StagedAttachment {
    let data_url = format!("data:{mime};base64,{}", base64_encode(&bytes));
    let thumb = build_thumbnail_render_image(&bytes, mime);
    StagedAttachment::Image {
        name,
        mime: mime.to_string(),
        bytes,
        data_url,
        thumb,
    }
}

/// 将本地图片文件读入并按扩展名归一化为浏览器/模型通用编码格式（TIFF/BMP 自动转 PNG）。
pub(crate) fn stage_image_from_file(
    path: &Path,
    name: &str,
    ext: &str,
) -> Option<StagedAttachment> {
    if let Ok(meta) = std::fs::metadata(path)
        && meta.len() as usize > MAX_IMAGE_BYTES
    {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let (mime, final_bytes) = match ext {
        "jpg" | "jpeg" => ("image/jpeg", bytes),
        "gif" => ("image/gif", bytes),
        "webp" => ("image/webp", bytes),
        "tif" | "tiff" | "bmp" | "ico" => {
            let hint = match ext {
                "tif" | "tiff" => Some(CrateImageFormat::Tiff),
                "bmp" => Some(CrateImageFormat::Bmp),
                "ico" => Some(CrateImageFormat::Ico),
                _ => None,
            };
            let png = transcode_to_png(&bytes, hint).ok()?;
            ("image/png", png)
        }
        _ => ("image/png", bytes),
    };
    Some(build_staged_image(name.to_string(), mime, final_bytes))
}

/// 将任意剪贴板 `ImageFormat` 与字节流转换为可发送的图片附件；TIFF/BMP/ICO/PNM/SVG 自动转 PNG。
pub(crate) fn encoded_image_to_staged(
    bytes: Vec<u8>,
    format: ImageFormat,
    seq: usize,
) -> Result<StagedAttachment, PasteError> {
    if bytes.is_empty() {
        return Err(PasteError::DecodeFailed("empty image payload".into()));
    }
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(PasteError::TooLarge { size: bytes.len() });
    }

    let (mime, ext, final_bytes) = match format {
        ImageFormat::Png => ("image/png", "png", bytes),
        ImageFormat::Jpeg => ("image/jpeg", "jpg", bytes),
        ImageFormat::Webp => ("image/webp", "webp", bytes),
        ImageFormat::Gif => ("image/gif", "gif", bytes),
        ImageFormat::Tiff | ImageFormat::Bmp | ImageFormat::Ico | ImageFormat::Pnm => {
            let png = transcode_to_png(&bytes, gpui_to_crate_format(format))
                .map_err(PasteError::DecodeFailed)?;
            ("image/png", "png", png)
        }
        ImageFormat::Svg => {
            let svg =
                std::str::from_utf8(&bytes).map_err(|e| PasteError::DecodeFailed(e.to_string()))?;
            let pixmap = rasterize_svg_pixmap(svg, 2.0)
                .map_err(|e| PasteError::DecodeFailed(e.to_string()))?;
            let rgba = RgbaImage::from_raw(
                pixmap.width(),
                pixmap.height(),
                pixmap.clone().take_demultiplied(),
            )
            .ok_or_else(|| PasteError::DecodeFailed("invalid SVG raster buffer".into()))?;
            let mut out = Cursor::new(Vec::new());
            image::DynamicImage::ImageRgba8(rgba)
                .write_to(&mut out, CrateImageFormat::Png)
                .map_err(|e| PasteError::DecodeFailed(e.to_string()))?;
            ("image/png", "png", out.into_inner())
        }
    };

    if final_bytes.len() > MAX_IMAGE_BYTES {
        return Err(PasteError::TooLarge {
            size: final_bytes.len(),
        });
    }

    Ok(build_staged_image(
        format!("paste-{seq}.{ext}"),
        mime,
        final_bytes,
    ))
}

/// 从 `gpui_kit::ClipboardItem` 中提取可暂存的外部路径列表或图片载荷。
#[cfg(all(test, feature = "test-support"))]
pub(crate) fn extract_clipboard_attachments(
    item: &ClipboardItem,
    start_seq: usize,
) -> ClipboardExtract {
    let mut paths = Vec::new();
    let mut images = Vec::new();
    for entry in item.entries() {
        match entry {
            ClipboardEntry::ExternalPaths(ext) => paths.extend(ext.paths().iter().cloned()),
            ClipboardEntry::Image(img) => {
                let seq = start_seq + images.len();
                images.push(encoded_image_to_staged(img.bytes.clone(), img.format, seq));
            }
            ClipboardEntry::String(_) => {}
        }
    }
    if !paths.is_empty() {
        return ClipboardExtract::Paths(paths);
    }
    if !images.is_empty() {
        return ClipboardExtract::Images(images);
    }
    ClipboardExtract::None
}

impl ComposerView {
    /// 处理剪贴板中的图片与外部文件；仅在成功拦截图片/文件或报错时返回 `true` 阻止文本粘贴。
    pub(crate) fn handle_clipboard_paste(
        &mut self,
        item: Option<&ClipboardItem>,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut raw_images: Vec<(Vec<u8>, ImageFormat)> = Vec::new();
        if let Some(clip) = item {
            let mut paths = Vec::new();
            for entry in clip.entries() {
                match entry {
                    ClipboardEntry::ExternalPaths(ext) => paths.extend(ext.paths().iter().cloned()),
                    ClipboardEntry::Image(img) => {
                        raw_images.push((img.bytes.clone(), img.format));
                    }
                    ClipboardEntry::String(_) => {}
                }
            }
            if !paths.is_empty() {
                self.stage_paths(paths, false, cx);
                return true;
            }
        }

        if raw_images.is_empty() {
            let text_hint = item.and_then(|c| c.text());
            if let Some(native) = read_macos_clipboard_image_fallback(text_hint.as_deref()) {
                raw_images.push((native.bytes, native.format));
            }
        }
        if raw_images.is_empty() {
            return false;
        }
        // 将剪贴板位图转 PNG / 缩略图缩放 / Base64 编码卸载至后台执行器，避免粘贴大图阻塞 UI 线程。
        let start_seq = self.next_paste_seq;
        self.next_paste_seq = self.next_paste_seq.saturating_add(raw_images.len());
        cx.spawn(async move |weak, cx| {
            let results = cx
                .background_executor()
                .spawn(async move {
                    raw_images
                        .into_iter()
                        .enumerate()
                        .map(|(offset, (bytes, fmt))| {
                            encoded_image_to_staged(bytes, fmt, start_seq + offset)
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                let _ = this.apply_pasted_image_results(results, cx);
            });
        })
        .detach();
        true
    }

    /// 响应 macOS 编辑菜单（`Edit -> Paste`）动作：图片/文件走附件暂存，纯文本转交 `Textarea`。
    pub(crate) fn handle_os_paste_action(
        &mut self,
        _: &crate::os::actions::Paste,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let clip = cx.read_from_clipboard();
        if self.handle_clipboard_paste(clip.as_ref(), cx) {
            return;
        }
        if self.textarea.read(cx).focus_handle(cx).is_focused(window) {
            window.dispatch_action(Box::new(gpui_kit::component::input::Paste), cx);
        }
    }

    fn apply_pasted_image_results(
        &mut self,
        results: Vec<Result<StagedAttachment, PasteError>>,
        cx: &mut Context<Self>,
    ) -> bool {
        if results.is_empty() {
            return false;
        }
        let mut first_err = None;
        let mut added = false;
        for res in results {
            match res {
                Ok(att) => {
                    self.attachments.push(att);
                    added = true;
                }
                Err(err) => {
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
            }
        }
        if let Some(err) = first_err {
            let msg = err.into_toast_message(cx);
            if let Some(store_h) = cx.try_global::<AgentStoreHandle>().cloned() {
                store_h.0.update(cx, |store, cx| {
                    store.push_toast(ToastKind::Error, msg, cx);
                });
            }
        }
        if added {
            cx.notify();
        }
        true
    }
}

fn transcode_to_png(bytes: &[u8], hint: Option<CrateImageFormat>) -> Result<Vec<u8>, String> {
    let img = hint
        .and_then(|fmt| image::load_from_memory_with_format(bytes, fmt).ok())
        .or_else(|| image::load_from_memory(bytes).ok())
        .ok_or_else(|| "无法解码剪贴板位图格式".to_string())?;
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, CrateImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

fn gpui_to_crate_format(fmt: ImageFormat) -> Option<CrateImageFormat> {
    match fmt {
        ImageFormat::Png => Some(CrateImageFormat::Png),
        ImageFormat::Jpeg => Some(CrateImageFormat::Jpeg),
        ImageFormat::Webp => Some(CrateImageFormat::WebP),
        ImageFormat::Gif => Some(CrateImageFormat::Gif),
        ImageFormat::Tiff => Some(CrateImageFormat::Tiff),
        ImageFormat::Bmp => Some(CrateImageFormat::Bmp),
        ImageFormat::Ico => Some(CrateImageFormat::Ico),
        ImageFormat::Pnm => Some(CrateImageFormat::Pnm),
        ImageFormat::Svg => None,
    }
}

fn mime_to_crate_format(mime: &str) -> Option<CrateImageFormat> {
    match mime {
        "image/png" => Some(CrateImageFormat::Png),
        "image/jpeg" | "image/jpg" => Some(CrateImageFormat::Jpeg),
        "image/webp" => Some(CrateImageFormat::WebP),
        "image/gif" => Some(CrateImageFormat::Gif),
        "image/bmp" => Some(CrateImageFormat::Bmp),
        "image/tiff" | "image/tif" => Some(CrateImageFormat::Tiff),
        _ => None,
    }
}
