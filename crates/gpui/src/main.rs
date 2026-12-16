//! 烛夜（ZhuYe）纯 Rust GPUI 桌面应用二进制入口。

// Windows Release/release-fast 构建采用 GUI 子系统，避免打开应用时先弹出控制台黑窗；
// 开发期 debug 构建保留控制台以方便查看本地日志。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() {
    // Windows 单文件便携版缺少同目录 `zhuye-ssh-askpass.exe` 时的自举认证入口：
    // 仅在由 `AskpassGuard` 显式设置环境变量且作为 `SSH_ASKPASS` 拉起时输出口令后立即退出。
    if std::env::var_os("ZHUYE_ASKPASS_SELF").is_some() {
        let code = match std::env::var("ZHUYE_SSH_ASKPASS_SECRET") {
            Ok(secret) => {
                use std::io::Write;
                let clean = secret.trim_end_matches(['\r', '\n']);
                let mut out = std::io::stdout().lock();
                if writeln!(out, "{clean}").is_ok() && out.flush().is_ok() {
                    0
                } else {
                    1
                }
            }
            Err(_) => 1,
        };
        std::process::exit(code);
    }
    let mut args = std::env::args().skip(1);
    if let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                println!(
                    "烛夜 ZhuYe v{}\n用法: zhuye-desktop [--help | --version | --mcp-code-search]",
                    env!("CARGO_PKG_VERSION")
                );
                return;
            }
            "--version" | "-V" => {
                println!("zhuye-desktop {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "--mcp-code-search" => {
                std::process::exit(
                    zhuye_desktop_host::services::plugins::run_code_search_stdio_shim(),
                );
            }
            _ => {}
        }
    }
    zhuye_gpui::app::run();
}
