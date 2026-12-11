//! 图片附件读取服务 —— Composer 拖拽/选择器管线使用。

use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::error::{HostError, HostResult};
use crate::services::agent::base64_encode;

/// 读取图片附件后的 base64 与 MIME 描述。
#[derive(Debug, Clone, Serialize)]
pub struct ImageBase64Result {
    pub path: String,
    pub mime_type: String,
    pub base64: String,
    pub size: u64,
}

const IMAGE_READ_MAX: u64 = 20 * 1_048_576;

/// 按扩展名推断图片 MIME；非白名单扩展返回 `None`。
pub fn image_mime_by_extension(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        _ => return None,
    })
}

/// 读取任意本地图片文件并返回 base64（20 MiB 上限 + 扩展名白名单）。
pub fn read_image_base64(path: &str) -> HostResult<ImageBase64Result> {
    let p = PathBuf::from(path);
    let Some(mime) = image_mime_by_extension(&p) else {
        return Err(HostError {
            msg: format!("not a supported image file: {path} (expected png/jpg/jpeg/gif/webp/bmp)"),
        });
    };
    let file = std::fs::File::open(&p).map_err(HostError::from)?;
    let meta = file.metadata().map_err(HostError::from)?;
    if !meta.is_file() {
        return Err(HostError {
            msg: format!("not a file: {}", p.display()),
        });
    }
    if meta.len() > IMAGE_READ_MAX {
        return Err(HostError {
            msg: format!(
                "image too large: {} bytes (max {IMAGE_READ_MAX})",
                meta.len()
            ),
        });
    }
    let mut bytes = Vec::new();
    file.take(IMAGE_READ_MAX.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(HostError::from)?;
    if bytes.len() as u64 > IMAGE_READ_MAX {
        return Err(HostError {
            msg: format!("image too large: over {IMAGE_READ_MAX} bytes (max {IMAGE_READ_MAX})"),
        });
    }
    Ok(ImageBase64Result {
        path: p.display().to_string(),
        mime_type: mime.to_string(),
        base64: base64_encode(&bytes),
        size: bytes.len() as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_mime_by_extension_maps_whitelist() {
        assert_eq!(
            image_mime_by_extension(Path::new("/tmp/a.PNG")),
            Some("image/png")
        );
        assert_eq!(
            image_mime_by_extension(Path::new("/tmp/b.jpeg")),
            Some("image/jpeg")
        );
        assert_eq!(
            image_mime_by_extension(Path::new("/tmp/c.webp")),
            Some("image/webp")
        );
        assert_eq!(image_mime_by_extension(Path::new("/tmp/d.txt")), None);
        assert_eq!(image_mime_by_extension(Path::new("/tmp/noext")), None);
    }

    #[test]
    fn read_image_base64_round_trip() {
        let dir = std::env::temp_dir().join("zhuye-files-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("zhuye_read_image_base64.png");
        std::fs::write(&path, [0x89u8, b'P', b'N', b'G']).unwrap();
        let res = read_image_base64(&path.display().to_string()).unwrap();
        assert_eq!(res.mime_type, "image/png");
        assert_eq!(res.size, 4);
        assert_eq!(res.base64.len(), 8);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn read_image_base64_rejects_non_image() {
        let err = read_image_base64("/tmp/zhuye-not-an-image.txt").unwrap_err();
        assert!(err.msg.contains("not a supported image file"));
    }
}
