//! `remote_ops` 单元测试：验证远端目录、CLI 版本状态与升级标记解析。

use super::*;

#[test]
fn browse_output_parser_sorts_dirs_and_derives_parent() {
    let out = "__ZHUYE_PWD__\t/srv/projects/\n\
               __ZHUYE_DIR__\t.git\t/srv/projects/.git\n\
               __ZHUYE_DIR__\tzebra\t/srv/projects/zebra\n\
               __ZHUYE_DIR__\tAlpha\t/srv/projects/Alpha\n\
               __ZHUYE_DIR__\t.\t/srv/projects/.\n\
               __ZHUYE_DIR__\t..\t/srv/projects/..\n";
    let parsed = parse_remote_browse_output(out).unwrap();
    assert_eq!(parsed.current_dir, "/srv/projects");
    assert_eq!(parsed.parent_dir.as_deref(), Some("/srv"));
    let names: Vec<&str> = parsed.dirs.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, vec!["Alpha", "zebra", ".git"]);

    let root = parse_remote_browse_output("__ZHUYE_PWD__\t/\n__ZHUYE_DIR__\tetc\t//etc\n").unwrap();
    assert_eq!(root.current_dir, "/");
    assert_eq!(root.parent_dir, None);
    assert_eq!(root.dirs[0].path, "/etc");
    assert_eq!(root.zhuye_installed, None);
    assert_eq!(root.remote_platform, None);
    assert!(!root.needs_cli_upgrade);

    let with_cli = parse_remote_browse_output(
        "__ZHUYE_PWD__\t/home/spark-ai\n__ZHUYE_CLI__\t0\n__ZHUYE_SYS__\tLinux\taarch64\n",
    )
    .unwrap();
    assert_eq!(with_cli.zhuye_installed, Some(false));
    assert_eq!(with_cli.remote_platform.as_deref(), Some("Linux aarch64"));
    assert!(!with_cli.needs_cli_upgrade);

    let outdated = parse_remote_browse_output(
        "__ZHUYE_PWD__\t/home/spark-ai\n__ZHUYE_CLI__\t1\n__ZHUYE_CLI_VER__\tzhuye 0.0.1\n",
    )
    .unwrap();
    assert_eq!(outdated.zhuye_installed, Some(true));
    assert_eq!(outdated.zhuye_version.as_deref(), Some("0.0.1"));
    assert!(outdated.needs_cli_upgrade);
}

#[tokio::test]
async fn browse_remote_dirs_rejects_control_chars() {
    let _ = crate::state::MinimalAgent::ensure_isolated_zhuye_home_for_test();
    let err = browse_remote_dirs("demo", Some("/srv\nbad".into()), None)
        .await
        .unwrap_err();
    assert!(err.msg.contains("非法控制字符"));
}
