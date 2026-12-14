//! 纯 Rust GPUI 高性能原生控件家族。
//!
//! 包含：
//! - [`markdown`]：`MessageMarkdown`（`pulldown-cmark` 流式分块缓存 + `gpui-kit::TextView` + Mermaid/LaTeX/Lightbox）
//! - [`terminal`]：`TerminalView`（`portable-pty` + `alacritty_terminal::Term` + GPU 自定义 `Element`）
//! - [`browser`]：`BrowserCanvasView`（零 Base64 直 decode JPEG -> BGRA `RenderImage` + 归一化输入转发）
//! - [`code_diff`]：`CodeViewerView` & `DiffViewerView`（Tree-sitter 只读代码 + Unified/Split Diff + 逆向 Hunk）
//! - [`emblem`]：`ZhuyeEmblemView`（焰羽生花 8 分组矢量离屏合成 + 40FPS 火星粒子系统）

pub mod browser;
pub mod code_diff;
pub mod emblem;
pub mod markdown;
pub mod terminal;

#[cfg(test)]
mod tests;

use std::sync::{Arc, OnceLock};

use anyhow::{Context, Result, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use gpui_kit::RenderImage;
use image::{Frame, ImageFormat, RgbaImage};
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{self, fontdb};
use smallvec::SmallVec;

/// 全局共享字体库（仅扫描一次系统字体，避免 SVG 文本重排重复探测）。
pub fn shared_fontdb() -> &'static Arc<fontdb::Database> {
    static FONT_DB: OnceLock<Arc<fontdb::Database>> = OnceLock::new();
    FONT_DB.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        Arc::new(db)
    })
}

const MAX_SVG_RASTER_DIM: f32 = 4096.0;
const MAX_DECODE_IMAGE_BYTES: usize = 32 * 1024 * 1024;

/// 使用共享 `fontdb` 将完整 SVG 文档按 `scale` 倍率光栅化为 `tiny_skia::Pixmap`（单边限制 4096px 防 OOM DoS）。
pub fn rasterize_svg_pixmap(svg_xml: &str, scale: f32) -> Result<Pixmap> {
    let opts = usvg::Options {
        fontdb: Arc::clone(shared_fontdb()),
        ..Default::default()
    };
    let tree = usvg::Tree::from_str(svg_xml, &opts).context("解析 SVG 文档失败")?;
    let size = tree.size();
    let base_scale = if scale.is_finite() && scale > 0.1 {
        scale.min(16.0)
    } else {
        1.0
    };
    let raw_w = size.width().max(1.0);
    let raw_h = size.height().max(1.0);
    // 将缩放后输出限制在 4096x4096 像素以内，防止恶意 SVG viewBox 触发超大 Pixmap 分配。
    let safe_scale = base_scale
        .min(MAX_SVG_RASTER_DIM / raw_w)
        .min(MAX_SVG_RASTER_DIM / raw_h);
    let width = ((raw_w * safe_scale).ceil() as u32).clamp(1, MAX_SVG_RASTER_DIM as u32);
    let height = ((raw_h * safe_scale).ceil() as u32).clamp(1, MAX_SVG_RASTER_DIM as u32);
    let mut pixmap = Pixmap::new(width, height).context("分配 SVG 离屏像素缓冲失败")?;
    resvg::render(
        &tree,
        Transform::from_scale(safe_scale, safe_scale),
        &mut pixmap.as_mut(),
    );
    Ok(pixmap)
}

/// 将 `tiny_skia::Pixmap` 转为 GPUI `RenderImage`（去预乘并转为 BGRA 字节序）。
pub fn pixmap_to_render_image(pixmap: &Pixmap) -> Arc<RenderImage> {
    let width = pixmap.width();
    let height = pixmap.height();
    let rgba = pixmap.clone().take_demultiplied();
    let mut buf = RgbaImage::from_raw(width, height, rgba)
        .unwrap_or_else(|| RgbaImage::new(width.max(1), height.max(1)));
    for pixel in buf.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Arc::new(RenderImage::new(SmallVec::from_elem(Frame::new(buf), 1)))
}

/// 直接把 SVG 文本光栅化为 GPUI GPU 纹理，并返回逻辑/物理像素尺寸。
pub fn rasterize_svg_to_render_image(
    svg_xml: &str,
    scale: f32,
) -> Result<(Arc<RenderImage>, u32, u32)> {
    let pixmap = rasterize_svg_pixmap(svg_xml, scale)?;
    let w = pixmap.width();
    let h = pixmap.height();
    Ok((pixmap_to_render_image(&pixmap), w, h))
}

/// 将原始 RGBA8 图像就地交换为 BGRA 并封装为 GPUI `RenderImage`。
pub fn rgba_to_render_image(mut rgba: RgbaImage) -> Arc<RenderImage> {
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Arc::new(RenderImage::new(SmallVec::from_elem(Frame::new(rgba), 1)))
}

/// 紧贴裁剪 PNG 字节流的非透明外框（alpha > 16），按原始宽高比缩放到目标像素高度并输出 RGBA8。
pub fn crop_rgba_tight(bytes: &[u8], target_height: u32) -> anyhow::Result<(Vec<u8>, u32, u32)> {
    let img = image::load_from_memory(bytes)?.into_rgba8();
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        anyhow::bail!("empty logo image");
    }
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, 0u32, 0u32);
    for (x, y, px) in img.enumerate_pixels() {
        if px[3] > 16 {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    }
    let cropped = if max_x >= min_x && max_y >= min_y {
        image::imageops::crop_imm(&img, min_x, min_y, max_x - min_x + 1, max_y - min_y + 1)
            .to_image()
    } else {
        img
    };
    let (cw, ch) = cropped.dimensions();
    let th = target_height.max(1);
    let tw = ((cw as f64 / ch.max(1) as f64) * th as f64)
        .round()
        .max(1.0) as u32;
    let resized = image::imageops::resize(&cropped, tw, th, image::imageops::FilterType::Lanczos3);
    Ok((resized.into_raw(), tw, th))
}

/// 全局共享左上角品牌徽记图（紧贴裁剪自 `zhuye-agent/res/clear-logo.png`，36px 高度适应 Retina 展示）。
pub fn brand_logo_image() -> Arc<RenderImage> {
    static LOGO: OnceLock<Arc<RenderImage>> = OnceLock::new();
    Arc::clone(LOGO.get_or_init(|| {
        const BYTES: &[u8] = include_bytes!("../../../../zhuye-agent/res/clear-logo.png");
        if let Ok((raw, w, h)) = crop_rgba_tight(BYTES, 36)
            && let Some(rgba) = RgbaImage::from_raw(w, h, raw)
        {
            return rgba_to_render_image(rgba);
        }
        rgba_to_render_image(RgbaImage::new(1, 1))
    }))
}

/// 解析已编码图片字节流（JPEG / PNG / WebP / GIF）为 BGRA `RenderImage`。
pub fn decode_encoded_image_to_render_image(
    bytes: &[u8],
    format: ImageFormat,
) -> Result<(Arc<RenderImage>, u32, u32)> {
    if bytes.len() > MAX_DECODE_IMAGE_BYTES {
        bail!("图片字节流超出 {MAX_DECODE_IMAGE_BYTES} 字节安全上限");
    }
    let img = image::load_from_memory_with_format(bytes, format)
        .with_context(|| format!("解码 {format:?} 图片失败"))?;
    let rgba = img.into_rgba8();
    let (w, h) = rgba.dimensions();
    if w > 8192 || h > 8192 {
        bail!("解码图片尺寸超出 8192x8192 安全上限: {w}x{h}");
    }
    Ok((rgba_to_render_image(rgba), w, h))
}

/// 解析 `data:image/<mime>;base64,...` URL（或裸 Base64 JPEG）为图片格式与原始字节。
pub fn decode_image_data_url(raw: &str) -> Result<(Vec<u8>, ImageFormat)> {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("data:") {
        let Some((header, payload)) = rest.split_once(',') else {
            bail!("无效的 data URL（缺少逗号分隔符）");
        };
        if !header.contains(";base64") {
            bail!("仅支持 base64 编码的 data:image URL");
        }
        let mime = header.split(';').next().unwrap_or("");
        let format = match mime {
            "image/png" => ImageFormat::Png,
            "image/jpeg" | "image/jpg" => ImageFormat::Jpeg,
            "image/webp" => ImageFormat::WebP,
            "image/gif" => ImageFormat::Gif,
            "image/bmp" => ImageFormat::Bmp,
            other => bail!("不支持的 data URL 图片 MIME 类型: {other}"),
        };
        let bytes = BASE64
            .decode(payload.trim())
            .context("Base64 图片载荷解码失败")?;
        return Ok((bytes, format));
    }
    let bytes = BASE64
        .decode(trimmed)
        .context("裸 Base64 浏览器帧解码失败")?;
    Ok((bytes, ImageFormat::Jpeg))
}
