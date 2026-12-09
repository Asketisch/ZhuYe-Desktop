//! macOS 多进程 CEF Helper 子进程极简入口（打包为 `ZhuyeBrowserHost Helper*.app`）。

fn main() {
    #[cfg(feature = "cef-osr")]
    {
        #[cfg(target_os = "macos")]
        let _loader = std::env::current_exe().ok().map(|exe| {
            let loader = cef::library_loader::LibraryLoader::new(&exe, true);
            if !loader.load() {
                eprintln!("zhuye-browser-helper: 加载 Chromium Embedded Framework 失败");
            }
            loader
        });

        let _ = cef::api_hash(cef::sys::CEF_API_VERSION_LAST, 0);
        let args = cef::args::Args::new();
        let code = cef::execute_process(Some(args.as_main_args()), None, std::ptr::null_mut());
        std::process::exit(code.max(0));
    }
}
