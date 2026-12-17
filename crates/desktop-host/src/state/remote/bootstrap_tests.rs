//! `bootstrap` 单元测试：验证安装脚本结构、POSIX 语法检查及错误消息。

use super::*;

#[test]
fn script_covers_platform_detect_download_and_install() {
    let script = script_with_accel(&DownloadAccelerationOptions::default());
    assert!(script.contains("ARCH-unknown-linux-gnu"));
    assert!(script.contains("apple-darwin"));
    assert!(script.contains("DMG_ARCH=arm64"));
    assert!(script.contains("unsupported arch"));
    assert!(script.contains(&format!("PIN_TAG=\"{}\"", upstream_submodule_tag())));
    assert!(script.contains("https://github.com/Asketisch/ZhuYe/releases/latest"));
    assert!(
        script
            .contains("https://github.com/Asketisch/ZhuYe/releases/latest/download/SHA256SUMS.txt")
    );
    assert!(script.contains("https://github.com/Asketisch/ZhuYe/releases/download/$TAG/$ASSET"));
    assert!(script.contains("zhuye-$VER-$TRIPLE.tar.gz"));
    assert!(script.contains("zhuye-$VER-$DMG_ARCH-apple-darwin.dmg"));
    assert!(
        script.contains(
            r#"for P in "https://gh-proxy.com/" "https://gh-proxy.org/" "__DIRECT__"; do"#
        )
    );
    assert!(script.contains(
        r#"for P in "https://gh-proxy.com/" "https://gh-proxy.org/" "__DIRECT__" "https://ghfast.top/"; do"#
    ));
    assert!(script.contains("tar -tzf"));
    assert!(script.contains("hdiutil attach"));
    assert!(script.contains("$HOME/.local/bin/zhuye"));
    assert!(script.contains("install -m 0755"));
    assert!(script.contains("--version"));
    assert!(script.contains("command -v curl"));
    assert!(script.contains("exit 7"));

    let direct = script_with_accel(&DownloadAccelerationOptions {
        mode: MirrorMode::DirectFirst,
        custom_mirror: None,
    });
    assert!(direct.contains(r#"for P in "__DIRECT__" "https://gh-proxy.com/""#));

    let sanitized = script_with_accel(&DownloadAccelerationOptions {
        mode: MirrorMode::CustomOnly,
        custom_mirror: Some("https://bad.example.com/$(rm -rf)".into()),
    });
    assert!(!sanitized.contains("$(rm"));
}

#[cfg(unix)]
#[test]
fn generated_script_passes_posix_sh_syntax_check() {
    let mut child = std::process::Command::new("sh")
        .arg("-n")
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write as _;
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(script_with_accel(&DownloadAccelerationOptions::default()).as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success());
}

#[test]
fn exit_messages_are_actionable() {
    assert!(exit_message(Some(4), "").contains("Linux / macOS"));
    assert!(exit_message(Some(5), "").contains("x86_64"));
    assert!(exit_message(Some(6), "").contains("GitHub"));
    assert!(exit_message(Some(7), "").contains("curl"));
    let generic = exit_message(Some(1), "curl: (22) 404");
    assert!(generic.contains("404") && generic.contains("手动"));
    assert!(exit_message(None, "").contains("异常终止"));
}
