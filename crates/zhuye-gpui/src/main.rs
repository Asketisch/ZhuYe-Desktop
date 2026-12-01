//! 烛夜（ZhuYe）纯 Rust GPUI 桌面应用二进制入口。

fn main() {
    let mut args = std::env::args().skip(1);
    if let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                println!(
                    "烛夜 ZhuYe v{}\n用法: zhuye-desktop [--help | --version]",
                    env!("CARGO_PKG_VERSION")
                );
                return;
            }
            "--version" | "-V" => {
                println!("zhuye-desktop {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            _ => {}
        }
    }
    zhuye_gpui::app::run();
}
