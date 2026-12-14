//! `runtime_manifest` 单元测试：校验应用包内置 CEF 与 Sidecar 发现、元数据读取与状态构造。

use super::*;

#[test]
fn detects_bundled_layout_without_external_zhuye_home() {
    let tmp = tempfile::tempdir().unwrap();

    #[cfg(target_os = "macos")]
    let (exe_path, sidecar_path, cef_dir, meta_dir) = {
        let app = tmp.path().join("ZhuYe.app/Contents");
        let exe = app.join("MacOS/zhuye-desktop");
        let host = app.join("Frameworks/ZhuyeBrowserHost.app/Contents");
        let sidecar = host.join("MacOS/zhuye-browser-host");
        let cef = host.join("Frameworks");
        let res = host.join("Resources");
        (exe, sidecar, cef, res)
    };
    #[cfg(target_os = "windows")]
    let (exe_path, sidecar_path, cef_dir, meta_dir) = {
        let root = tmp.path().join("ZhuYe");
        let exe = root.join("zhuye-desktop.exe");
        let sidecar = root.join("zhuye-browser-host.exe");
        let cef = root.join("cef");
        (exe, sidecar, cef.clone(), cef)
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let (exe_path, sidecar_path, cef_dir, meta_dir) = {
        let root = tmp.path().join("usr/bin");
        let exe = root.join("zhuye-desktop");
        let sidecar = root.join("zhuye-browser-host");
        let cef = root.join("cef");
        (exe, sidecar, cef.clone(), cef)
    };

    std::fs::create_dir_all(exe_path.parent().unwrap()).unwrap();
    std::fs::write(&exe_path, b"app").unwrap();
    std::fs::create_dir_all(sidecar_path.parent().unwrap()).unwrap();
    std::fs::write(&sidecar_path, b"sidecar").unwrap();
    std::fs::create_dir_all(&cef_dir).unwrap();
    #[cfg(target_os = "macos")]
    std::fs::create_dir_all(cef_dir.join("Chromium Embedded Framework.framework")).unwrap();
    #[cfg(target_os = "windows")]
    std::fs::write(cef_dir.join("libcef.dll"), b"").unwrap();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    std::fs::write(cef_dir.join("libcef.so"), b"").unwrap();

    std::fs::create_dir_all(&meta_dir).unwrap();
    let meta = InstalledRuntimeMeta {
        release_version: "0.1.0".into(),
        cef_version: PINNED_CEF_VERSION.into(),
        ipc_protocol_version: IPC_PROTOCOL_VERSION,
        platform: "test".into(),
        source: "built-in".into(),
        sidecar_rel_path: "zhuye-browser-host".into(),
        cef_rel_path: "cef".into(),
        cef_osr: true,
    };
    std::fs::write(
        meta_dir.join(RUNTIME_META_FILENAME),
        serde_json::to_string_pretty(&meta).unwrap(),
    )
    .unwrap();

    let status = detect_cef_runtime_status(Some(&exe_path), None, false);
    assert!(status.installed);
    assert!(status.sidecar_available);
    assert!(status.bundled);
    assert!(status.cef_osr_enabled);
    assert_eq!(status.runtime_dir.as_deref(), Some(cef_dir.as_path()));
    assert_eq!(status.sidecar_path.as_deref(), Some(sidecar_path.as_path()));
    assert_eq!(status.installed_release_version.as_deref(), Some("0.1.0"));
}

#[test]
fn detects_dev_cargo_target_build_sdk_alongside_sidecar() {
    let tmp = tempfile::tempdir().unwrap();
    let target_dir = tmp.path().join("target/debug");
    let exe = target_dir.join("zhuye-desktop");
    let sidecar_name = if cfg!(windows) {
        "zhuye-browser-host.exe"
    } else {
        "zhuye-browser-host"
    };
    let sidecar = target_dir.join(sidecar_name);
    let cef_out = target_dir.join("build/cef-dll-sys-abc/out/cef_platform");

    std::fs::create_dir_all(&cef_out).unwrap();
    std::fs::write(&exe, b"app").unwrap();
    std::fs::write(&sidecar, b"sidecar").unwrap();
    #[cfg(target_os = "macos")]
    std::fs::create_dir_all(cef_out.join("Chromium Embedded Framework.framework")).unwrap();
    #[cfg(target_os = "windows")]
    std::fs::write(cef_out.join("libcef.dll"), b"").unwrap();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    std::fs::write(cef_out.join("libcef.so"), b"").unwrap();

    let status = detect_cef_runtime_status(Some(&exe), None, false);
    assert!(status.installed);
    assert!(status.sidecar_available);
    assert!(!status.bundled);
    assert!(status.cef_osr_enabled);
    assert_eq!(status.runtime_dir.as_deref(), Some(cef_out.as_path()));
}

#[test]
fn detects_dev_cargo_v2_target_build_sdk_alongside_sidecar() {
    let tmp = tempfile::tempdir().unwrap();
    let target_dir = tmp.path().join("target/debug");
    let exe = target_dir.join("zhuye-desktop");
    let sidecar_name = if cfg!(windows) {
        "zhuye-browser-host.exe"
    } else {
        "zhuye-browser-host"
    };
    let sidecar = target_dir.join(sidecar_name);
    let cef_out = target_dir.join("build/cef-dll-sys/1da6a45b38b97c6c/out/cef_platform");

    std::fs::create_dir_all(&cef_out).unwrap();
    std::fs::write(&exe, b"app").unwrap();
    std::fs::write(&sidecar, b"sidecar").unwrap();
    #[cfg(target_os = "macos")]
    std::fs::create_dir_all(cef_out.join("Chromium Embedded Framework.framework")).unwrap();
    #[cfg(target_os = "windows")]
    std::fs::write(cef_out.join("libcef.dll"), b"").unwrap();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    std::fs::write(cef_out.join("libcef.so"), b"").unwrap();

    let status = detect_cef_runtime_status(Some(&exe), None, false);
    assert!(status.installed);
    assert!(status.sidecar_available);
    assert!(!status.bundled);
    assert!(status.cef_osr_enabled);
    assert_eq!(status.runtime_dir.as_deref(), Some(cef_out.as_path()));
}

#[test]
fn reports_uninstalled_cleanly_when_no_bundle_present() {
    let tmp = tempfile::tempdir().unwrap();
    let exe = tmp.path().join("bin/zhuye-desktop");
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::write(&exe, b"app").unwrap();

    let status = detect_cef_runtime_status(Some(&exe), None, false);
    assert!(!status.installed);
    assert!(!status.sidecar_available);
    assert!(!status.bundled);
    assert!(!status.cef_osr_enabled);
}
