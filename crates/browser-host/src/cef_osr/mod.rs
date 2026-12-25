//! 真实 CEF 离屏渲染（OSR）引擎入口、主消息泵与标签页控制调度（需启用 `cef-osr` 特性）。

pub mod devtools_bridge;
pub mod handlers;
pub mod input_bridge;
#[cfg(all(target_os = "macos", feature = "cef-osr"))]
pub mod mach_surface;
pub mod pump;
pub mod render_handler;
pub mod runtime_env;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc as std_mpsc};
use std::time::Duration;

use cef::rc::Rc as _;
use cef::{
    App, BrowserProcessHandler, BrowserSettings, CefString, CommandLine, ImplApp, ImplBrowser,
    ImplBrowserHost, ImplBrowserProcessHandler, ImplCommandLine, State, WindowInfo, WrapApp,
    WrapBrowserProcessHandler, browser_host_create_browser_sync, do_message_loop_work,
    execute_process, initialize, shutdown, wrap_app, wrap_browser_process_handler,
};
use serde_json::json;
use tokio::sync::mpsc as tokio_mpsc;
use zhuye_browser_ipc::{BrowserTabId, HostToSidecar, IPC_PROTOCOL_VERSION, SidecarToHost};

use self::devtools_bridge::{TabClientState, attach_devtools_observer, build_tab_client};
use self::input_bridge::dispatch_input_to_cef;
#[cfg(all(target_os = "macos", feature = "cef-osr"))]
use self::mach_surface::MachSurfaceClient;
use self::pump::PumpScheduler;
use self::render_handler::TabRenderShared;
use self::runtime_env::{
    allocate_loopback_port, build_cef_settings, ensure_devtools_active_port, load_and_verify_abi,
    resolve_cef_dir, spawn_ipc_thread,
};
use crate::cef_loader::probe_cef_library;
use crate::server::SidecarConfig;

struct ActiveCefTab {
    state: Arc<TabClientState>,
    render: Arc<TabRenderShared>,
}

wrap_browser_process_handler! {
    struct ZhuyeBrowserProcessHandler {
        pump: PumpScheduler,
    }

    impl BrowserProcessHandler {
        fn on_schedule_message_pump_work(&self, delay_ms: i64) {
            self.pump.schedule(delay_ms);
        }
    }
}

wrap_app! {
    struct ZhuyeCefApp {
        browser_handler: BrowserProcessHandler,
    }

    impl App {
        fn on_before_command_line_processing(
            &self,
            _process_type: Option<&CefString>,
            command_line: Option<&mut CommandLine>,
        ) {
            let Some(cmd) = command_line else { return };
            for switch in [
                "disable-background-timer-throttling",
                "disable-renderer-backgrounding",
                "enable-webgl",
                "ignore-gpu-blocklist",
                // 无头 OSR Sidecar 禁止弹出 Chromium Profile/首次运行/网页通知弹窗阻塞界面。
                "noerrdialogs",
                "no-first-run",
                "no-default-browser-check",
                "disable-notifications",
            ] {
                cmd.append_switch(Some(&CefString::from(switch)));
            }
            if cfg!(target_os = "macos") {
                cmd.append_switch(Some(&CefString::from("use-mock-keychain")));
            }
        }

        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(self.browser_handler.clone())
        }
    }
}

/// 若当前进程由 Chromium 作为 `--type=*` 子进程拉起，执行 CEF 子进程入口并返回其退出码。
pub fn maybe_run_subprocess() -> Option<i32> {
    if !std::env::args().any(|a| a.starts_with("--type=")) {
        return None;
    }
    let _ = load_and_verify_abi(None);
    let args = cef::args::Args::new();
    let mut app = ZhuyeCefApp::new(ZhuyeBrowserProcessHandler::new(PumpScheduler::new()));
    let code = execute_process(
        Some(args.as_main_args()),
        Some(&mut app),
        std::ptr::null_mut(),
    );
    Some(code.max(0))
}

/// 校验 CEF 动态库可加载且 `cef_api_hash` 与当前二进制编译期完全一致（CI `--self-check` 专用）。
///
/// 各阶段向 stderr 打进度标记（含已耗时）：Rosetta 翻译执行等慢路径被 CI
/// 看门狗截断时，日志能定位卡在哪一步 —— dlopen 探测 libcef 是首跑最慢的一步。
pub fn self_check_cef_runtime(cef_dir: Option<&Path>) -> Result<String, String> {
    let started = std::time::Instant::now();
    let mark = |stage: &str| {
        eprintln!(
            "self-check [{:4.1}s] {stage}",
            started.elapsed().as_secs_f32()
        );
    };
    let dir = resolve_cef_dir(cef_dir)?;
    mark("解析 CEF 目录完成");
    let probe = probe_cef_library(&dir)?;
    mark(&format!(
        "动态库 dlopen 完成 major={:?}",
        probe.major_version
    ));
    load_and_verify_abi(Some(&dir))?;
    mark("cef_api_hash ABI 校验完成");
    Ok(format!(
        "cef-osr ready: lib={} major={:?} init_sym={}",
        probe.library_path.display(),
        probe.major_version,
        probe.initialize_symbol_present
    ))
}

/// 在 OS 主线程运行真实 CEF OSR 消息泵，并在独立 Tokio 线程收发宿主 IPC 帧。
pub fn run_cef_sidecar(cfg: SidecarConfig) -> Result<(), String> {
    let cef_dir = resolve_cef_dir(cfg.cef_dir.as_deref())?;
    let probe = probe_cef_library(&cef_dir)?;
    load_and_verify_abi(Some(&cef_dir))?;

    #[cfg(target_os = "macos")]
    runtime_env::ensure_macos_app_protocol();

    let pump = PumpScheduler::new();
    let (cmd_tx, cmd_rx) = std_mpsc::channel::<HostToSidecar>();
    let (ipc_tx, ipc_rx) = tokio_mpsc::channel::<SidecarToHost>(512);
    let ipc_thread = spawn_ipc_thread(cfg.connect_addr.clone(), cmd_tx, ipc_rx, pump.clone())?;

    let cdp_port = allocate_loopback_port();
    let profile_dir = match cfg.profile_dir.clone() {
        Some(dir) => {
            let _ = std::fs::create_dir_all(&dir);
            dir
        }
        None => create_private_temp_dir("zhuye-cef-profile")?,
    };

    let settings = build_cef_settings(&cef_dir, &profile_dir, cdp_port);
    let args = cef::args::Args::new();
    let mut app = ZhuyeCefApp::new(ZhuyeBrowserProcessHandler::new(pump.clone()));
    if initialize(
        Some(args.as_main_args()),
        Some(&settings),
        Some(&mut app),
        std::ptr::null_mut(),
    ) == 0
    {
        let _ = ipc_tx.try_send(SidecarToHost::Error {
            tab_id: None,
            message: "cef::initialize 返回 0，CEF 主进程初始化失败".to_string(),
        });
        // 修复原因/依据：丢弃发送端并等待 IPC 线程刷出 Error 帧后再退出，避免宿主只收到断链。
        drop(ipc_tx);
        let _ = ipc_thread.join();
        return Err("cef::initialize 返回失败".to_string());
    }

    ensure_devtools_active_port(&profile_dir, cdp_port);
    let engine_version = probe
        .major_version
        .map(|v| format!("cef-osr-{v}"))
        .or_else(|| Some("cef-osr".to_string()));
    let auth_token = std::env::var("ZHUYE_SIDECAR_TOKEN")
        .ok()
        .filter(|s| !s.is_empty());
    let _ = ipc_tx.try_send(SidecarToHost::Ready {
        protocol_version: IPC_PROTOCOL_VERSION,
        cef_active: true,
        cdp_port: Some(cdp_port),
        cdp_ws_path: Some("/devtools/browser".to_string()),
        engine_version,
        auth_token,
    });

    let mut tabs: HashMap<BrowserTabId, ActiveCefTab> = HashMap::new();
    let dl_root = create_private_temp_dir("zhuye-downloads")?;
    #[cfg(target_os = "macos")]
    let mach_client = MachSurfaceClient::from_env(cfg.surf_service.as_deref()).map(Arc::new);
    let download_dir = Arc::new(Mutex::new(dl_root));
    let mut running = true;

    while running {
        while let Ok(cmd) = cmd_rx.try_recv() {
            if !handle_cef_command(
                cmd,
                &mut tabs,
                &download_dir,
                &ipc_tx,
                #[cfg(target_os = "macos")]
                mach_client.as_ref(),
            ) {
                running = false;
                break;
            }
        }
        do_message_loop_work();
        if !running {
            break;
        }
        // 事件驱动外部消息泵：有调度或 IPC 入站时 0ms 唤醒，空闲自动休眠。
        let max_idle = if tabs.is_empty() {
            Duration::from_millis(33)
        } else {
            Duration::from_millis(16)
        };
        pump.wait_next(max_idle);
    }
    pump.close();

    for (_, tab) in tabs.drain() {
        if let Ok(g) = tab.state.browser.lock()
            && let Some(b) = g.as_ref()
            && let Some(host) = b.host()
        {
            host.close_browser(1);
        }
    }
    for _ in 0..8 {
        do_message_loop_work();
        std::thread::sleep(Duration::from_millis(10));
    }
    shutdown();
    Ok(())
}

fn create_private_temp_dir(prefix: &str) -> Result<PathBuf, String> {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    use std::time::{SystemTime, UNIX_EPOCH};

    let base = std::env::temp_dir();
    for _ in 0..8 {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let nonce = RandomState::new().build_hasher().finish();
        let dir = base.join(format!(
            "{prefix}-{}-{nanos:x}-{nonce:x}",
            std::process::id()
        ));
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.create(&dir) {
            Ok(()) => return Ok(dir),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(format!("创建私有临时目录失败 ({prefix}): {err}")),
        }
    }
    Err(format!("创建私有临时目录重试耗尽 ({prefix})"))
}

fn target_windowless_fps() -> i32 {
    std::env::var("ZHUYE_CEF_FPS")
        .ok()
        .and_then(|v| v.trim().parse::<i32>().ok())
        .unwrap_or(120)
        .clamp(1, 240)
}

fn handle_cef_command(
    cmd: HostToSidecar,
    tabs: &mut HashMap<BrowserTabId, ActiveCefTab>,
    download_dir: &Arc<Mutex<PathBuf>>,
    ipc_tx: &tokio_mpsc::Sender<SidecarToHost>,
    #[cfg(target_os = "macos")] mach_client: Option<&Arc<MachSurfaceClient>>,
) -> bool {
    match cmd {
        HostToSidecar::CreateTab {
            tab_id,
            initial_url,
            width,
            height,
            scale_factor,
            shm_path,
            tab_slot,
        } => {
            // 修复原因/依据：重复 tab_id 创建前先关闭旧浏览器并释放旧 Mach 槽位，防止句柄泄漏。
            if let Some(old_tab) = tabs.remove(&tab_id) {
                #[cfg(target_os = "macos")]
                if let (Some(slot), Some(client)) = (old_tab.render.tab_slot(), mach_client) {
                    client.remove_tab_slot(slot);
                }
                if let Ok(g) = old_tab.state.browser.lock()
                    && let Some(b) = g.as_ref()
                    && let Some(host) = b.host()
                {
                    host.close_browser(1);
                }
            }
            let url = initial_url.unwrap_or_else(|| "about:blank".to_string());
            let render = TabRenderShared::new(
                tab_id.clone(),
                width,
                height,
                scale_factor,
                shm_path,
                tab_slot,
                ipc_tx.clone(),
            );
            #[cfg(target_os = "macos")]
            if let Some(client) = mach_client {
                render.set_mach_client(Arc::clone(client));
            }
            let state = TabClientState::new(
                tab_id.clone(),
                url.clone(),
                ipc_tx.clone(),
                Arc::clone(download_dir),
                Arc::clone(&render),
            );
            let mut client = build_tab_client(Arc::clone(&state));
            #[cfg(target_os = "linux")]
            let window_parent = 0;
            #[cfg(target_os = "windows")]
            let window_parent = cef::sys::HWND(std::ptr::null_mut());
            #[cfg(target_os = "macos")]
            let window_parent = std::ptr::null_mut();
            let mut win = WindowInfo::default().set_as_windowless(window_parent);
            if cfg!(target_os = "macos") {
                win.shared_texture_enabled = 1;
            }
            let b_settings = BrowserSettings {
                windowless_frame_rate: target_windowless_fps(),
                webgl: State::ENABLED,
                local_storage: State::ENABLED,
                ..Default::default()
            };
            let cef_url = CefString::from(url.as_str());
            if let Some(browser) = browser_host_create_browser_sync(
                Some(&win),
                Some(&mut client),
                Some(&cef_url),
                Some(&b_settings),
                None,
                None,
            ) {
                if let Ok(mut g) = state.browser.lock()
                    && g.is_none()
                {
                    *g = Some(browser.clone());
                }
                let needs_attach = match state.dev_tools_reg.lock() {
                    Ok(guard) => guard.is_none(),
                    Err(poisoned) => poisoned.into_inner().is_none(),
                };
                if needs_attach && let Some(host) = browser.host() {
                    attach_devtools_observer(&state, &host);
                }
                tabs.insert(tab_id, ActiveCefTab { state, render });
            } else {
                #[cfg(target_os = "macos")]
                if let (Some(slot), Some(client)) = (render.tab_slot(), mach_client) {
                    client.remove_tab_slot(slot);
                }
                let _ = ipc_tx.try_send(SidecarToHost::Error {
                    tab_id: Some(tab_id),
                    message: "CEF 创建浏览器标签页失败".to_string(),
                });
            }
        }
        HostToSidecar::CloseTab { tab_id } => {
            if let Some(tab) = tabs.remove(&tab_id) {
                #[cfg(target_os = "macos")]
                if let (Some(slot), Some(client)) = (tab.render.tab_slot(), mach_client) {
                    client.remove_tab_slot(slot);
                }
                if let Ok(g) = tab.state.browser.lock()
                    && let Some(b) = g.as_ref()
                    && let Some(host) = b.host()
                {
                    host.close_browser(1);
                }
            }
        }
        HostToSidecar::SetVisible { tab_id, visible } => {
            if let Some(tab) = tabs.get(&tab_id)
                && let Ok(g) = tab.state.browser.lock()
                && let Some(b) = g.as_ref()
                && let Some(host) = b.host()
            {
                host.was_hidden(if visible { 0 } else { 1 });
            }
        }
        HostToSidecar::Resize {
            tab_id,
            width,
            height,
            scale_factor,
        } => {
            if let Some(tab) = tabs.get(&tab_id) {
                tab.render.set_metrics(width, height, scale_factor);
                if let Ok(g) = tab.state.browser.lock()
                    && let Some(b) = g.as_ref()
                    && let Some(host) = b.host()
                {
                    host.notify_screen_info_changed();
                    host.was_resized();
                }
            }
        }
        HostToSidecar::Input { tab_id, payload } => {
            if let Some(tab) = tabs.get(&tab_id)
                && let Ok(g) = tab.state.browser.lock()
                && let Some(b) = g.as_ref()
                && let Some(host) = b.host()
            {
                dispatch_input_to_cef(&host, &payload, &tab.render);
            }
        }
        HostToSidecar::CdpRequest {
            tab_id,
            session_id,
            request_id,
            method,
            params,
        } => {
            if let Some(tab) = tabs.get(&tab_id)
                && let Ok(g) = tab.state.browser.lock()
                && let Some(b) = g.as_ref()
                && let Some(host) = b.host()
            {
                let mut pkt = json!({
                    "id": request_id,
                    "method": method,
                    "params": params,
                });
                if let Some(sid) = session_id {
                    pkt["sessionId"] = json!(sid);
                }
                if host.send_dev_tools_message(Some(pkt.to_string().as_bytes())) == 0 {
                    let _ = ipc_tx.try_send(SidecarToHost::CdpResponse {
                        tab_id,
                        request_id,
                        result: None,
                        error: Some("CEF send_dev_tools_message 投递失败".to_string()),
                    });
                }
            } else {
                let _ = ipc_tx.try_send(SidecarToHost::CdpResponse {
                    tab_id,
                    request_id,
                    result: None,
                    error: Some("目标 CEF 标签页尚未就绪".to_string()),
                });
            }
        }
        HostToSidecar::SetDownloadDir { dir } => {
            if let Ok(mut g) = download_dir.lock() {
                *g = PathBuf::from(dir);
            }
        }
        HostToSidecar::Ping { seq } => {
            let _ = ipc_tx.try_send(SidecarToHost::Pong { seq });
        }
        HostToSidecar::Shutdown => return false,
    }
    true
}
