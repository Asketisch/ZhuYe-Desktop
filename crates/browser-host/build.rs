//! `browser-host` 构建脚本：为 Linux 目标注入 `$ORIGIN` rpath 以加载同目录 `libcef.so`。

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo::rustc-link-arg=-Wl,-rpath,$ORIGIN:$ORIGIN/cef");
    }
}
