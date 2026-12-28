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

#[test]
fn parse_content_range_validates_unit_bounds_and_total() {
    assert_eq!(
        super::parse_content_range("bytes 10-19/100"),
        Some((10, Some(100)))
    );
    assert_eq!(super::parse_content_range("BYTES 0-0/*"), Some((0, None)));
    assert!(super::parse_content_range("items 0-5/10").is_none());
    assert!(super::parse_content_range("bytes 10-5/100").is_none());
    assert!(super::parse_content_range("bytes 0-10/10").is_none());
    assert!(super::parse_content_range("invalid").is_none());
}

#[tokio::test]
async fn download_without_sha_forbids_part_resume_and_cleans_part_on_failure() {
    use wiremock::matchers::{header_exists, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let server = MockServer::start().await;
    // 若客户端错误携带 Range 头，mock 会返回 400。
    Mock::given(method("GET"))
        .and(path("/no-sha.bin"))
        .and(header_exists("range"))
        .respond_with(ResponseTemplate::new(400))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/no-sha.bin"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"fresh-payload".to_vec()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/fail.bin"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;

    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("no-sha.bin");
    let part = super::part_file_path(&dest);
    std::fs::write(&part, b"poisoned-prefix").unwrap();
    let client = super::build_download_client().unwrap();

    let cands_ok = vec![crate::domain::download_mirrors::MirrorCandidate {
        label: "direct".into(),
        url: format!("{}/no-sha.bin", server.uri()),
    }];
    super::download_verified_file(&client, &cands_ok, &dest, None, None, 100, None)
        .await
        .expect("无预期 SHA-256 时应丢弃旧 .part 并全量重下");
    assert_eq!(std::fs::read(&dest).unwrap(), b"fresh-payload");

    let dest_fail = tmp.path().join("fail.bin");
    let part_fail = super::part_file_path(&dest_fail);
    std::fs::write(&part_fail, b"stale").unwrap();
    let cands_fail = vec![crate::domain::download_mirrors::MirrorCandidate {
        label: "bad".into(),
        url: format!("{}/fail.bin", server.uri()),
    }];
    assert!(
        super::download_verified_file(&client, &cands_fail, &dest_fail, None, None, 100, None)
            .await
            .is_err()
    );
    assert!(!part_fail.exists(), "无预期校验失败时必须删除 .part");
}

#[tokio::test]
async fn download_with_sha_rejects_mismatched_content_range_and_exceeded_size() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/bad-range.bin"))
        .respond_with(
            ResponseTemplate::new(206)
                .insert_header("content-range", "bytes 0-3/10")
                .set_body_bytes(b"abcd".to_vec()),
        )
        .mount(&server)
        .await;

    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("bad-range.bin");
    let part = super::part_file_path(&dest);
    std::fs::write(&part, b"12345").unwrap();
    let client = super::build_download_client().unwrap();
    let cands = vec![crate::domain::download_mirrors::MirrorCandidate {
        label: "mirror".into(),
        url: format!("{}/bad-range.bin", server.uri()),
    }];
    let err = super::download_verified_file(
        &client,
        &cands,
        &dest,
        Some("0000000000000000000000000000000000000000000000000000000000000000"),
        Some(10),
        100,
        None,
    )
    .await
    .expect_err("Content-Range 起始偏移不匹配时必须拒绝续传");
    assert!(err.contains("Content-Range"));
    assert!(!part.exists(), "Content-Range 非法时必须清理损坏的 .part");

    let oversized_err = super::download_verified_file(
        &client,
        &cands,
        &dest,
        None,
        Some(super::MAX_DOWNLOAD_BYTES + 1),
        100,
        None,
    )
    .await
    .expect_err("超过硬上限的 expected_size_bytes 应立即拒绝");
    assert!(oversized_err.contains("硬上限"));
}

#[test]
fn enforce_unzip_size_limits_ignores_summary_and_enforces_members() {
    let ok_output = b"Archive:  demo.zip\nZip file size: 999999999 bytes, number of entries: 1\n-rw-r--r--  3.0 unx     1024 tx defN 26-Dec-28 00:00 bin/demo\n1 file, 1024 bytes uncompressed\n";
    super::helpers::enforce_unzip_size_limits(ok_output)
        .expect("摘要行的 Zip file size 不得误触发单文件上限");

    let bomb_output = b"-rw-r--r--  3.0 unx 300000000 tx defN 26-Dec-28 00:00 big.bin\n";
    assert!(
        super::helpers::enforce_unzip_size_limits(bomb_output).is_err(),
        "超出单文件上限的成员行仍必须被拒绝"
    );
}

#[test]
fn tar_verbose_rejects_ambiguous_arrow_and_oversized_entries() {
    let entries = ["link"];
    assert!(
        super::archive::parse_symlink_from_tar_verbose(
            "lrwxr-xr-x user/group 0 2026-01-01 00:00 link -> ../../etc/foo -> bar",
            &entries
        )
        .is_none(),
        "目标中夹带第二个 ' -> ' 的软链行必须拒绝解析"
    );
    let ok = super::archive::parse_symlink_from_tar_verbose(
        "lrwxr-xr-x user/group 0 2026-01-01 00:00 link -> ../safe",
        &entries,
    );
    assert_eq!(ok, Some(("link", "../safe")));

    let gnu_bomb = b"-rw-r--r-- root/root 300000000 2026-01-01 00:00 big.bin\n";
    let bsd_bomb = b"-rw-r--r--  0 root root 300000000 Jan  1 00:00 big.bin\n";
    assert!(super::helpers::enforce_tar_verbose_size_limits(gnu_bomb).is_err());
    assert!(super::helpers::enforce_tar_verbose_size_limits(bsd_bomb).is_err());
    let gnu_ok = b"-rw-r--r-- root/root 1024 2026-01-01 00:00 ok.bin\n";
    assert!(super::helpers::enforce_tar_verbose_size_limits(gnu_ok).is_ok());
}

#[test]
fn symlink_chain_crossing_detection_blocks_escape() {
    let mut seen = std::collections::HashSet::new();
    seen.insert(std::path::PathBuf::from("a/b/c/s1"));
    assert!(super::helpers::symlink_target_crosses_symlink(
        std::path::Path::new("s2"),
        std::path::Path::new("a/b/c/s1/../../.."),
        &seen
    ));
    assert!(!super::helpers::symlink_target_crosses_symlink(
        std::path::Path::new("Versions/Current"),
        std::path::Path::new("A"),
        &seen
    ));
    let mut fw_seen = std::collections::HashSet::new();
    fw_seen.insert(std::path::PathBuf::from("Framework/Versions/Current"));
    assert!(!super::helpers::symlink_target_crosses_symlink(
        std::path::Path::new("Framework/Binary"),
        std::path::Path::new("Versions/Current/Binary"),
        &fw_seen
    ));
    assert!(super::helpers::symlink_target_crosses_symlink(
        std::path::Path::new("Framework/Evil"),
        std::path::Path::new("Versions/Current/../Escape"),
        &fw_seen
    ));
}
