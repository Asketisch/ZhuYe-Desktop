//! Markdown 光栅化图表与内联图片纹理缓存清理辅助（保持 `mod.rs` ≤ 500 行）。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::{App, RenderImage};

use super::blocks::{MarkdownImageRef, MarkdownSegment};
use crate::widgets::{
    decode_encoded_image_to_render_image, decode_image_data_url, rasterize_svg_to_render_image,
};

#[derive(Clone)]
pub(super) struct CachedDiagram {
    pub(super) image: Arc<RenderImage>,
    pub(super) height: u32,
}

/// 读取或光栅化缓存 Mermaid / LaTeX 图表纹理。
pub(super) fn ensure_diagram_cached(
    cache: &mut HashMap<(u64, bool), Result<CachedDiagram, String>>,
    hash: u64,
    is_dark: bool,
    build_svg: impl FnOnce() -> Result<String, String>,
) -> Result<CachedDiagram, String> {
    if let Some(entry) = cache.get(&(hash, is_dark)) {
        return entry.clone();
    }
    let outcome = build_svg().and_then(|svg| {
        rasterize_svg_to_render_image(&svg, 2.0)
            .map(|(image, _width, height)| CachedDiagram { image, height })
            .map_err(|err| err.to_string())
    });
    cache.insert((hash, is_dark), outcome.clone());
    outcome
}

/// 读取或解码缓存 `data:image/*` 内联图片纹理。
pub(super) fn resolve_image_cached(
    cache: &mut HashMap<String, (Arc<RenderImage>, u32, u32)>,
    uri: &str,
) -> Option<(Arc<RenderImage>, u32, u32)> {
    if let Some(cached) = cache.get(uri) {
        return Some(cached.clone());
    }
    if uri.starts_with("data:image/")
        && let Ok((bytes, fmt)) = decode_image_data_url(uri)
        && let Ok(decoded) = decode_encoded_image_to_render_image(&bytes, fmt)
    {
        cache.insert(uri.to_string(), decoded.clone());
        return Some(decoded);
    }
    None
}

/// 按最新分段与图片引用回收已失效的 GPU 纹理引用（仅在最后一个 `Arc` 时调用 `drop_image`）。
pub(super) fn prune_unused_caches(
    segments: &[MarkdownSegment],
    images: &[MarkdownImageRef],
    diagram_cache: &mut HashMap<(u64, bool), Result<CachedDiagram, String>>,
    image_cache: &mut HashMap<String, (Arc<RenderImage>, u32, u32)>,
    cx: &mut App,
) {
    let live_hashes: HashSet<u64> = segments
        .iter()
        .filter_map(|seg| match seg {
            MarkdownSegment::Mermaid { hash, .. } | MarkdownSegment::DisplayMath { hash, .. } => {
                Some(*hash)
            }
            MarkdownSegment::Prose { .. } => None,
        })
        .collect();
    let mut dropped_diagrams = Vec::new();
    diagram_cache.retain(|(hash, _), val| {
        if live_hashes.contains(hash) {
            true
        } else {
            if let Ok(diag) = val {
                dropped_diagrams.push(Arc::clone(&diag.image));
            }
            false
        }
    });
    drop_unique_images(dropped_diagrams, cx);

    let live_urls: HashSet<&str> = images.iter().map(|i| i.url.as_str()).collect();
    let mut dropped_images = Vec::new();
    image_cache.retain(|url, (img, _, _)| {
        if live_urls.contains(url.as_str()) {
            true
        } else {
            dropped_images.push(Arc::clone(img));
            false
        }
    });
    drop_unique_images(dropped_images, cx);
}

/// 清空全部缓存的图表与内联图片纹理，并释放仅剩当前缓存持有的 GPU 资源。
pub(super) fn clear_all_caches(
    diagram_cache: &mut HashMap<(u64, bool), Result<CachedDiagram, String>>,
    image_cache: &mut HashMap<String, (Arc<RenderImage>, u32, u32)>,
    cx: &mut App,
) {
    let mut dropped = Vec::new();
    for (_, val) in diagram_cache.drain() {
        if let Ok(diag) = val {
            dropped.push(diag.image);
        }
    }
    for (_, (img, _, _)) in image_cache.drain() {
        dropped.push(img);
    }
    drop_unique_images(dropped, cx);
}

fn drop_unique_images(images: Vec<Arc<RenderImage>>, cx: &mut App) {
    for img in images {
        if Arc::strong_count(&img) == 1 {
            cx.drop_image(img, None);
        }
    }
}
