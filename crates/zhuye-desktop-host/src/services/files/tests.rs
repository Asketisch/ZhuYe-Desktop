//! `services/files` 沙盒路径解析、原子写与预览截断单元测试。

use super::*;

#[test]
fn resolving_existing_file_preserves_readable_path() {
    let workspace = tempfile::tempdir().unwrap();
    std::fs::write(workspace.path().join("note.txt"), "hello").unwrap();
    let path = resolve_under_workspace(workspace.path(), "note.txt").unwrap();
    assert_eq!(std::fs::read_to_string(path).unwrap(), "hello");
}

#[test]
fn atomic_write_replaces_content_and_leaves_no_temp_file() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("note.txt");
    atomic_write(&target, b"first").unwrap();
    atomic_write(&target, b"second").unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"second");
    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with('.'))
        .collect();
    assert!(
        leftovers.is_empty(),
        "temp files left behind: {leftovers:?}"
    );
}

#[test]
fn atomic_write_refuses_a_read_only_target() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("locked.txt");
    std::fs::write(&target, "original").unwrap();
    let mut permissions = std::fs::metadata(&target).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&target, permissions).unwrap();
    let error = atomic_write(&target, b"override").unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "original");
    assert_eq!(
        std::fs::read_dir(dir.path()).unwrap().count(),
        1,
        "read-only refusal must not leave a temp file"
    );
}

#[cfg(unix)]
#[test]
fn atomic_write_keeps_the_existing_file_mode() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("run.sh");
    std::fs::write(&target, b"#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755)).unwrap();
    atomic_write(&target, b"#!/bin/sh\necho hi\n").unwrap();
    assert_eq!(
        std::fs::metadata(&target).unwrap().permissions().mode() & 0o777,
        0o755,
        "rename-based write must not drop the executable bit"
    );
}

#[test]
fn preview_detects_growth_after_the_initial_size_check() {
    let mut small = std::io::Cursor::new(b"expanded".to_vec());
    let (bytes, truncated, size) = read_file_preview(&mut small, 1).unwrap();
    assert_eq!(bytes, b"expanded");
    assert!(!truncated);
    assert_eq!(size, 8);

    let mut large = std::io::Cursor::new(vec![b'x'; FILE_READ_MAX as usize + 1]);
    let (bytes, truncated, size) = read_file_preview(&mut large, 1).unwrap();
    assert_eq!(bytes.len(), FILE_READ_MAX as usize);
    assert!(truncated);
    assert_eq!(size, FILE_READ_MAX + 1);
}

#[test]
fn directory_truncation_requires_an_extra_visible_entry() {
    let workspace = tempfile::tempdir().unwrap();
    std::fs::create_dir(workspace.path().join("empty")).unwrap();
    std::fs::write(workspace.path().join(".hidden"), "ignored").unwrap();
    let mut entries = Vec::new();
    let mut truncated = false;
    walk_dir(workspace.path(), 0, 4, &mut entries, &mut truncated, 1);
    assert_eq!(entries.len(), 1);
    assert!(!truncated);

    std::fs::write(workspace.path().join("empty").join("visible"), "x").unwrap();
    let mut entries = Vec::new();
    let mut truncated = false;
    walk_dir(workspace.path(), 0, 4, &mut entries, &mut truncated, 1);
    assert_eq!(entries.len(), 1);
    assert!(truncated);
}

#[cfg(unix)]
#[test]
fn workspace_resolution_rejects_dangling_symlink() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("workspace");
    std::fs::create_dir(&workspace).unwrap();
    symlink(dir.path().join("outside"), workspace.join("link")).unwrap();
    assert!(resolve_under_workspace(&workspace, "link").is_err());
    assert!(resolve_under_workspace(&workspace, "link/child").is_err());
    assert!(resolve_under_workspace(&workspace, "new/child").is_ok());
}

#[test]
fn decoding_rejects_lossy_content_and_preserves_truncated_utf8_prefix() {
    assert_eq!(decode_file_content(b"a\xffb", false), (String::new(), true));
    let mut with_nul = vec![b'a'; 9000];
    with_nul.push(0);
    assert!(decode_file_content(&with_nul, false).1);
    assert_eq!(
        decode_file_content(b"hello\xe4\xb8", true),
        ("hello".into(), false)
    );
    assert!(decode_file_content(b"hello\xe4\xb8", false).1);
    assert!(decode_file_content(b"hello\xff", true).1);
}
