//! Phase 3 原生控件（Markdown / Terminal / Browser / CodeDiff / Emblem）单元与无头 GPUI 测试。

use std::io::Cursor;

use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color as AnsiColor, NamedColor, Rgb};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use gpui_kit::{
    AppContext as _, KeyDownEvent, Keystroke, Modifiers, MouseButton, TestAppContext, bounds,
    point, px, size,
};
use image::{ImageFormat, Rgba, RgbaImage};
use zhuye_desktop_host::services::browser::BrowserInputEvent;

use super::browser::BrowserCanvasView;
use super::browser::input::{
    ClickState, FrameRect, cdp_button_name, encode_cdp_modifiers, key_down_to_cdp,
    normalized_point, printable_text, track_click,
};
use super::code_diff::{
    DiffViewerView, clamp_code_preview, extract_review_hunks, language_from_path,
    parse_patch_files, revert_single_hunk,
};
use super::emblem::artwork::{EMBLEM_RES, GROUP_COUNT, cached_group_pixmaps};
use super::emblem::{ZhuyeEmblemView, deterministic_rnd, render_emblem_pixmap_at};
use super::markdown::MessageMarkdownView;
use super::markdown::blocks::{
    MarkdownSegment, extract_images, normalize_lang, parse_markdown_segments, safe_url,
};
use super::markdown::diagrams::{render_latex_svg, render_mermaid_svg};
use super::markdown::lightbox::{ImageLightbox, LightboxImage};
use super::terminal::TerminalView;
use super::terminal::color::{
    encode_key_event, encode_mouse_sgr, resolve_cell_colors, wrap_paste_bytes,
};
use super::{
    decode_encoded_image_to_render_image, decode_image_data_url, rasterize_svg_to_render_image,
};
use crate::theme::{ThemePreference, ThemeState, UiPrefs, ZhuyeTheme};

#[test]
fn markdown_streaming_fences_and_urls_preserve_invariants() {
    assert_eq!(safe_url("javascript:alert(1)"), None);
    assert_eq!(safe_url("data:text/html,<script>"), None);
    assert_eq!(
        safe_url("data:image/png;base64,iVBORw==").as_deref(),
        Some("data:image/png;base64,iVBORw==")
    );
    assert_eq!(
        safe_url("https://zhuye.ai/docs").as_deref(),
        Some("https://zhuye.ai/docs")
    );
    assert_eq!(normalize_lang("TS"), "typescript");
    assert_eq!(normalize_lang("py"), "python");
    assert_eq!(normalize_lang("zsh"), "bash");

    // 未闭合的流式 mermaid 围栏暂留为普通 Prose，闭合后才切为 Mermaid 段。
    let partial = "前言\n\n```mermaid\nflowchart LR\nA-->B\n";
    let segs_partial = parse_markdown_segments(partial);
    assert_eq!(segs_partial.len(), 1);
    assert!(matches!(segs_partial[0], MarkdownSegment::Prose { .. }));

    let full = "前言\n\n```mermaid\nflowchart LR\nA[开始] --> B{校验}\n```\n\n$$\n\\frac{1}{2} + \\alpha\n$$\n\n![diagram](data:image/png;base64,AAAA)";
    let segs_full = parse_markdown_segments(full);
    assert_eq!(segs_full.len(), 4);
    assert!(matches!(segs_full[0], MarkdownSegment::Prose { .. }));
    assert!(matches!(segs_full[1], MarkdownSegment::Mermaid { .. }));
    assert!(matches!(segs_full[2], MarkdownSegment::DisplayMath { .. }));
    assert!(matches!(segs_full[3], MarkdownSegment::Prose { .. }));

    let imgs = extract_images(full);
    assert_eq!(imgs.len(), 1);
    assert_eq!(imgs[0].alt, "diagram");
}

#[test]
fn mermaid_and_latex_svgs_rasterize_cleanly_for_dark_and_light_themes() {
    let dark = ZhuyeTheme::from_mode(true, true, &UiPrefs::default());
    let light = ZhuyeTheme::from_mode(false, false, &UiPrefs::default());

    let flow = render_mermaid_svg(
        "flowchart LR\nA[输入] -->|提交| B(执行)\nB -.-> C{完成}",
        &dark,
    )
    .unwrap();
    assert!(flow.contains("<svg") && flow.contains("执行"));
    let (flow_img, fw, fh) = rasterize_svg_to_render_image(&flow, 1.0).unwrap();
    assert!(fw > 0 && fh > 0 && flow_img.as_bytes(0).is_some());

    let seq = render_mermaid_svg(
        "sequenceDiagram\nUser->>Agent: ask\nAgent-->>User: reply",
        &light,
    )
    .unwrap();
    assert!(seq.contains("Agent") && seq.contains("reply"));

    let pie =
        render_mermaid_svg("pie\ntitle Token占比\n\"模型\" : 70\n\"工具\" : 30", &dark).unwrap();
    assert!(pie.contains("70.0%"));

    let math = render_latex_svg(r"\frac{a + b}{c} \rightarrow \infty", true, &dark).unwrap();
    assert!(math.contains("∞") && math.contains("(a + b)/(c)"));
    let (_, mw, mh) = rasterize_svg_to_render_image(&math, 1.5).unwrap();
    assert!(mw > 0 && mh > 0);
}

#[test]
fn terminal_colors_keys_and_mouse_encoding_work_correctly() {
    let theme = ZhuyeTheme::from_mode(true, true, &UiPrefs::default());
    let palette = Colors::default();
    let (fg, bg) = resolve_cell_colors(
        AnsiColor::Named(NamedColor::Red),
        AnsiColor::Named(NamedColor::Background),
        Flags::INVERSE,
        &palette,
        &theme,
        false,
    );
    assert_eq!(fg, theme.term_bg);
    assert_eq!(bg, Some(theme.danger));

    let (fg_256, _) = resolve_cell_colors(
        AnsiColor::Indexed(196),
        AnsiColor::Spec(Rgb {
            r: 10,
            g: 20,
            b: 30,
        }),
        Flags::empty(),
        &palette,
        &theme,
        true,
    );
    assert_ne!(fg_256, theme.term_fg);

    let key_up = KeyDownEvent {
        keystroke: Keystroke::parse("up").unwrap(),
        is_held: false,
        prefer_character_input: false,
    };
    assert_eq!(
        encode_key_event(&key_up, TermMode::NONE).as_deref(),
        Some(&b"\x1b[A"[..])
    );
    assert_eq!(
        encode_key_event(&key_up, TermMode::APP_CURSOR).as_deref(),
        Some(&b"\x1bOA"[..])
    );

    let ctrl_c = KeyDownEvent {
        keystroke: Keystroke::parse("ctrl-c").unwrap(),
        is_held: false,
        prefer_character_input: false,
    };
    assert_eq!(
        encode_key_event(&ctrl_c, TermMode::NONE).as_deref(),
        Some(&[3u8][..])
    );

    let sgr = encode_mouse_sgr(MouseButton::Left, true, 12, 5, Modifiers::default()).unwrap();
    assert_eq!(sgr, b"\x1b[<0;12;5M");
    assert_eq!(wrap_paste_bytes("hi", true), b"\x1b[200~hi\x1b[201~");
}

#[gpui_kit::test]
fn headless_terminal_feeds_cjk_ansi_and_resizes_grid(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        ThemeState::init(ThemePreference::Dark, true, UiPrefs::default(), None, cx);
    });
    let term = cx.new(|cx| TerminalView::new_headless(40, 12, cx));
    term.update(cx, |view, cx| {
        view.feed_bytes("\x1b[32m你好\x1b[0m Rust\r\n第二行".as_bytes(), cx);
        let text = view.selection_or_visible_text(false);
        assert!(text.contains("你好") && text.contains("Rust") && text.contains("第二行"));
        view.resize_grid(64, 20, cx);
        assert_eq!(view.dimensions(), (64, 20));
        view.clear_screen(cx);
    });
}

#[test]
fn browser_coordinate_normalization_clicks_and_image_decode() {
    let container = bounds(point(px(0.0), px(0.0)), size(px(1000.0), px(500.0)));
    let rect = FrameRect::aspect_contain(container, 1000, 1000);
    // 正方形内容放入 1000x500 容器：等比缩放至 500x500 居中（left=250）。
    assert!((rect.left - 250.0).abs() < 0.01);
    assert!((rect.width - 500.0).abs() < 0.01);

    assert_eq!(normalized_point(500.0, 250.0, rect), (0.5, 0.5));
    assert_eq!(normalized_point(-100.0, 9999.0, rect), (0.0, 1.0));
    assert_eq!(printable_text("a").as_deref(), Some("a"));
    assert_eq!(printable_text("\r"), None);
    assert_eq!(cdp_button_name(MouseButton::Right), "right");
    assert_eq!(
        encode_cdp_modifiers(Modifiers {
            alt: true,
            control: false,
            shift: true,
            platform: true,
            function: false,
        }),
        1 | 4 | 8
    );

    let (c1, s1): (u32, ClickState) = track_click(None, 100, 0.5, 0.5);
    let (c2, s2) = track_click(Some(s1), 300, 0.502, 0.5);
    let (c3, s3) = track_click(Some(s2), 450, 0.503, 0.5);
    let (c4, _) = track_click(Some(s3), 1200, 0.503, 0.5);
    assert_eq!((c1, c2, c3, c4), (1, 2, 3, 1));

    // 生成真实 2x2 PNG 字节流检验 RGBA -> BGRA 解码与 data URL 提取。
    let mut img = RgbaImage::new(2, 2);
    img.put_pixel(0, 0, Rgba([255, 10, 20, 255]));
    let mut png_bytes = Vec::new();
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
        .unwrap();
    let data_url = format!("data:image/png;base64,{}", BASE64.encode(&png_bytes));
    let (decoded_bytes, fmt) = decode_image_data_url(&data_url).unwrap();
    let (render_img, w, h) = decode_encoded_image_to_render_image(&decoded_bytes, fmt).unwrap();
    assert_eq!((w, h), (2, 2));
    // RGBA (255, 10, 20, 255) -> BGRA (20, 10, 255, 255)。
    assert_eq!(&render_img.as_bytes(0).unwrap()[..4], &[20, 10, 255, 255]);

    let key_ev = KeyDownEvent {
        keystroke: Keystroke::parse("enter").unwrap(),
        is_held: false,
        prefer_character_input: false,
    };
    assert!(matches!(
        key_down_to_cdp(&key_ev),
        BrowserInputEvent::Key {
            virtual_key_code: Some(13),
            ..
        }
    ));
}

#[gpui_kit::test]
fn browser_code_diff_markdown_and_emblem_entities_mount_cleanly(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        ThemeState::init(ThemePreference::Dark, true, UiPrefs::default(), None, cx);
    });

    // BrowserCanvasView 帧注入测试
    let browser = cx.new(BrowserCanvasView::new);
    let mut jpeg = Vec::new();
    let rgb = image::RgbImage::from_pixel(4, 4, image::Rgb([12, 34, 56]));
    image::DynamicImage::ImageRgb8(rgb)
        .write_to(&mut Cursor::new(&mut jpeg), ImageFormat::Jpeg)
        .unwrap();
    let b64_jpeg = BASE64.encode(&jpeg);
    browser.update(cx, |view, cx| {
        view.ingest_encoded_frame(&b64_jpeg, cx);
        assert!(view.has_frame());
    });

    // DiffViewerView 补丁解析与 Unified/Split 切换测试
    let patch = "diff --git a/foo.rs b/foo.rs\n--- a/foo.rs\n+++ b/foo.rs\n@@ -1,2 +1,2 @@\n fn main() {\n-    old();\n+    new();\n";
    let parsed = parse_patch_files(patch, None).unwrap();
    assert_eq!(parsed.len(), 1);
    let hunks = extract_review_hunks(patch);
    assert_eq!(hunks.len(), 1);
    assert_eq!(
        revert_single_hunk("fn main() {\n    new();\n", &hunks, 0).as_deref(),
        Some("fn main() {\n    old();\n")
    );
    let diff_view = cx.new(|cx| DiffViewerView::new(patch, None, false, "empty", cx));
    diff_view.update(cx, |view, cx| {
        assert_eq!(view.file_count(cx), 1);
        view.set_split_mode(true, cx);
        assert!(view.is_split_mode());
    });

    // 工具直出的无文件头 unified diff（TextDiff::unified_diff 格式）也能自动补头并正常解析
    let headerless = "@@ -1,2 +1,2 @@\n fn main() {\n-    old();\n+    new();\n";
    let parsed_hl = parse_patch_files(headerless, Some("/tmp/repo/src/main.rs")).unwrap();
    assert_eq!(parsed_hl.len(), 1);
    let hl_view = cx.new(|cx| {
        DiffViewerView::new(
            headerless,
            Some("/tmp/repo/src/main.rs"),
            false,
            "empty",
            cx,
        )
    });
    hl_view.read_with(cx, |view, cx| {
        assert!(
            view.parse_error().is_none(),
            "无文件头补丁不得报 hunk has no file header: {:?}",
            view.parse_error()
        );
        assert_eq!(view.file_count(cx), 1);
    });
    let add_only = "@@ -0,0 +1,2 @@\n+line 1\n+line 2\n";
    assert_eq!(
        parse_patch_files(add_only, Some("new.txt")).unwrap().len(),
        1
    );

    // MessageMarkdownView & ImageLightbox 实体测试
    let lightbox = cx.new(ImageLightbox::new);
    let md_view = cx.new(|_| {
        MessageMarkdownView::new(
            "m1",
            "```rust\nlet x = 1;\n```\n\n```mermaid\nflowchart TD\nA-->B\n```",
            false,
            Some(lightbox.clone()),
        )
    });
    md_view.read_with(cx, |view, _| {
        assert_eq!(view.segments().len(), 2);
    });
    let tex = crate::widgets::rgba_to_render_image(RgbaImage::new(2, 2));
    lightbox.update(cx, |lb, cx| {
        lb.open(
            LightboxImage {
                alt: "shot".into(),
                image: tex,
                width: 2,
                height: 2,
            },
            None,
            cx,
        );
        assert!(lb.is_open());
        lb.close(cx);
        assert!(!lb.is_open());
    });

    // Emblem 8 分组光栅化 + 静止首帧测试
    let layers = cached_group_pixmaps();
    assert_eq!(layers.len(), GROUP_COUNT);
    for layer in layers {
        assert_eq!((layer.width(), layer.height()), (EMBLEM_RES, EMBLEM_RES));
        assert!(layer.data().iter().any(|&b| b != 0));
    }
    let pix0 = render_emblem_pixmap_at(0.0);
    let pix1 = render_emblem_pixmap_at(1.25);
    assert_ne!(pix0.data(), pix1.data());
    assert!((0.0..=1.0).contains(&deterministic_rnd(42)));

    let emblem = cx.new(|cx| ZhuyeEmblemView::new(px(180.0), true, cx));
    emblem.update(cx, |view, cx| {
        view.set_size(px(200.0), cx);
    });

    assert_eq!(language_from_path("src/lib.rs"), Some("rust"));
    assert_eq!(language_from_path("Cargo.lock"), Some("json"));
    assert_eq!(clamp_code_preview("你好abc", 4), ("你", true));
}

#[gpui_kit::test]
async fn emblem_animates_when_active_and_keeps_static_frame_when_paused_early(
    cx: &mut TestAppContext,
) {
    // 1. 开启动效模式：run_until_parked 后应异步产生活动首帧，推进时钟应生成下一帧
    let emblem = cx.new(|cx| ZhuyeEmblemView::new(px(180.0), false, cx));
    cx.run_until_parked();
    let ptr0 = emblem.read_with(cx, |v, _| {
        assert!(!v.is_paused());
        assert!(v.has_frame(), "开启动效时应在首轮调度后生成第 0 帧");
        v.current_frame_ptr().expect("frame ptr 0")
    });

    cx.executor()
        .advance_clock(std::time::Duration::from_millis(30));
    cx.run_until_parked();
    let ptr1 = emblem.read_with(cx, |v, _| v.current_frame_ptr().expect("frame ptr 1"));
    assert_ne!(ptr0, ptr1, "经过一帧周期后应合成新的动态帧");

    // 2. 主动暂停后推进时钟应冻结在当前帧，不再产生新纹理分配
    emblem.update(cx, |v, cx| v.set_paused(true, cx));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(30));
    cx.run_until_parked();
    let ptr2 = emblem.read_with(cx, |v, _| {
        assert!(v.is_paused());
        v.current_frame_ptr().expect("frame ptr 2")
    });
    assert_eq!(ptr1, ptr2, "暂停后应保持 0FPS 冻结帧");

    // 3. 构造后首帧尚未就绪即调用 set_paused(true)：仍应补齐静态首帧而非永久空白
    let early_paused = cx.new(|cx| ZhuyeEmblemView::new(px(180.0), false, cx));
    early_paused.update(cx, |v, cx| v.set_paused(true, cx));
    cx.run_until_parked();
    early_paused.read_with(cx, |v, _| {
        assert!(v.is_paused());
        assert!(
            v.has_frame(),
            "首帧未就绪即暂停时仍应一次性补齐静态首帧，不能长期空白"
        );
    });

    // 多文件 DiffViewerView：全部变更文件默认折叠且精确统计红删绿增行数；点击单文件才展开，内联预览单文件模式则直展
    let multi_patch = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,2 +1,3 @@\n-old_a\n+new_a1\n+new_a2\n keep\ndiff --git a/b.rs b/b.rs\n--- a/b.rs\n+++ b/b.rs\n@@ -1,3 +1,2 @@\n-del_b1\n-del_b2\n+add_b\n keep\n";
    let multi_view = cx.new(|cx| DiffViewerView::new(multi_patch, None, false, "empty", cx));
    multi_view.update(cx, |view, cx| {
        assert_eq!(view.file_count(cx), 2);
        assert!(
            !view.is_file_expanded("a.rs"),
            "多文件 diff a.rs 应默认折叠"
        );
        assert!(
            !view.is_file_expanded("b.rs"),
            "多文件 diff b.rs 应默认折叠"
        );
        assert_eq!(view.file_stats(), vec![("a.rs", 2, 1), ("b.rs", 1, 2)]);
        view.toggle_file("a.rs", cx);
        assert!(view.is_file_expanded("a.rs"));
        assert!(!view.is_file_expanded("b.rs"));
    });
    let inline_single = cx.new(|cx| {
        DiffViewerView::new_expanded_inline(
            "--- a/only.rs\n+++ b/only.rs\n@@ -1 +1 @@\n-a\n+b\n",
            Some("only.rs"),
            false,
            "empty",
            cx,
        )
    });
    inline_single.read_with(cx, |view, _| {
        assert!(view.is_file_expanded("only.rs"));
    });
}
