//! [`media`] 模块单元测试。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::*;

#[test]
fn image_format_from_ext() {
    assert_eq!(ImageFormat::from_ext("png"), Some(ImageFormat::Png));
    assert_eq!(ImageFormat::from_ext(".JPG"), Some(ImageFormat::Jpeg));
    assert_eq!(ImageFormat::from_ext("jpeg"), Some(ImageFormat::Jpeg));
    assert_eq!(ImageFormat::from_ext("webp"), Some(ImageFormat::WebP));
    assert_eq!(ImageFormat::from_ext("xyz"), None);
    assert_eq!(ImageFormat::from_ext(""), None);
}

#[test]
fn image_format_ext_roundtrip() {
    assert_eq!(ImageFormat::Png.ext(), ".png");
    assert_eq!(ImageFormat::Jpeg.ext(), ".jpg");
}

#[test]
fn media_asset_serialization() {
    let a = MediaAsset {
        path: PathBuf::from("/tmp/x.png"),
        filename: "x.png".into(),
        size_bytes: 100,
        mime_type: Some("image/png".into()),
        width: Some(100),
        height: Some(200),
        modified_at_ms: 1700000000000,
    };
    let v = serde_json::to_value(&a).unwrap();
    assert_eq!(v["filename"], "x.png");
    assert_eq!(v["mimeType"], "image/png");
    assert_eq!(v["width"], 100);
}

#[test]
fn computer_use_action_serializes_tagged() {
    let action = ComputerUseAction::MouseClick {
        x: 10,
        y: 20,
        button: "left".into(),
    };
    let v = serde_json::to_value(&action).unwrap();
    assert_eq!(v["kind"], "mouseClick");
    assert_eq!(v["params"]["x"], 10);
}

#[test]
fn computer_use_action_summary() {
    let s = ComputerUseAction::MouseMove { x: 1, y: 2 }.summary();
    assert!(s.contains("Mouse"));
    let s2 = ComputerUseAction::KeyCombo {
        keys: "ctrl+c".into(),
    }
    .summary();
    assert!(s2.contains("ctrl+c"));
}

#[test]
fn media_error_display() {
    let e = MediaError::Unavailable {
        capability: "screenshot".into(),
        reason: "no display".into(),
    };
    assert!(e.to_string().contains("screenshot"));
    let e2 = MediaError::NotFound {
        message: "x".into(),
    };
    assert!(e2.to_string().contains("x"));
}

#[test]
fn metadata_only_backend_loads_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("test.png");
    std::fs::write(&p, b"\x89PNG\r\n\x1a\n").unwrap();
    let backend = MetadataOnlyBackend::new();
    let asset = backend.load_metadata(&p).unwrap();
    assert_eq!(asset.filename, "test.png");
    assert_eq!(asset.mime_type.as_deref(), Some("image/png"));
    assert_eq!(asset.size_bytes, 8);
}

#[test]
fn metadata_only_backend_process_unavailable() {
    let backend = MetadataOnlyBackend::new();
    let spec = ImageProcessSpec {
        input_path: "/tmp/in.png".into(),
        output_path: "/tmp/out.png".into(),
        format: None,
        width: None,
        height: None,
        quality: None,
    };
    let err = backend.process(&spec).unwrap_err();
    assert!(matches!(err, MediaError::Unavailable { .. }));
}

#[test]
fn unavailable_computer_backend_returns_unavailable() {
    let backend = UnavailableComputerBackend::new();
    assert!(
        backend
            .screenshot()
            .unwrap_err()
            .to_string()
            .contains("screenshot")
    );
    let act = ComputerUseAction::Screenshot;
    assert!(backend.execute(&act).is_err());
}

#[test]
fn scan_dir_returns_only_images() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.png"), b"x").unwrap();
    std::fs::write(dir.path().join("b.jpg"), b"y").unwrap();
    std::fs::write(dir.path().join("c.txt"), b"z").unwrap();
    let assets = scan_dir_for_assets(dir.path()).unwrap();
    // 排序按 mtime:可能相同,排序需稳定 → 检查 set 大小与种类。
    let by_name: HashMap<_, _> = assets.iter().map(|a| (a.filename.clone(), a)).collect();
    assert_eq!(assets.len(), 2);
    assert!(by_name.contains_key("a.png"));
    assert!(by_name.contains_key("b.jpg"));
    assert!(!by_name.contains_key("c.txt"));
}

#[test]
fn scan_dir_nonexistent_returns_not_found() {
    let err = scan_dir_for_assets(Path::new("/nonexistent/dir/xyz")).unwrap_err();
    assert!(matches!(err, MediaError::NotFound { .. }));
}

#[test]
fn truncate_helper() {
    assert_eq!(truncate("hello", 10), "hello");
    assert_eq!(truncate("hello world", 5), "hello…");
}
