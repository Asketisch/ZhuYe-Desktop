//! 「烛夜 · 焰羽生花」GPU 像素徽记视图（40FPS 离屏合成 + 火星粒子系统）。
//!
//! 复刻 `src/features/conversation/home/ZhuyeEmblem.tsx` 的全部视觉层：
//! - 8 组离屏矢量缓存按枢轴做正弦微旋 / 平移 / 缩放；
//! - 焰心内 3 条流焰弧 + 炽白烛心火舌；
//! - 6 颗闪烁十字星光 + 沿金弧巡游高光 + 44 颗三色温带尾迹火星 + 9 缕花芯热尘。
//!
//! 当处于 `reduced_motion` 或视图失去焦点 / 主动暂停时自动冻结到静态首帧（0 GPU 消耗）。

pub mod artwork;
mod artwork_lower;
mod artwork_upper;
mod compositor;
mod particles;

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{
    Context, IntoElement, ObjectFit, ParentElement as _, Pixels, Render, RenderImage, Styled,
    StyledImage, Task, Window, div, img, prelude::FluentBuilder as _,
};

pub use compositor::render_emblem_pixmap_at;
pub use particles::deterministic_rnd;

/// 最高帧率 40FPS（25ms 周期，降低桌面待机功耗）。
const FRAME_INTERVAL: Duration = Duration::from_millis(25);

/// 烛夜 Home 页「焰羽生花」GPU 徽记实体。
pub struct ZhuyeEmblemView {
    size: Pixels,
    reduced_motion: bool,
    paused: bool,
    started_at: Instant,
    current_frame: Option<Arc<RenderImage>>,
    _ticker: Option<Task<()>>,
}

impl ZhuyeEmblemView {
    /// 构建徽记组件；`reduced_motion = true` 时仅合成静态首帧 `t = 0.0`。
    pub fn new(size: Pixels, reduced_motion: bool, cx: &mut Context<Self>) -> Self {
        let initial =
            reduced_motion.then(|| super::pixmap_to_render_image(&render_emblem_pixmap_at(0.0)));
        let mut this = Self {
            size,
            reduced_motion,
            paused: false,
            started_at: Instant::now(),
            current_frame: initial,
            _ticker: None,
        };
        if !reduced_motion {
            this.start_ticker(cx);
        }
        this
    }

    /// 切换暂停状态（切走页面 / 窗口失焦时降为 0FPS 零功耗）。
    pub fn set_paused(&mut self, paused: bool, cx: &mut Context<Self>) {
        if self.paused == paused {
            return;
        }
        self.paused = paused;
        if paused || self.reduced_motion {
            self._ticker = None;
        } else {
            self.start_ticker(cx);
        }
    }

    /// 动态调整渲染尺寸（默认 160px..320px）。
    pub fn set_size(&mut self, size: Pixels, cx: &mut Context<Self>) {
        if (self.size.as_f32() - size.as_f32()).abs() > f32::EPSILON {
            self.size = size;
            cx.notify();
        }
    }

    /// 返回当前徽记像素边长。
    pub fn size_px(&self) -> f32 {
        self.size.as_f32()
    }

    fn start_ticker(&mut self, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        let started_at = self.started_at;
        self._ticker = Some(cx.spawn(async move |_, cx| {
            let mut first_frame = true;
            loop {
                if !first_frame {
                    cx.background_executor().timer(FRAME_INTERVAL).await;
                }
                first_frame = false;
                let should_render = cx.update(|cx| {
                    weak.upgrade().is_some_and(|entity| {
                        let view = entity.read(cx);
                        !view.paused && !view.reduced_motion
                    })
                });
                if !should_render {
                    break;
                }
                let next = cx
                    .background_executor()
                    .spawn(async move {
                        let elapsed = started_at.elapsed().as_secs_f32();
                        let pixmap = render_emblem_pixmap_at(elapsed);
                        super::pixmap_to_render_image(&pixmap)
                    })
                    .await;
                let keep_going = cx.update(|cx| {
                    weak.upgrade().is_some_and(|entity| {
                        entity.update(cx, |view, cx| {
                            if view.paused || view.reduced_motion {
                                return false;
                            }
                            if let Some(old) = view.current_frame.replace(next) {
                                cx.drop_image(old, None);
                            }
                            cx.notify();
                            true
                        })
                    })
                });
                if !keep_going {
                    break;
                }
            }
        }));
    }
}

impl Render for ZhuyeEmblemView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(self.size)
            .h(self.size)
            .flex()
            .items_center()
            .justify_center()
            .when_some(self.current_frame.clone(), |el, frame| {
                el.child(
                    img(frame)
                        .w(self.size)
                        .h(self.size)
                        .object_fit(ObjectFit::Contain),
                )
            })
    }
}
