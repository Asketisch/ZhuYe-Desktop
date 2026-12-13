//! 烛夜（ZhuYe）纯 Rust GPUI 桌面应用二进制入口。

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() {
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
