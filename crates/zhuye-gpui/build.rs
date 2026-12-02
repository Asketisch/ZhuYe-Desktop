//! 构建脚本：在 Windows MSVC 上为二进制链接目标嵌入 `comctl32 v6` 视觉样式与高分屏应用清单。

fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os == "windows" && target_env == "msvc" {
        let Some(manifest_dir) = std::env::var_os("CARGO_MANIFEST_DIR") else {
            return;
        };
        if let Some(root) = std::path::Path::new(&manifest_dir)
            .parent()
            .and_then(|p| p.parent())
        {
            let manifest = root.join("assets").join("windows").join("app-manifest.xml");
            if manifest.is_file() {
                println!("cargo:rerun-if-changed={}", manifest.display());
                println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
                println!(
                    "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
                    manifest.display()
                );
            }
        }
    }
}
