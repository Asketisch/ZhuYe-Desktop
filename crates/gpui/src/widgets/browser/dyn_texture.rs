//! 非零拷贝回退帧（SHM `RawBgra` / Chrome CDP JPEG）的独立 Metal `DynamicTexture` 缓存槽。
//!
//! 将每帧变化的浏览器像素放入独立 `MTLTexture` 原位 blit 更新，彻底避免 GPUI 共享
//! `SpriteAtlas` 每帧分配/驱逐导致图标与字体图集抖动；在无 GPU 后端的无头测试窗口
//! 自动返回 `None`，由调用方优雅回退至 `img(...)`。

use gpui_kit::{
    AnyElement, Bounds, DevicePixels, DynamicTexture, IntoElement as _, Pixels, RenderImage,
    Styled as _, Window, canvas, point, px, size,
};

use super::input::FrameRect;

/// 单个浏览器视口的独立可变纹理复用槽（随像素尺寸或帧序号按需重建/原位更新）。
#[derive(Default)]
pub(super) struct DynamicFrameSlot {
    tex: Option<(DynamicTexture, u32, u32, u64)>,
}

impl DynamicFrameSlot {
    /// 释放当前占用的 GPU 动态纹理资源。
    pub(super) fn clear(&mut self) {
        if let Some((tex, _, _, _)) = self.tex.take() {
            tex.remove();
        }
    }

    /// 同步最新解码后的 BGRA `RenderImage` 到 GPU 动态纹理；无动态纹理后端时返回 `None`。
    pub(super) fn sync_image(
        &mut self,
        window: &mut Window,
        seq: u64,
        width: u32,
        height: u32,
        image: &RenderImage,
    ) -> Option<DynamicTexture> {
        if width == 0 || height == 0 {
            self.clear();
            return None;
        }
        let expected_len = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        let bytes = image.as_bytes(0)?;
        if bytes.len() != expected_len {
            self.clear();
            return None;
        }
        let bpr = width.checked_mul(4)?;

        if let Some((tex, tw, th, tseq)) = self.tex
            && tw == width
            && th == height
        {
            if tseq != seq {
                let bounds = Bounds {
                    origin: point(DevicePixels(0), DevicePixels(0)),
                    size: size(DevicePixels(width as i32), DevicePixels(height as i32)),
                };
                if window
                    .update_dynamic_texture(tex, bounds, bytes, bpr)
                    .is_ok()
                {
                    self.tex = Some((tex, width, height, seq));
                }
            }
            return Some(tex);
        }

        self.clear();
        let tex = window
            .create_dynamic_texture(
                size(DevicePixels(width as i32), DevicePixels(height as i32)),
                bytes,
                bpr,
            )
            .ok()?;
        self.tex = Some((tex, width, height, seq));
        Some(tex)
    }
}

impl Drop for DynamicFrameSlot {
    fn drop(&mut self) {
        self.clear();
    }
}

/// 将已同步的 `DynamicTexture` 按 `ObjectFit::Contain` 几何比例直接绘制到场景。
pub(super) fn render_dynamic_frame_element(
    tex: DynamicTexture,
    img_w: u32,
    img_h: u32,
) -> AnyElement {
    canvas(
        move |bounds, _, _| FrameRect::aspect_contain(bounds, img_w, img_h),
        move |_, rect, window, _| {
            let bounds: Bounds<Pixels> = Bounds {
                origin: point(px(rect.left as f32), px(rect.top as f32)),
                size: size(px(rect.width as f32), px(rect.height as f32)),
            };
            let _ = window.paint_dynamic_texture(bounds, tex);
        },
    )
    .size_full()
    .into_any_element()
}
