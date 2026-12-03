//! 「烛夜 · 焰羽生花」像素徽记静态矢量造型（1:1 映射 `emblemArtwork.ts`）。
//!
//! 8 个语义分组（0:金环 1:尾羽 2:火身 3:冠首 4:花托后瓣 5:花蕊火芯 6:前花瓣 7:金萼）
//! 分别构建 SVG 并将结果惰性光栅化为离屏 `tiny_skia::Pixmap`，全进程仅解析一次。

use std::fmt::Write as _;
use std::sync::{Arc, OnceLock};

use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{self, fontdb};

use super::artwork_lower::LOWER_SHAPES;
use super::artwork_upper::UPPER_SHAPES;

/// 设计稿世界坐标系边长。
pub const WORLD: f32 = 1024.0;
/// 水平居中偏移量。
pub const DX: f32 = -256.0;
/// 垂直偏移量。
pub const DY: f32 = 0.0;
/// 离屏矢量渲染与合成基准分辨率。
pub const EMBLEM_RES: u32 = 320;
/// 徽记语义分组总数。
pub const GROUP_COUNT: usize = 8;

/// 单条 SVG 矢量渐变图形描述。
#[derive(Debug, Clone, Copy)]
pub struct EmblemShapeSpec {
    pub group: usize,
    pub path: &'static str,
    pub stops: &'static [(f32, &'static str)],
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
}

macro_rules! grad {
    ($group:expr, $path:expr, $x1:expr, $y1:expr, $x2:expr, $y2:expr, [$(($o:expr, $c:expr)),+ $(,)?]) => {
        $crate::widgets::emblem::artwork::EmblemShapeSpec {
            group: $group,
            path: $path,
            stops: &[$(($o, $c)),+],
            x1: $x1 as f32,
            y1: $y1 as f32,
            x2: $x2 as f32,
            y2: $y2 as f32,
        }
    };
}

macro_rules! flat {
    ($group:expr, $path:expr, $c:expr) => {
        $crate::widgets::emblem::artwork::EmblemShapeSpec {
            group: $group,
            path: $path,
            stops: &[(0.0, $c), (1.0, $c)],
            x1: 600.0,
            y1: 0.0,
            x2: 900.0,
            y2: 900.0,
        }
    };
}

pub(super) use {flat, grad};

const TOTAL_SHAPES: usize = UPPER_SHAPES.len() + LOWER_SHAPES.len();

const fn concat_shapes() -> [EmblemShapeSpec; TOTAL_SHAPES] {
    let mut out = [UPPER_SHAPES[0]; TOTAL_SHAPES];
    let mut i = 0;
    while i < UPPER_SHAPES.len() {
        out[i] = UPPER_SHAPES[i];
        i += 1;
    }
    let mut j = 0;
    while j < LOWER_SHAPES.len() {
        out[UPPER_SHAPES.len() + j] = LOWER_SHAPES[j];
        j += 1;
    }
    out
}

const EMBLEM_SHAPES_BUF: [EmblemShapeSpec; TOTAL_SHAPES] = concat_shapes();

/// 全部 8 组矢量造型静态表（与设计与前端 `emblemArtwork.ts` 保持精确一致）。
pub const EMBLEM_SHAPES: &[EmblemShapeSpec] = &EMBLEM_SHAPES_BUF;

/// 为指定语义分组构造独立 `VIEWBOX` SVG 文本（内含线性渐变与平移变换）。
pub fn build_group_svg(group: usize) -> String {
    let mut svg = String::with_capacity(4096);
    let _ = write!(
        svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {w}\" width=\"{w}\" height=\"{w}\"><defs>",
        w = WORLD
    );
    for (idx, sh) in EMBLEM_SHAPES.iter().enumerate() {
        if sh.group != group {
            continue;
        }
        let _ = write!(
            svg,
            "<linearGradient id=\"g{idx}\" gradientUnits=\"userSpaceOnUse\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\">",
            sh.x1, sh.y1, sh.x2, sh.y2
        );
        for &(offset, color) in sh.stops {
            let _ = write!(svg, "<stop offset=\"{offset}\" stop-color=\"{color}\"/>");
        }
        svg.push_str("</linearGradient>");
    }
    let _ = write!(svg, "</defs><g transform=\"translate({DX} {DY})\">");
    for (idx, sh) in EMBLEM_SHAPES.iter().enumerate() {
        if sh.group != group {
            continue;
        }
        let _ = write!(svg, "<path d=\"{}\" fill=\"url(#g{idx})\"/>", sh.path);
    }
    svg.push_str("</g></svg>");
    svg
}

/// 进程级惰性缓存的 8 组离屏 `Pixmap`（空字体库即可，因不含任何 `<text>` 节点）。
pub fn cached_group_pixmaps() -> &'static Vec<Pixmap> {
    static LAYERS: OnceLock<Vec<Pixmap>> = OnceLock::new();
    LAYERS.get_or_init(|| {
        let opts = usvg::Options {
            fontdb: Arc::new(fontdb::Database::new()),
            ..Default::default()
        };
        let scale = EMBLEM_RES as f32 / WORLD;
        let mut layers = Vec::with_capacity(GROUP_COUNT);
        for g in 0..GROUP_COUNT {
            let svg = build_group_svg(g);
            let mut pix = Pixmap::new(EMBLEM_RES, EMBLEM_RES)
                .unwrap_or_else(|| Pixmap::new(1, 1).expect("minimal pixmap"));
            if let Ok(tree) = usvg::Tree::from_str(&svg, &opts) {
                resvg::render(
                    &tree,
                    Transform::from_scale(scale, scale),
                    &mut pix.as_mut(),
                );
            }
            layers.push(pix);
        }
        layers
    })
}
