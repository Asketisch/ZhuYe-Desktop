//! `services::download` 单元测试：验证含空格路径的 tar 软链解析与越界逃逸拦截。

use std::path::Path;

use super::archive::parse_symlink_from_tar_verbose;
use super::is_safe_symlink_target;

#[test]
fn parses_symlink_member_containing_spaces_without_truncation() {
    let full_member = "zhuye-browser-cef-0.1.0-macosarm64/ZhuyeBrowserHost.app/Contents/Frameworks/Chromium Embedded Framework.framework/Chromium Embedded Framework";
    let verbose = format!(
        "lrwxr-xr-x  0 runner staff       0 Dec 10 00:00 {full_member} -> Versions/Current/Chromium Embedded Framework"
    );
    let (member, target) =
        parse_symlink_from_tar_verbose(&verbose, &[full_member, "other/file"]).unwrap();
    assert_eq!(member, full_member);
    assert_eq!(target, "Versions/Current/Chromium Embedded Framework");
    assert!(is_safe_symlink_target(Path::new(member), Path::new(target)));
}

#[test]
fn rejects_escaping_symlink_with_spaces_in_path() {
    let full_member = "my dir/Chromium Embedded Framework.framework/escape";
    let verbose =
        format!("lrwxr-xr-x  0 user staff  0 Dec 10 00:00 {full_member} -> ../../../../etc/passwd");
    let (member, target) = parse_symlink_from_tar_verbose(&verbose, &[full_member]).unwrap();
    assert_eq!(member, full_member);
    assert!(!is_safe_symlink_target(
        Path::new(member),
        Path::new(target)
    ));
}

#[cfg(unix)]
#[test]
fn extracts_tar_with_spaces_and_internal_framework_symlinks() {
    use super::extract_tar_archive_safely;
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("src");
    let fw = src.join("Chromium Embedded Framework.framework");
    let ver_a = fw.join("Versions/A");
    std::fs::create_dir_all(&ver_a).unwrap();
    std::fs::write(ver_a.join("Chromium Embedded Framework"), b"cef-bin").unwrap();
    std::os::unix::fs::symlink("A", fw.join("Versions/Current")).unwrap();
    std::os::unix::fs::symlink(
        "Versions/Current/Chromium Embedded Framework",
        fw.join("Chromium Embedded Framework"),
    )
    .unwrap();
    // 测试包含空格目录与 `..` 但仍停留在根目录内的相对软链
    let sub_space = fw.join("Sub With Space");
    std::fs::create_dir_all(&sub_space).unwrap();
    std::os::unix::fs::symlink(
        "../Versions/A/Chromium Embedded Framework",
        sub_space.join("AliasLib"),
    )
    .unwrap();

    let archive = tmp.path().join("framework.tar.gz");
    let status = std::process::Command::new("tar")
        .arg("-czf")
        .arg(&archive)
        .arg("-C")
        .arg(&src)
        .arg(".")
        .status()
        .unwrap();
    assert!(status.success());

    let dest = tmp.path().join("out");
    std::fs::create_dir_all(&dest).unwrap();
    extract_tar_archive_safely(&archive, &dest)
        .expect("valid spaced framework symlinks should extract");
    assert!(
        dest.join("Chromium Embedded Framework.framework/Chromium Embedded Framework")
            .exists()
    );
}

#[tokio::test]
async fn download_verified_file_skips_html_proxy_error_and_fails_over() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/bad-proxy/skill.tar.gz"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/html; charset=utf-8")
                .set_body_string("<html><body>rate limited</body></html>"),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/direct/skill.tar.gz"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"\x1f\x8b\x08\x00ok".to_vec()))
        .mount(&server)
        .await;

    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("skill.tar.gz");
    let client = super::build_download_client().unwrap();
    let cands = vec![
        crate::domain::download_mirrors::MirrorCandidate {
            label: "gh-proxy.com".into(),
            url: format!("{}/bad-proxy/skill.tar.gz", server.uri()),
        },
        crate::domain::download_mirrors::MirrorCandidate {
            label: "GitHub 直连".into(),
            url: format!("{}/direct/skill.tar.gz", server.uri()),
        },
    ];
    let (used, _) = super::download_verified_file(&client, &cands, &dest, None, None, 100, None)
        .await
        .expect("遇到 HTTP 200 HTML 响应页时应自动故障转移至下一源");
    assert_eq!(used, "GitHub 直连");
    assert_eq!(std::fs::read(&dest).unwrap(), b"\x1f\x8b\x08\x00ok");
}
