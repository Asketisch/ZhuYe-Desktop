//! CEF 运行时环境解析、macOS AppProtocol 注册、Settings 装配与异步 IPC 通信线程。

use std::path::{Path, PathBuf};
use std::sync::mpsc as std_mpsc;

use cef::{CefString, LogSeverity, Settings};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc as tokio_mpsc;
use zhuye_browser_ipc::{HostToSidecar, MAX_IPC_FRAME_BYTES, SidecarToHost, encode_ipc_message};

use super::pump::PumpScheduler;
use crate::cef_loader::cef_library_path;

/// 派生独立 Tokio 网络线程处理宿主长度前缀 TCP IPC 读写。
pub fn spawn_ipc_thread(
    addr: String,
    cmd_tx: std_mpsc::Sender<HostToSidecar>,
    mut ipc_rx: tokio_mpsc::Receiver<SidecarToHost>,
    pump: PumpScheduler,
) -> Result<std::thread::JoinHandle<()>, String> {
    std::thread::Builder::new()
        .name("zhuye-cef-ipc".into())
        .spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            rt.block_on(async move {
                let Ok(Ok(stream)) = tokio::time::timeout(
                    std::time::Duration::from_secs(3),
                    TcpStream::connect(&addr),
                )
                .await
                else {
                    let _ = cmd_tx.send(HostToSidecar::Shutdown);
                    pump.wake_now();
                    return;
                };
                let (mut r_half, mut w_half) = stream.into_split();
                let writer = async move {
                    while let Some(ev) = ipc_rx.recv().await {
                        if let Ok(bytes) = encode_ipc_message(&ev)
                            && w_half.write_all(&bytes).await.is_err()
                        {
                            break;
                        }
                    }
                    // 修复原因/依据：发送端关闭后显式 flush 确保错误/Ready 帧送达宿主。
                    let _ = w_half.flush().await;
                };
                let reader = async {
                    loop {
                        let mut len_buf = [0u8; 4];
                        if r_half.read_exact(&mut len_buf).await.is_err() {
                            break;
                        }
                        let len = u32::from_le_bytes(len_buf) as usize;
                        if len == 0 || len > MAX_IPC_FRAME_BYTES {
                            break;
                        }
                        let mut buf = vec![0u8; len];
                        if r_half.read_exact(&mut buf).await.is_err() {
                            break;
                        }
                        if let Ok(cmd) = serde_json::from_slice::<HostToSidecar>(&buf) {
                            let is_shutdown = matches!(cmd, HostToSidecar::Shutdown);
                            let send_err = cmd_tx.send(cmd).is_err();
                            pump.wake_now();
                            if send_err || is_shutdown {
                                break;
                            }
                        }
                    }
                };
                tokio::select! {
                    _ = reader => {
                        let _ = cmd_tx.send(HostToSidecar::Shutdown);
                        pump.wake_now();
                    }
                    _ = writer => {
                        let _ = cmd_tx.send(HostToSidecar::Shutdown);
                        pump.wake_now();
                    }
                }
            });
        })
        .map_err(|e| format!("启动 Sidecar IPC 线程失败: {e}"))
}

/// 定位 CEF Framework / 动态库根目录。
pub fn resolve_cef_dir(explicit: Option<&Path>) -> Result<PathBuf, String> {
    let exe = std::env::current_exe().ok();
    resolve_cef_dir_from(explicit, exe.as_deref())
}

/// 基于显式路径与可执行文件位置定位 CEF 运行时根目录（支持 macOS `Frameworks/` 与跨平台 `<exe_dir>/cef/` 子目录）。
pub(crate) fn resolve_cef_dir_from(
    explicit: Option<&Path>,
    exe: Option<&Path>,
) -> Result<PathBuf, String> {
    if let Some(d) = explicit.filter(|p| p.exists()) {
        return Ok(d.to_path_buf());
    }
    if let Some(dir) = exe.and_then(|p| p.parent()) {
        #[cfg(target_os = "macos")]
        if let Some(fw) = dir.parent().map(|p| p.join("Frameworks"))
            && cef_library_path(&fw).exists()
        {
            return Ok(fw);
        }
        let sub_cef = dir.join("cef");
        if cef_library_path(&sub_cef).exists() {
            return Ok(sub_cef);
        }
        if cef_library_path(dir).exists() {
            return Ok(dir.to_path_buf());
        }
    }
    Err("未定位到有效的 CEF 运行时目录（请确认内置 CEF 包完整或传入 --cef-dir）".to_string())
}

/// 动态加载 CEF（macOS）并验证 `cef_api_hash` 编译期 ABI 匹配。
pub fn load_and_verify_abi(explicit_dir: Option<&Path>) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;

        let path = explicit_dir
            .map(cef_library_path)
            .filter(|p| p.exists())
            .or_else(|| {
                std::env::current_exe().ok().and_then(|exe| {
                    let candidate = exe
                        .parent()?
                        .join("../Frameworks/Chromium Embedded Framework.framework/Chromium Embedded Framework");
                    candidate.exists().then_some(candidate)
                })
            })
            .ok_or_else(|| "无法定位 Chromium Embedded Framework 主动态库".to_string())?;
        let cstr = CString::new(path.as_os_str().as_bytes())
            .map_err(|_| "CEF 路径包含 NUL 字节".to_string())?;
        let ok = unsafe { cef::load_library(Some(&*cstr.as_ptr().cast())) };
        if ok != 1 {
            return Err(format!("cef_load_library 失败: {}", path.display()));
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = explicit_dir;

    let _ = cef::api_hash(cef::sys::CEF_API_VERSION_LAST, 0);
    Ok(())
}

/// 解析 macOS 嵌套 App Bundle 下 `framework_dir_path`、`browser_subprocess_path` 与 `main_bundle_path`。
#[cfg(target_os = "macos")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MacosBundlePaths {
    pub framework_dir: Option<PathBuf>,
    pub subprocess_bin: Option<PathBuf>,
    pub main_bundle: Option<PathBuf>,
}

/// 从 `cef_dir`（`Contents/Frameworks`）派生 macOS CEF Bundle 路径。
#[cfg(target_os = "macos")]
pub(crate) fn resolve_macos_bundle_paths(cef_dir: &Path) -> MacosBundlePaths {
    let fw = cef_dir.join("Chromium Embedded Framework.framework");
    let helper = cef_dir.join("ZhuyeBrowserHost Helper.app/Contents/MacOS/ZhuyeBrowserHost Helper");
    let main_bundle = cef_dir
        .parent()
        .filter(|c| c.file_name().and_then(|n| n.to_str()) == Some("Contents"))
        .and_then(|c| c.parent())
        .map(Path::to_path_buf);
    MacosBundlePaths {
        framework_dir: fw.exists().then_some(fw),
        subprocess_bin: helper.is_file().then_some(helper),
        main_bundle,
    }
}

/// 组装 windowless OSR 与多进程路径配置。
pub fn build_cef_settings(cef_dir: &Path, profile_dir: &Path, cdp_port: u16) -> Settings {
    let mut s = Settings {
        no_sandbox: 1,
        windowless_rendering_enabled: 1,
        external_message_pump: 1,
        root_cache_path: CefString::from(profile_dir.to_string_lossy().as_ref()),
        remote_debugging_port: cdp_port as i32,
        log_severity: LogSeverity::WARNING,
        ..Default::default()
    };
    #[cfg(target_os = "macos")]
    {
        let paths = resolve_macos_bundle_paths(cef_dir);
        if let Some(fw) = paths.framework_dir {
            s.framework_dir_path = CefString::from(fw.to_string_lossy().as_ref());
        }
        if let Some(helper) = paths.subprocess_bin {
            s.browser_subprocess_path = CefString::from(helper.to_string_lossy().as_ref());
        }
        if let Some(app_dir) = paths.main_bundle {
            s.main_bundle_path = CefString::from(app_dir.to_string_lossy().as_ref());
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        s.resources_dir_path = CefString::from(cef_dir.to_string_lossy().as_ref());
        let locales = cef_dir.join("locales");
        if locales.is_dir() {
            s.locales_dir_path = CefString::from(locales.to_string_lossy().as_ref());
        }
    }
    s
}

/// 申请一个临时可用的本地回环调试端口。
pub fn allocate_loopback_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .map_or(0, |a| a.port())
}

/// 写入或覆盖 `--profile-dir/DevToolsActivePort`（拒绝软链并经 `0o600` 临时文件原子替换）以供旁路发现。
pub fn ensure_devtools_active_port(profile_dir: &Path, port: u16) {
    if port == 0 {
        return;
    }
    if std::fs::symlink_metadata(profile_dir).is_ok_and(|m| m.file_type().is_symlink()) {
        return;
    }
    let path = profile_dir.join("DevToolsActivePort");
    if std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
        return;
    }
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    use std::io::Write;
    let nonce = RandomState::new().build_hasher().finish();
    let tmp = profile_dir.join(format!(
        ".DevToolsActivePort.{}.{nonce:x}.tmp",
        std::process::id()
    ));
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let Ok(mut file) = opts.open(&tmp) else {
        return;
    };
    let payload = format!("{port}\n/devtools/browser\n");
    if file.write_all(payload.as_bytes()).is_err() || file.sync_all().is_err() {
        drop(file);
        let _ = std::fs::remove_file(&tmp);
        return;
    }
    drop(file);
    if std::fs::rename(&tmp, &path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// macOS 必须注册实现 `CefAppProtocol` 的 `NSApplication` 子类。
#[cfg(target_os = "macos")]
pub fn ensure_macos_app_protocol() {
    use std::sync::atomic::{AtomicBool, Ordering};

    use cef::application_mac::{CefAppProtocol, CrAppControlProtocol, CrAppProtocol};
    use objc2::rc::Retained;
    use objc2::runtime::Bool;
    use objc2::{ClassType, define_class, msg_send};
    use objc2_app_kit::NSApplication;
    use objc2_foundation::NSObjectProtocol;

    static HANDLING_SEND_EVENT: AtomicBool = AtomicBool::new(false);

    define_class!(
        #[unsafe(super(NSApplication))]
        #[thread_kind = objc2::MainThreadOnly]
        #[name = "ZhuyeCefApplication"]
        struct ZhuyeCefApplication;

        unsafe impl NSObjectProtocol for ZhuyeCefApplication {}

        unsafe impl CrAppProtocol for ZhuyeCefApplication {
            #[unsafe(method(isHandlingSendEvent))]
            unsafe fn is_handling_send_event(&self) -> Bool {
                Bool::new(HANDLING_SEND_EVENT.load(Ordering::Relaxed))
            }
        }

        unsafe impl CrAppControlProtocol for ZhuyeCefApplication {
            #[unsafe(method(setHandlingSendEvent:))]
            unsafe fn set_handling_send_event(&self, handling_send_event: Bool) {
                HANDLING_SEND_EVENT.store(handling_send_event.as_bool(), Ordering::Relaxed);
            }
        }

        unsafe impl CefAppProtocol for ZhuyeCefApplication {}
    );

    let cls = ZhuyeCefApplication::class();
    let _app: Retained<NSApplication> = unsafe { msg_send![cls, sharedApplication] };
}

#[cfg(test)]
mod tests {
    use super::ensure_devtools_active_port;

    #[test]
    fn ensure_devtools_active_port_overwrites_stale_port() {
        let dir = std::env::temp_dir().join(format!("zhuye-cef-port-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("DevToolsActivePort");
        std::fs::write(&file, "11111\n/devtools/browser\n").unwrap();

        ensure_devtools_active_port(&dir, 62472);
        let content = std::fs::read_to_string(&file).unwrap();
        assert_eq!(content, "62472\n/devtools/browser\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ensure_devtools_active_port_skips_zero_port() {
        let dir = std::env::temp_dir().join(format!("zhuye-cef-port-zero-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        ensure_devtools_active_port(&dir, 0);
        assert!(!dir.join("DevToolsActivePort").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn resolve_cef_dir_and_settings_support_nested_macos_app_bundle() {
        let root =
            std::env::temp_dir().join(format!("zhuye-cef-nested-app-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let host_app = root.join("ZhuYe.app/Contents/Frameworks/ZhuyeBrowserHost.app");
        let exe = host_app.join("Contents/MacOS/zhuye-browser-host");
        let fw_dir = host_app.join("Contents/Frameworks");
        let cef_bin =
            fw_dir.join("Chromium Embedded Framework.framework/Chromium Embedded Framework");
        let helper_bin =
            fw_dir.join("ZhuyeBrowserHost Helper.app/Contents/MacOS/ZhuyeBrowserHost Helper");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::create_dir_all(cef_bin.parent().unwrap()).unwrap();
        std::fs::create_dir_all(helper_bin.parent().unwrap()).unwrap();
        std::fs::write(&exe, b"").unwrap();
        std::fs::write(&cef_bin, b"").unwrap();
        std::fs::write(&helper_bin, b"").unwrap();

        let resolved =
            super::resolve_cef_dir_from(None, Some(&exe)).expect("应命中嵌套 Frameworks");
        assert_eq!(resolved, fw_dir);

        // 单元测试进程未调用 cef_load_library，直接断言纯路径派生结构而非 C API CefString 构造。
        let paths = super::resolve_macos_bundle_paths(&resolved);
        assert_eq!(paths.main_bundle.as_deref(), Some(host_app.as_path()));
        assert_eq!(
            paths.framework_dir.as_deref(),
            Some(
                fw_dir
                    .join("Chromium Embedded Framework.framework")
                    .as_path()
            )
        );
        assert_eq!(paths.subprocess_bin.as_deref(), Some(helper_bin.as_path()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn resolve_cef_dir_supports_sibling_cef_subdirectory() {
        let root = std::env::temp_dir().join(format!("zhuye-cef-sub-dir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let exe = root.join("zhuye-browser-host");
        let cef_dir = root.join("cef");
        std::fs::create_dir_all(&cef_dir).unwrap();
        std::fs::write(&exe, b"").unwrap();
        std::fs::write(super::cef_library_path(&cef_dir), b"").unwrap();

        let resolved =
            super::resolve_cef_dir_from(None, Some(&exe)).expect("应命中 <exe_dir>/cef/");
        assert_eq!(resolved, cef_dir);
        let _ = std::fs::remove_dir_all(&root);
    }
}
