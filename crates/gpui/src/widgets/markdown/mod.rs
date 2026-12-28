//! 烛夜消息 Markdown 原生渲染器（`pulldown-cmark` 流式分块 + `TextView` + Mermaid/LaTeX/Lightbox）。

pub mod blocks;
mod cache;
pub mod diagrams;
mod diagrams_pie;
pub mod latex;
pub mod lightbox;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::{
    ClipboardItem, Context, ElementId, Entity, Hsla, ImageSource, InteractiveElement as _,
    IntoElement, ObjectFit, ParentElement as _, Render, RenderImage, SharedString,
    StatefulInteractiveElement as _, StyleRefinement, Styled, StyledImage, Task, Window, div, img,
    px, rems,
};

use super::{decode_encoded_image_to_render_image, decode_image_data_url};
use crate::theme::{RADIUS_MD, RADIUS_SM, ThemeState};
use crate::ui::primitives::tr;
use blocks::{
    MarkdownImageRef, MarkdownSegment, extract_images, parse_markdown_segments, safe_url,
};
use cache::{CachedDiagram, clear_all_caches, ensure_diagram_cached, prune_unused_caches};
use diagrams::{render_latex_svg, render_mermaid_svg};
pub use lightbox::{ImageLightbox, LightboxImage};

const COPY_BADGE_DURATION: Duration = Duration::from_millis(1500);

/// 消息气泡内嵌 Markdown 原生实体视图。
///
/// 负责：
/// - 缓存已完成 Mermaid / LaTeX / `data:image/*` 光栅化纹理；
/// - 管理每个 Mermaid 图表块的「图表 / 源码」展示切换状态；
/// - 为所有 Tree-sitter 代码围栏挂载右上角「复制」按钮与状态反馈。
pub struct MessageMarkdownView {
    id_prefix: String,
    markdown: String,
    segments: Vec<MarkdownSegment>,
    images: Vec<MarkdownImageRef>,
    streaming: bool,
    diagram_cache: HashMap<(u64, bool), Result<CachedDiagram, String>>,
    image_cache: HashMap<String, (Arc<RenderImage>, u32, u32)>,
    mermaid_show_source: HashSet<u64>,
    copied_blocks: HashMap<String, Instant>,
    lightbox: Option<Entity<ImageLightbox>>,
    _copy_reset_task: Option<Task<()>>,
    cached_style: Option<(bool, u32, Hsla, Hsla, TextViewStyle)>,
}

impl MessageMarkdownView {
    /// 构建消息 Markdown 视图并切分初始内容块。
    pub fn new(
        id_prefix: impl Into<String>,
        markdown: impl Into<String>,
        streaming: bool,
        lightbox: Option<Entity<ImageLightbox>>,
    ) -> Self {
        let raw = markdown.into();
        let segments = parse_markdown_segments(&raw);
        let images = extract_images(&raw);
        Self {
            id_prefix: id_prefix.into(),
            markdown: raw,
            segments,
            images,
            streaming,
            diagram_cache: HashMap::new(),
            image_cache: HashMap::new(),
            mermaid_show_source: HashSet::new(),
            copied_blocks: HashMap::new(),
            lightbox,
            _copy_reset_task: None,
            cached_style: None,
        }
    }

    pub fn segments(&self) -> &[MarkdownSegment] {
        &self.segments
    }

    pub fn markdown(&self) -> &str {
        &self.markdown
    }

    pub fn is_streaming(&self) -> bool {
        self.streaming
    }

    /// 增量或全量更新 Markdown 原文，保留仍引用的纹理缓存并释放已失效纹理。
    pub fn set_markdown(&mut self, next: &str, streaming: bool, cx: &mut Context<Self>) {
        if self.markdown == next && self.streaming == streaming {
            return;
        }
        self.markdown = next.to_string();
        self.streaming = streaming;
        self.segments = parse_markdown_segments(&self.markdown);
        self.images = extract_images(&self.markdown);
        prune_unused_caches(
            &self.segments,
            &self.images,
            &mut self.diagram_cache,
            &mut self.image_cache,
            cx,
        );
        cx.notify();
    }

    /// 主动清空图表与图片纹理缓存并释放不再被引用的 GPU 资源。
    pub fn clear_caches(&mut self, cx: &mut Context<Self>) {
        clear_all_caches(&mut self.diagram_cache, &mut self.image_cache, cx);
    }

    fn ensure_diagram(
        &mut self,
        hash: u64,
        is_dark: bool,
        build_svg: impl FnOnce() -> Result<String, String>,
    ) -> Result<CachedDiagram, String> {
        ensure_diagram_cached(&mut self.diagram_cache, hash, is_dark, build_svg)
    }

    fn resolve_image_cached(&mut self, uri: &str) -> Option<(Arc<RenderImage>, u32, u32)> {
        cache::resolve_image_cached(&mut self.image_cache, uri)
    }

    fn copy_code(&mut self, key: String, code: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(code));
        let now = Instant::now();
        self.copied_blocks.retain(|_, exp| *exp > now);
        self.copied_blocks.insert(key, now + COPY_BADGE_DURATION);
        cx.notify();
        if self._copy_reset_task.is_some() {
            return;
        }
        let weak = cx.weak_entity();
        self._copy_reset_task = Some(cx.spawn(async move |_, cx| {
            loop {
                cx.background_executor().timer(COPY_BADGE_DURATION).await;
                let keep = cx.update(|cx| {
                    weak.upgrade().is_some_and(|entity| {
                        entity.update(cx, |view, cx| {
                            let now = Instant::now();
                            view.copied_blocks.retain(|_, exp| *exp > now);
                            if view.copied_blocks.is_empty() {
                                view._copy_reset_task = None;
                                cx.notify();
                                false
                            } else {
                                cx.notify();
                                true
                            }
                        })
                    })
                });
                if !keep {
                    break;
                }
            }
        }));
    }

    fn ensure_text_style(&mut self, theme: &crate::theme::ZhuyeTheme) -> TextViewStyle {
        let key_fs = theme.fs_base.to_bits();
        if let Some((dark, fs, fill, fg, style)) = &self.cached_style
            && *dark == theme.is_dark
            && *fs == key_fs
            && *fill == theme.fill
            && *fg == theme.fg
        {
            return style.clone();
        }
        let mut cb = StyleRefinement::default();
        cb.overflow.x = Some(gpui_kit::Overflow::Scroll);
        let mut tbl = StyleRefinement::default();
        tbl.overflow.x = Some(gpui_kit::Overflow::Scroll);
        let style = TextViewStyle {
            is_dark: theme.is_dark,
            paragraph_gap: rems(0.65),
            heading_base_font_size: px(theme.fs_base),
            highlight_theme: if theme.is_dark {
                HighlightTheme::default_dark()
            } else {
                HighlightTheme::default_light()
            },
            inline_code: gpui_kit::HighlightStyle {
                background_color: Some(theme.fill),
                color: Some(theme.fg),
                ..Default::default()
            },
            code_block: cb,
            table: tbl,
            ..Default::default()
        };
        self.cached_style = Some((theme.is_dark, key_fs, theme.fill, theme.fg, style.clone()));
        style
    }

    fn render_prose_block(
        &self,
        idx: usize,
        markdown: &str,
        style: TextViewStyle,
        theme: crate::theme::ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let entity = cx.weak_entity();
        let id_prefix = self.id_prefix.clone();
        let copied_now = Instant::now();
        let copied_snapshot: HashSet<String> = self
            .copied_blocks
            .iter()
            .filter(|(_, exp)| **exp > copied_now)
            .map(|(k, _)| k.clone())
            .collect();
        let predecoded = self.image_cache.clone();

        TextView::markdown(
            ElementId::Name(format!("{}-prose-{idx}", self.id_prefix).into()),
            markdown.to_string(),
        )
        .style(style)
        .selectable(true)
        .stream_fade(self.streaming)
        .image_source(move |uri| {
            let raw = uri.as_ref();
            if let Some((img_tex, _, _)) = predecoded.get(raw) {
                return ImageSource::Render(img_tex.clone());
            }
            if raw.len() >= 11
                && raw.is_char_boundary(11)
                && raw[..11].eq_ignore_ascii_case("data:image/")
                && let Ok((bytes, fmt)) = decode_image_data_url(raw)
                && let Ok((img_tex, _, _)) = decode_encoded_image_to_render_image(&bytes, fmt)
            {
                return ImageSource::Render(img_tex);
            }
            ImageSource::from(raw.to_string())
        })
        .link(|link, _| safe_url(link.url.as_ref()).map(|_| link.clone()))
        .code_block_actions({
            let block_seq = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
            move |block, _window, cx| {
                let seq = block_seq.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let lang = block
                    .lang()
                    .as_ref()
                    .map(|l| l.to_string())
                    .unwrap_or_default();
                let code = block.code().to_string();
                let copy_key = format!("{lang}:{:x}", blocks::stable_hash("code", &code));
                let is_copied = copied_snapshot.contains(&copy_key);
                let label = tr(
                    if is_copied {
                        "common.copied"
                    } else {
                        "common.copy"
                    },
                    cx,
                );
                let entity_ref = entity.clone();

                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(theme.fs_xs))
                            .text_color(theme.fg_3)
                            .child(lang),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(
                                format!("{id_prefix}-copy-{seq}-{copy_key}").into(),
                            ))
                            .cursor_pointer()
                            .px_1p5()
                            .py_0p5()
                            .rounded(px(RADIUS_SM))
                            .bg(theme.fill)
                            .border_1()
                            .border_color(theme.line)
                            .text_size(px(theme.fs_xs))
                            .text_color(if is_copied { theme.ok } else { theme.fg_2 })
                            .on_click(move |_, _, cx| {
                                if let Some(target) = entity_ref.upgrade() {
                                    let k = copy_key.clone();
                                    let c = code.clone();
                                    target.update(cx, |view, cx| view.copy_code(k, c, cx));
                                }
                            })
                            .child(label),
                    )
            }
        })
    }

    fn render_mermaid_block(
        &mut self,
        hash: u64,
        source: &str,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let theme = ThemeState::current(cx);
        let show_source = self.mermaid_show_source.contains(&hash);
        let rendered = if show_source {
            Err(String::new())
        } else {
            self.ensure_diagram(hash, theme.is_dark, || render_mermaid_svg(source, &theme))
        };

        let toggle_label = tr(
            if show_source {
                "markdown.diagram"
            } else {
                "markdown.code"
            },
            cx,
        );
        let body: gpui_kit::AnyElement = match rendered {
            Ok(diag) if !show_source => img(diag.image)
                .max_w_full()
                .h(px((diag.height as f32 * 0.5).clamp(80.0, 420.0)))
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
            _ => div()
                .p_2()
                .rounded(px(RADIUS_SM))
                .bg(theme.term_bg)
                .text_size(px(theme.fs_xs))
                .text_color(theme.term_fg)
                .child(source.to_string())
                .into_any_element(),
        };

        div()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .rounded(px(RADIUS_MD))
            .bg(theme.surface_2)
            .border_1()
            .border_color(theme.line)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(theme.fs_xs))
                            .text_color(theme.fg_3)
                            .child("mermaid"),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(
                                format!("{}-mmd-toggle-{hash:x}", self.id_prefix).into(),
                            ))
                            .cursor_pointer()
                            .px_1p5()
                            .py_0p5()
                            .rounded(px(RADIUS_SM))
                            .bg(theme.fill)
                            .text_size(px(theme.fs_xs))
                            .text_color(theme.fg_2)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.mermaid_show_source.remove(&hash) {
                                    this.mermaid_show_source.insert(hash);
                                }
                                cx.notify();
                            }))
                            .child(toggle_label),
                    ),
            )
            .child(body)
            .into_any_element()
    }
}

impl Render for MessageMarkdownView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = ThemeState::current(cx);
        let text_style = self.ensure_text_style(&theme);
        let segments = self.segments.clone();
        let image_refs = self.images.clone();

        for img_ref in &image_refs {
            let _ = self.resolve_image_cached(&img_ref.url);
        }

        let mut root = div()
            .id(ElementId::Name(
                format!("zhuye-md-{}", self.id_prefix).into(),
            ))
            .flex()
            .flex_col()
            .gap_2()
            .text_color(theme.fg)
            .text_size(px(theme.fs_md));

        for (idx, seg) in segments.into_iter().enumerate() {
            match seg {
                MarkdownSegment::Prose { markdown, .. } => {
                    root = root.child(self.render_prose_block(
                        idx,
                        &markdown,
                        text_style.clone(),
                        theme,
                        cx,
                    ));
                }
                MarkdownSegment::Mermaid { hash, source } => {
                    root = root.child(self.render_mermaid_block(hash, &source, cx));
                }
                MarkdownSegment::DisplayMath { hash, expr } => {
                    let diag = self.ensure_diagram(hash, theme.is_dark, || {
                        render_latex_svg(&expr, true, &theme)
                    });
                    let el = match diag {
                        Ok(d) => img(d.image)
                            .h(px((d.height as f32 * 0.5).clamp(24.0, 120.0)))
                            .object_fit(ObjectFit::Contain)
                            .into_any_element(),
                        Err(_) => div()
                            .p_2()
                            .rounded(px(RADIUS_SM))
                            .bg(theme.surface_2)
                            .text_size(px(theme.fs_sm))
                            .text_color(theme.fg_2)
                            .child(expr)
                            .into_any_element(),
                    };
                    root = root.child(el);
                }
            }
        }

        // 若正文中存在内联图片且挂载了灯箱，渲染可点击放大缩略条。
        if let Some(lb) = self.lightbox.clone()
            && !image_refs.is_empty()
        {
            let mut gallery = div().flex().flex_wrap().gap_2();
            for (idx, item) in image_refs.into_iter().enumerate() {
                if let Some((tex, w, h)) = self.image_cache.get(&item.url).cloned() {
                    let lb_ref = lb.clone();
                    let alt: SharedString = item.alt.into();
                    let tex_for_click = Arc::clone(&tex);
                    gallery = gallery.child(
                        div()
                            .id(ElementId::Name(
                                format!("{}-md-lb-thumb-{idx}", self.id_prefix).into(),
                            ))
                            .cursor_pointer()
                            .rounded(px(RADIUS_SM))
                            .border_1()
                            .border_color(theme.line)
                            .overflow_hidden()
                            .on_click(cx.listener(move |_, _, window, cx| {
                                let target = LightboxImage {
                                    alt: alt.clone(),
                                    image: Arc::clone(&tex_for_click),
                                    width: w,
                                    height: h,
                                };
                                lb_ref.update(cx, |box_state, cx| {
                                    box_state.open(target, Some(window), cx);
                                });
                            }))
                            .child(
                                img(tex)
                                    .max_w(px(220.0))
                                    .max_h(px(140.0))
                                    .object_fit(ObjectFit::Contain),
                            ),
                    );
                }
            }
            root = root.child(gallery);
        }

        root
    }
}
