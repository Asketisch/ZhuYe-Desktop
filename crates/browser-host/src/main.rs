//! `zhuye-browser-host` Sidecar 进程入口（支持标准桥接、测试图案与 `--features cef-osr` 真实渲染）。

// Windows 非 debug 构建启用 GUI 子系统，避免主进程或 CEF GPU/Renderer 子进程闪出控制台黑窗。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

use std::path::PathBuf;

use zhuye_browser_host::server::{SidecarConfig, run_sidecar_client};

enum RunMode {
    Run(SidecarConfig),
    SelfCheck { cef_dir: Option<PathBuf> },
}

fn parse_args() -> Result<RunMode, String> {
    let mut args = std::env::args().skip(1);
    let mut connect_addr = None;
    let mut cef_dir = None;
    let mut profile_dir = None;
    let mut surf_service = None;
    let mut self_check = false;
    let mut test_pattern = std::env::var("ZHUYE_SIDECAR_TEST_PATTERN").as_deref() == Ok("1");

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--connect" => {
                connect_addr = args.next();
            }
            "--cef-dir" => {
                cef_dir = args.next().map(PathBuf::from);
            }
            "--profile-dir" => {
                profile_dir = args.next().map(PathBuf::from);
            }
            "--surf-service" => {
                surf_service = args.next();
            }
            "--test-pattern" => {
                test_pattern = true;
            }
            "--self-check" => {
                self_check = true;
            }
            _ => {}
        }
    }

    if self_check {
        return Ok(RunMode::SelfCheck { cef_dir });
    }
    let connect_addr = connect_addr.ok_or_else(|| "缺少 --connect <ip:port> 参数".to_string())?;
    Ok(RunMode::Run(SidecarConfig {
        connect_addr,
        cef_dir,
        profile_dir,
        surf_service,
        test_pattern,
    }))
}

fn run_self_check(cef_dir: Option<&PathBuf>) -> Result<(), String> {
    #[cfg(feature = "cef-osr")]
    {
        let summary =
            zhuye_browser_host::cef_osr::self_check_cef_runtime(cef_dir.map(PathBuf::as_path))?;
        println!("{summary}");
        Ok(())
    }
    #[cfg(not(feature = "cef-osr"))]
    {
        if let Some(dir) = cef_dir {
            let probe = zhuye_browser_host::cef_loader::probe_cef_library(dir)?;
            println!(
                "sidecar-probe-only: lib={} major={:?} init_sym={}",
                probe.library_path.display(),
                probe.major_version,
                probe.initialize_symbol_present
            );
        } else {
            println!("sidecar-probe-only: compiled without cef-osr feature");
        }
        Ok(())
    }
}

fn main() {
    #[cfg(feature = "cef-osr")]
    if let Some(code) = zhuye_browser_host::cef_osr::maybe_run_subprocess() {
        std::process::exit(code);
    }

    let mode = match parse_args() {
        Ok(m) => m,
        Err(err) => {
            eprintln!("zhuye-browser-host 参数错误: {err}");
            std::process::exit(2);
        }
    };

    match mode {
        RunMode::SelfCheck { cef_dir } => {
            if let Err(err) = run_self_check(cef_dir.as_ref()) {
                eprintln!("zhuye-browser-host 自检失败: {err}");
                std::process::exit(1);
            }
        }
        RunMode::Run(cfg) => {
            #[cfg(feature = "cef-osr")]
            if !cfg.test_pattern {
                if let Err(err) = zhuye_browser_host::cef_osr::run_cef_sidecar(cfg) {
                    tracing::error!(target: "zhuye_browser_host", %err, "CEF Sidecar 运行失败");
                    std::process::exit(1);
                }
                return;
            }
            let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                std::process::exit(1);
            };
            if let Err(err) = rt.block_on(run_sidecar_client(cfg)) {
                tracing::error!(target: "zhuye_browser_host", %err, "Sidecar 运行失败");
                std::process::exit(1);
            }
        }
    }
}
