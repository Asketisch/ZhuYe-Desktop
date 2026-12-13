//! macOS 原生剪贴板图片兜底读取（处理图文并存与 TIFF/PNG/JPEG/WebP 截图）。

use gpui_kit::ImageFormat;

/// 从系统原生剪贴板直读得到的编码图片负载。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeClipboardImage {
    pub bytes: Vec<u8>,
    pub format: ImageFormat,
}

#[cfg(any(target_os = "macos", test))]
const IMAGE_EXTENSIONS: &[&str] = &[
    ".png", ".jpg", ".jpeg", ".webp", ".gif", ".bmp", ".tif", ".tiff", ".heic", ".avif", ".svg",
];

#[cfg(all(target_os = "macos", not(test)))]
const MACOS_IMAGE_UTIS: &[(&str, ImageFormat)] = &[
    ("public.png", ImageFormat::Png),
    ("public.jpeg", ImageFormat::Jpeg),
    ("org.webmproject.webp", ImageFormat::Webp),
    ("com.compuserve.gif", ImageFormat::Gif),
    ("public.tiff", ImageFormat::Tiff),
    ("com.microsoft.bmp", ImageFormat::Bmp),
    ("public.svg-image", ImageFormat::Svg),
];

/// 判断 HTML 片段是否仅包裹单张或纯图片标签（典型场景：浏览器“复制图片”）。
#[cfg(any(target_os = "macos", test))]
pub(crate) fn html_is_image_wrapper(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    lower.contains("<img")
        && !lower.contains("<p")
        && !lower.contains("<table")
        && !lower.contains("<pre")
        && !lower.contains("<li")
        && !lower.contains("<h1")
        && !lower.contains("<h2")
}

/// 当剪贴板同时存在文本与图片 UTI 时，判断此次粘贴是否应优先作为图片附件而非文本插入。
#[cfg(any(target_os = "macos", test))]
pub(crate) fn should_prefer_clipboard_image(
    text_hint: Option<&str>,
    has_rtf: bool,
    html_snippet: Option<&str>,
) -> bool {
    let trimmed = text_hint.map(str::trim).unwrap_or("");
    if trimmed.is_empty() {
        return true;
    }
    if has_rtf {
        return false;
    }

    let single_line = !trimmed.contains('\n') && !trimmed.contains('\r');
    if !single_line {
        return false;
    }

    let lower = trimmed.to_ascii_lowercase();
    if !trimmed.chars().any(char::is_whitespace)
        && (lower.starts_with("http://")
            || lower.starts_with("https://")
            || lower.starts_with("file://")
            || lower.starts_with("data:image/"))
    {
        return true;
    }

    if IMAGE_EXTENSIONS.iter().any(|ext| lower.ends_with(ext)) {
        return true;
    }

    trimmed.chars().count() <= 160 && html_snippet.is_some_and(html_is_image_wrapper)
}

/// 读取当前系统原生剪贴板中被上层 `gpui-macos` 文本优先逻辑掩盖的图片内容。
///
/// 在测试环境（`#[cfg(test)]`）与非 macOS 平台上安全返回 `None`，确保测试不读取真实桌面剪贴板。
pub fn read_macos_clipboard_image_fallback(
    text_hint: Option<&str>,
) -> Option<NativeClipboardImage> {
    #[cfg(all(target_os = "macos", not(test)))]
    {
        read_macos_general_pasteboard_image(text_hint)
    }
    #[cfg(not(all(target_os = "macos", not(test))))]
    {
        let _ = text_hint;
        None
    }
}

#[cfg(all(target_os = "macos", not(test)))]
fn read_macos_general_pasteboard_image(text_hint: Option<&str>) -> Option<NativeClipboardImage> {
    use std::ffi::c_void;

    use objc2::rc::{Retained, autoreleasepool};
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{msg_send, msg_send_id};
    use objc2_foundation::{MainThreadMarker, NSString};

    // AppKit 剪贴板仅在主线程读取，避免后台线程触发未定义行为。
    let _mtm = MainThreadMarker::new()?;

    autoreleasepool(|_| {
        let pb_cls = objc2::class!(NSPasteboard);
        // SAFETY: 上方 MainThreadMarker::new() 已确认处于主线程，generalPasteboard 返回共享实例。
        let pb: Option<Retained<AnyObject>> = unsafe { msg_send_id![pb_cls, generalPasteboard] };
        let pb = pb?;

        // SAFETY: NSPasteboard.types 返回当前剪贴板 UTI 数组（NSArray<NSString *>）。
        let types: Option<Retained<AnyObject>> = unsafe { msg_send_id![&pb, types] };
        let types = types?;

        let has_type = |uti: &str| -> bool {
            let ns_uti = NSString::from_str(uti);
            // SAFETY: types 为有效 NSArray，containsObject: 接收 NSString 引用。
            let found: Bool = unsafe { msg_send![&types, containsObject: &*ns_uti] };
            found.as_bool()
        };

        let (_, target_format) = MACOS_IMAGE_UTIS
            .iter()
            .copied()
            .find(|(uti, _)| has_type(uti))?;
        let target_uti = MACOS_IMAGE_UTIS
            .iter()
            .find_map(|(uti, fmt)| (*fmt == target_format).then_some(*uti))?;

        let has_rtf = has_type("public.rtf") || has_type("com.apple.flat-rtfd");
        let html_snippet = has_type("public.html")
            .then(|| read_pasteboard_string(&pb, "public.html"))
            .flatten();
        let plain_text = text_hint
            .map(str::to_string)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                has_type("public.utf8-plain-text")
                    .then(|| read_pasteboard_string(&pb, "public.utf8-plain-text"))
                    .flatten()
            });

        if !should_prefer_clipboard_image(plain_text.as_deref(), has_rtf, html_snippet.as_deref()) {
            return None;
        }

        let ns_uti = NSString::from_str(target_uti);
        // SAFETY: dataForType: 返回对应 UTI 的 NSData 或 nil。
        let data: Option<Retained<AnyObject>> = unsafe { msg_send_id![&pb, dataForType: &*ns_uti] };
        let data = data?;

        // SAFETY: data 为有效的 NSData 实例，读取其字节长度并设 32 MiB 安全上限防内存炸弹。
        let len: usize = unsafe { msg_send![&data, length] };
        const MAX_PASTEBOARD_IMAGE_BYTES: usize = 32 * 1024 * 1024;
        if len == 0 || len > MAX_PASTEBOARD_IMAGE_BYTES {
            return None;
        }
        // SAFETY: NSData::bytes 返回指向至少 `len` 字节只读内存的指针（在 data 存活期内有效）。
        let ptr: *const c_void = unsafe { msg_send![&data, bytes] };
        if ptr.is_null() {
            return None;
        }
        // SAFETY: ptr 非空且 NSData 保证 `[ptr, ptr + len)` 连续可读。
        let bytes = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), len) }.to_vec();
        Some(NativeClipboardImage {
            bytes,
            format: target_format,
        })
    })
}

#[cfg(all(target_os = "macos", not(test)))]
fn read_pasteboard_string(pb: &objc2::runtime::AnyObject, uti: &str) -> Option<String> {
    use objc2::msg_send_id;
    use objc2::rc::Retained;
    use objc2_foundation::NSString;

    let ns_uti = NSString::from_str(uti);
    // SAFETY: pb 为主线程上的有效 NSPasteboard，stringForType: 返回 Option<NSString>。
    let ns_str: Option<Retained<NSString>> = unsafe { msg_send_id![pb, stringForType: &*ns_uti] };
    ns_str.map(|s| s.to_string())
}

#[cfg(test)]
mod tests {
    use super::{
        html_is_image_wrapper, read_macos_clipboard_image_fallback, should_prefer_clipboard_image,
    };

    #[test]
    fn image_precedence_prefers_image_over_empty_url_or_filename() {
        assert!(should_prefer_clipboard_image(None, false, None));
        assert!(should_prefer_clipboard_image(Some("   \n "), false, None));
        assert!(should_prefer_clipboard_image(
            Some("https://cdn.example.com/a/b/shot.png"),
            false,
            None
        ));
        assert!(should_prefer_clipboard_image(
            Some("截屏2026-12-02 18.00.00.png"),
            false,
            None
        ));
        assert!(should_prefer_clipboard_image(
            Some("diagram preview"),
            false,
            Some("<meta charset='utf-8'><img src='https://x.test/1.png'/>")
        ));
    }

    #[test]
    fn image_precedence_preserves_rich_or_multiline_text() {
        assert!(!should_prefer_clipboard_image(
            Some("hello\nworld"),
            false,
            Some("<img src='1.png'/>")
        ));
        assert!(!should_prefer_clipboard_image(Some("heading"), true, None));
        assert!(!should_prefer_clipboard_image(
            Some("normal copied sentence"),
            false,
            None
        ));
        assert!(!html_is_image_wrapper(
            "<p>Article text <img src='x.png'/></p>"
        ));
    }

    #[test]
    fn fallback_is_noop_under_test_cfg() {
        assert!(read_macos_clipboard_image_fallback(None).is_none());
    }
}
