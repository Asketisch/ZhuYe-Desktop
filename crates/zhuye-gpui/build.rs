//! 构建脚本：在 Windows MSVC 上为二进制链接目标嵌入 `comctl32 v6` 视觉样式、高分屏应用清单、应用图标与版本资源。

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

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

            #[cfg(target_os = "windows")]
            embed_windows_icon_and_version(root);
        }
    }
}

/// 在 Windows 宿主机构建时生成仅包含图标与版本信息的 `.rc` 并仅链接到 `zhuye-desktop` 主二进制。
///
/// 不在 `.rc` 中写入 `RT_MANIFEST`（由上方 `/MANIFEST:EMBED` 处理），也不包含 `#include <windows.h>`，
/// 以兼容 `x64` / `x86` / `arm64` 交叉资源编译；字符串保持纯 ASCII 避免不同区域设置下 `rc.exe` 代码页歧义。
#[cfg(target_os = "windows")]
fn embed_windows_icon_and_version(workspace_root: &std::path::Path) {
    let icon_path = workspace_root.join("assets").join("icons").join("icon.ico");
    if !icon_path.is_file() {
        panic!("缺少 Windows 图标文件: {}", icon_path.display());
    }
    println!("cargo:rerun-if-changed={}", icon_path.display());

    let out_dir = std::path::PathBuf::from(
        std::env::var_os("OUT_DIR").expect("Cargo 未提供 OUT_DIR 环境变量"),
    );
    let rc_path = out_dir.join("zhuye-desktop.rc");

    let major: u16 = std::env::var("CARGO_PKG_VERSION_MAJOR")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let minor: u16 = std::env::var("CARGO_PKG_VERSION_MINOR")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let patch: u16 = std::env::var("CARGO_PKG_VERSION_PATCH")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let pkg_version =
        std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| format!("{major}.{minor}.{patch}"));

    let icon_rc_path = icon_path.display().to_string().replace('\\', "/");
    let rc_content = format!(
        r#"1 ICON "{icon_rc_path}"

1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "CompanyName", "ZhuYe\0"
            VALUE "FileDescription", "ZhuYe Desktop\0"
            VALUE "FileVersion", "{pkg_version}\0"
            VALUE "InternalName", "zhuye-desktop\0"
            VALUE "OriginalFilename", "zhuye-desktop.exe\0"
            VALUE "ProductName", "ZhuYe\0"
            VALUE "ProductVersion", "{pkg_version}\0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
    );

    let existing = std::fs::read_to_string(&rc_path).ok();
    if existing.as_deref() != Some(rc_content.as_str()) {
        std::fs::write(&rc_path, rc_content)
            .unwrap_or_else(|err| panic!("写入 {} 失败: {err}", rc_path.display()));
    }

    embed_resource::compile_for(&rc_path, ["zhuye-desktop"], embed_resource::NONE)
        .manifest_required()
        .unwrap_or_else(|err| panic!("嵌入 Windows 图标与版本资源失败: {err}"));
}
