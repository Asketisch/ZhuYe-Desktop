//! 3D 硅晶核心体块沙盘独立实体视图（隔离 120Hz 阻尼弹簧、视差与拖拽轨道旋转）。
//!
//! 当悬停/旋转静止时，`gpui_kit::base::spring` 自动停帧归零功耗（0 FPS），
//! 仅在相机或晶柱抬升发生变化时重绘当前子实体，不触发外层 `InspectorView` 重排。

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::base::spring;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    Bounds, Context, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, ParentElement as _, Pixels, Point, Render, StatefulInteractiveElement as _,
    Styled, WeakEntity, Window, canvas, div, prelude::FluentBuilder as _, px,
};

use super::inspector::InspectorView;
use super::inspector_ctx_data::{CtxCountState, CtxWindowData};
use super::inspector_ctx_die_data::{
    CtxDieGranularity, DieSceneModel, MAX_DIE_MONOLITHS, build_die_scene,
};
use super::inspector_ctx_die_hud::{
    render_die_toolbar, render_hud_tooltip, render_stage_badge, render_stage_hint,
};
use super::inspector_ctx_die_math::point_in_quad;
use super::inspector_ctx_die_paint::{DieHitRegion, DiePaintFrame, paint_die_scene};
use super::inspector_ctx_map::{CtxFilter, CtxHover};
use crate::theme::tokens::RADIUS_MD;
use crate::ui::primitives::theme;

const DEFAULT_YAW: f32 = 0.76;
const DEFAULT_PITCH: f32 = 0.56;
pub(super) const EXPLODE_STEPS: [f32; 3] = [0.28, 0.72, 0.0];
const LIFT_IDS: [&str; MAX_DIE_MONOLITHS] = [
    "ctx-die-lift-0",
    "ctx-die-lift-1",
    "ctx-die-lift-2",
    "ctx-die-lift-3",
    "ctx-die-lift-4",
    "ctx-die-lift-5",
    "ctx-die-lift-6",
    "ctx-die-lift-7",
    "ctx-die-lift-8",
];

/// 独立的 3D 硅晶核心体块沙盘渲染实体。
pub struct SiliconDieView {
    inspector: WeakEntity<InspectorView>,
    last_data: Option<CtxWindowData>,
    scene: DieSceneModel,
    granularity: CtxDieGranularity,
    active_filter: CtxFilter,
    external_hover: Option<CtxHover>,
    local_hover: Option<usize>,
    hover_pos: Option<[f32; 2]>,
    pointer_px: f32,
    pointer_py: f32,
    parallax_enabled: bool,
    yaw_offset: f32,
    pitch_offset: f32,
    explode_step_idx: usize,
    dragging: bool,
    drag_start: Point<Pixels>,
    drag_start_yaw: f32,
    drag_start_pitch: f32,
    drag_moved: bool,
    stage_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    hit_regions: Rc<RefCell<Vec<DieHitRegion>>>,
    count_state: CtxCountState,
}

impl SiliconDieView {
    pub fn new(inspector: WeakEntity<InspectorView>) -> Self {
        Self {
            inspector,
            last_data: None,
            scene: DieSceneModel::default(),
            granularity: CtxDieGranularity::Items,
            active_filter: CtxFilter::All,
            external_hover: None,
            local_hover: None,
            hover_pos: None,
            pointer_px: 0.0,
            pointer_py: 0.0,
            parallax_enabled: true,
            yaw_offset: 0.0,
            pitch_offset: 0.0,
            explode_step_idx: 0,
            dragging: false,
            drag_start: Point::default(),
            drag_start_yaw: 0.0,
            drag_start_pitch: 0.0,
            drag_moved: false,
            stage_bounds: Rc::new(Cell::new(None)),
            hit_regions: Rc::new(RefCell::new(Vec::with_capacity(MAX_DIE_MONOLITHS))),
            count_state: CtxCountState::Estimated,
        }
    }

    /// 当 `AgentStore` / `ShellUi` 数据变更时按需同步三维晶柱场景。
    pub fn set_data(&mut self, data: Option<&CtxWindowData>, cx: &mut Context<Self>) {
        let Some(data) = data else {
            if self.last_data.is_some() {
                self.last_data = None;
                self.scene = DieSceneModel::default();
                self.local_hover = None;
                cx.notify();
            }
            return;
        };
        if self.last_data.as_ref() == Some(data) {
            return;
        }
        self.count_state = data.count_state;
        self.scene = build_die_scene(data, self.granularity);
        if self
            .local_hover
            .is_some_and(|i| i >= self.scene.monoliths.len())
        {
            self.local_hover = None;
        }
        self.last_data = Some(data.clone());
        cx.notify();
    }

    /// 同步外部图例/列表的悬停与类目筛选状态（未变更时直接跳过重绘）。
    pub fn set_external_state(
        &mut self,
        filter: CtxFilter,
        hover: Option<CtxHover>,
        cx: &mut Context<Self>,
    ) {
        if self.active_filter == filter && self.external_hover == hover {
            return;
        }
        self.active_filter = filter;
        self.external_hover = hover;
        cx.notify();
    }

    pub(super) fn set_granularity(&mut self, gran: CtxDieGranularity, cx: &mut Context<Self>) {
        if self.granularity == gran {
            return;
        }
        self.granularity = gran;
        self.local_hover = None;
        self.hover_pos = None;
        if let Some(data) = self.last_data.as_ref() {
            self.scene = build_die_scene(data, gran);
        }
        cx.notify();
    }

    pub(super) fn cycle_explode(&mut self, cx: &mut Context<Self>) {
        self.explode_step_idx = (self.explode_step_idx + 1) % EXPLODE_STEPS.len();
        cx.notify();
    }

    pub(super) fn toggle_parallax(&mut self, cx: &mut Context<Self>) {
        self.parallax_enabled = !self.parallax_enabled;
        if !self.parallax_enabled {
            self.pointer_px = 0.0;
            self.pointer_py = 0.0;
        }
        cx.notify();
    }

    pub(super) fn reset_camera(&mut self, cx: &mut Context<Self>) {
        self.yaw_offset = 0.0;
        self.pitch_offset = 0.0;
        self.explode_step_idx = 0;
        self.parallax_enabled = true;
        self.pointer_px = 0.0;
        self.pointer_py = 0.0;
        cx.notify();
    }

    fn handle_mouse_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(b) = self.stage_bounds.get() else {
            return;
        };
        let bw = b.size.width.as_f32().max(1.0);
        let bh = b.size.height.as_f32().max(1.0);
        let mx = ev.position.x.as_f32();
        let my = ev.position.y.as_f32();

        if self.dragging {
            let dx = mx - self.drag_start.x.as_f32();
            let dy = my - self.drag_start.y.as_f32();
            if dx.hypot(dy) > 4.0 {
                self.drag_moved = true;
            }
            self.yaw_offset = (self.drag_start_yaw + dx * 0.008).clamp(-1.05, 1.05);
            self.pitch_offset = (self.drag_start_pitch + dy * 0.006).clamp(-0.32, 0.48);
            self.local_hover = None;
            self.hover_pos = None;
            cx.notify();
            return;
        }

        let target_px = if self.parallax_enabled {
            ((((mx - b.origin.x.as_f32()) / bw) - 0.5) * 2.0).clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let target_py = if self.parallax_enabled {
            ((((my - b.origin.y.as_f32()) / bh) - 0.5) * 2.0).clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let parallax_moved = (target_px - self.pointer_px).abs() > 0.015
            || (target_py - self.pointer_py).abs() > 0.015;
        if parallax_moved {
            self.pointer_px = target_px;
            self.pointer_py = target_py;
        }

        let hit = {
            let regions = self.hit_regions.borrow();
            let mut best: Option<(usize, f32)> = None;
            for reg in regions.iter() {
                if reg.polys.iter().any(|poly| point_in_quad(mx, my, poly))
                    && best.is_none_or(|(_, prev_d)| reg.depth > prev_d)
                {
                    best = Some((reg.index, reg.depth));
                }
            }
            best.map(|(i, _)| i)
        };

        let hover_changed = hit != self.local_hover;
        self.local_hover = hit;
        self.hover_pos = hit.map(|_| [mx - b.origin.x.as_f32(), my - b.origin.y.as_f32()]);

        if hover_changed || parallax_moved {
            cx.notify();
        }
    }

    fn handle_mouse_up(&mut self, cx: &mut Context<Self>) {
        let was_drag = self.drag_moved;
        self.dragging = false;
        self.drag_moved = false;
        if was_drag {
            cx.notify();
            return;
        }
        if let Some(idx) = self.local_hover
            && let Some(m) = self.scene.monoliths.get(idx)
        {
            let kind = m.kind;
            self.active_filter = if self.active_filter == CtxFilter::Part(kind) {
                CtxFilter::All
            } else {
                CtxFilter::Part(kind)
            };
            let next = self.active_filter;
            let _ = self.inspector.update(cx, |insp, cx| {
                insp.ctx_ui.filter = next;
                insp.ctx_ui.show_all = false;
                cx.notify();
            });
            cx.notify();
        }
    }
}

impl Render for SiliconDieView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let pal = t.ctx_palette();
        let spring_policy = cx.theme().motion_tokens().spring_control;

        let smooth_px = spring("ctx-die-px", self.pointer_px, spring_policy, window, cx);
        let smooth_py = spring("ctx-die-py", self.pointer_py, spring_policy, window, cx);
        let smooth_yaw = spring("ctx-die-yaw", self.yaw_offset, spring_policy, window, cx);
        let smooth_pitch = spring(
            "ctx-die-pitch",
            self.pitch_offset,
            spring_policy,
            window,
            cx,
        );
        let smooth_explode = spring(
            "ctx-die-explode",
            EXPLODE_STEPS[self.explode_step_idx],
            spring_policy,
            window,
            cx,
        );

        let ext_cat = match &self.external_hover {
            Some(CtxHover::Part(k)) => Some(*k),
            _ => None,
        };
        let filter_cat = match self.active_filter {
            CtxFilter::Part(k) => Some(k),
            CtxFilter::All => None,
        };

        let mut lifts = [0.0f32; MAX_DIE_MONOLITHS];
        for (idx, m) in self.scene.monoliths.iter().enumerate() {
            let direct =
                self.local_hover == Some(idx) || m.matches_hover(self.external_hover.as_ref());
            let cat_on = ext_cat == Some(m.kind) || filter_cat == Some(m.kind);
            let target = if direct {
                1.0
            } else if cat_on && filter_cat.is_some() {
                0.35
            } else {
                0.0
            };
            lifts[idx] = spring(LIFT_IDS[idx], target, spring_policy, window, cx);
        }

        let yaw = DEFAULT_YAW + smooth_yaw + smooth_px * 0.16;
        let pitch = (DEFAULT_PITCH + smooth_pitch + smooth_py * 0.10).clamp(0.22, 1.08);
        let cam_modified = self.yaw_offset.abs() > 0.01
            || self.pitch_offset.abs() > 0.01
            || self.explode_step_idx != 0
            || !self.parallax_enabled;

        let width_hint = self
            .stage_bounds
            .get()
            .map_or(380.0, |b| b.size.width.as_f32());
        let stage_h = if width_hint <= 420.0 { 256.0 } else { 284.0 };
        let hud_info = self
            .local_hover
            .and_then(|i| self.scene.monoliths.get(i))
            .map(|m| {
                render_hud_tooltip(
                    m,
                    &self.scene,
                    self.hover_pos,
                    width_hint,
                    stage_h,
                    &pal,
                    cx,
                )
            });

        let scene_snap = self.scene.clone();
        let ext_hover_snap = self.external_hover.clone();
        let local_hover = self.local_hover;
        let active_filter = self.active_filter;
        let theme_snap = t.clone();
        let pal_snap = pal.clone();
        let bounds_cell = self.stage_bounds.clone();
        let hits_paint = self.hit_regions.clone();

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(render_die_toolbar(
                self.granularity,
                self.explode_step_idx,
                self.parallax_enabled,
                cam_modified,
                &t,
                cx,
            ))
            .child(
                div()
                    .id("ctx-die-box")
                    .debug_selector(|| "ctx-die-box".into())
                    .relative()
                    .w_full()
                    .h(px(stage_h))
                    .rounded(px(RADIUS_MD))
                    .overflow_hidden()
                    .border_1()
                    .border_color(pal.die_stage_border)
                    .cursor_pointer()
                    .child(
                        canvas(
                            move |b, _, _| bounds_cell.set(Some(b)),
                            move |b, (), window, cx| {
                                let frame = DiePaintFrame {
                                    scene: &scene_snap,
                                    yaw,
                                    pitch,
                                    explode: smooth_explode,
                                    lifts: &lifts,
                                    local_hover,
                                    external_hover: ext_hover_snap.as_ref(),
                                    filter: active_filter,
                                    theme: &theme_snap,
                                    pal: &pal_snap,
                                };
                                let mut hits = hits_paint.borrow_mut();
                                paint_die_scene(b, &frame, &mut hits, window, cx);
                            },
                        )
                        .size_full(),
                    )
                    .child(render_stage_badge(
                        &self.scene,
                        self.count_state,
                        &t,
                        &pal,
                        cx,
                    ))
                    .when(hud_info.is_none(), |this| {
                        this.child(render_stage_hint(&t, cx))
                    })
                    .when_some(hud_info, |this, tip| this.child(tip))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                            if ev.click_count >= 2 {
                                this.dragging = false;
                                this.drag_moved = false;
                                this.reset_camera(cx);
                                return;
                            }
                            this.dragging = true;
                            this.drag_moved = false;
                            this.drag_start = ev.position;
                            this.drag_start_yaw = this.yaw_offset;
                            this.drag_start_pitch = this.pitch_offset;
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                        this.handle_mouse_move(ev, cx);
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| this.handle_mouse_up(cx)),
                    )
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        if !*hovered {
                            this.dragging = false;
                            this.drag_moved = false;
                            this.pointer_px = 0.0;
                            this.pointer_py = 0.0;
                            this.local_hover = None;
                            this.hover_pos = None;
                            cx.notify();
                        }
                    })),
            )
    }
}
