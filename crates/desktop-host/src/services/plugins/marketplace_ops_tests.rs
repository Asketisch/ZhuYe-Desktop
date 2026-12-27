//! `marketplace_ops` 单元测试：压缩包解包定位、`"inline"` 本地安装与临时 Marketplace 增删闭环。

use std::fs;

use tempfile::TempDir;
use zhuye_plugin::PluginScope;

use super::*;
use crate::domain::download_mirrors::DownloadAccelerationOptions;
use crate::services::plugins::{list_plugins, uninstall_plugin};
use crate::state::MinimalAgent;

fn write_test_plugin_dir(root: &Path, name: &str) {
    fs::create_dir_all(root).unwrap();
    fs::write(
        root.join("plugin.toml"),
        format!("name = \"{name}\"\nversion = \"0.1.0\"\ndescription = \"test plugin\"\n"),
    )
    .unwrap();
}

#[test]
fn locate_unpacked_plugin_root_handles_flat_nested_and_missing() {
    let flat = TempDir::new().unwrap();
    write_test_plugin_dir(flat.path(), "flat-plug");
    assert_eq!(
        locate_unpacked_plugin_root(flat.path()).unwrap(),
        flat.path()
    );

    let nested = TempDir::new().unwrap();
    let inner = nested.path().join("nested-dir");
    write_test_plugin_dir(&inner, "nested-plug");
    assert_eq!(locate_unpacked_plugin_root(nested.path()).unwrap(), inner);

    let empty = TempDir::new().unwrap();
    assert!(locate_unpacked_plugin_root(empty.path()).is_err());
}

#[tokio::test]
async fn install_plugin_archive_inline_targz_and_local_marketplace_roundtrip() {
    // 必须先初始化隔离测试宿主以绑定进程级 Temp ZHUYE_HOME，避免读写真实 ~/.zhuye。
    let agent = MinimalAgent::new_empty_isolated();
    let tmp = TempDir::new().unwrap();

    let src_dir = tmp.path().join("pkg-src/demo-inline");
    write_test_plugin_dir(&src_dir, "demo-inline");
    let archive_path = tmp.path().join("demo-inline.tar.gz");
    let status = std::process::Command::new("tar")
        .arg("-czf")
        .arg(&archive_path)
        .arg("-C")
        .arg(tmp.path().join("pkg-src"))
        .arg("demo-inline")
        .status()
        .unwrap();
    assert!(status.success(), "tar -czf 构造测试归档失败");

    let installed_id =
        install_plugin_archive(&agent, &archive_path, "inline", PluginScope::User, true)
            .await
            .expect("inline tar.gz 应成功安装并自动启用");
    assert!(
        installed_id.contains("demo-inline"),
        "unexpected plugin id: {installed_id}"
    );
    let list = list_plugins(&agent).await.expect("列出已安装插件失败");
    assert!(
        list.iter().any(|p| p.id == installed_id && p.enabled),
        "自动启用后应出现在已启用插件列表: {list:?}"
    );

    uninstall_plugin(&agent, &installed_id, PluginScope::User)
        .await
        .expect("测试清理卸载插件失败");

    // 验证本地 Directory 类型 Marketplace 添加 -> 列举 -> 删除全流程。
    let mkt_dir = tmp.path().join("local-mkt");
    fs::create_dir_all(mkt_dir.join(".claude-plugin")).unwrap();
    fs::write(
        mkt_dir.join(".claude-plugin/marketplace.json"),
        serde_json::json!({
            "name": "test-local-mkt",
            "owner": { "name": "test" },
            "plugins": []
        })
        .to_string(),
    )
    .unwrap();
    add_marketplace(
        "test-local-mkt".into(),
        AddMarketplaceKind::Directory,
        mkt_dir.display().to_string(),
        None,
        None,
        DownloadAccelerationOptions::default(),
    )
    .await
    .expect("应成功登记本地测试 Marketplace");

    let mkts = crate::services::plugins::list_marketplaces(&agent);
    assert!(
        mkts.iter().any(|m| m.name == "test-local-mkt"),
        "list_marketplaces 应包含新增市场: {mkts:?}"
    );
    remove_marketplace("test-local-mkt").expect("测试清理删除 Marketplace 失败");
}

#[test]
fn replace_marketplace_from_tarball_fails_closed_when_managed_root_missing() {
    let tmp = TempDir::new().unwrap();
    let src_dir = tmp.path().join("pkg-src/mkt-demo");
    write_test_plugin_dir(&src_dir, "mkt-demo");
    let archive_path = tmp.path().join("mkt-demo.tar.gz");
    let status = std::process::Command::new("tar")
        .arg("-czf")
        .arg(&archive_path)
        .arg("-C")
        .arg(tmp.path().join("pkg-src"))
        .arg("mkt-demo")
        .status()
        .unwrap();
    assert!(status.success());

    let dest = tmp.path().join("existing-mkt");
    fs::create_dir_all(&dest).unwrap();
    let sentinel = dest.join("keep.txt");
    fs::write(&sentinel, "do-not-delete").unwrap();

    let extracted = tmp.path().join("unpacked");
    let err = replace_marketplace_from_tarball(&archive_path, &extracted, &dest, None)
        .expect_err("受管根目录未知时必须 fail-closed 拒绝删除既有目录");
    assert!(err.msg.contains("拒绝删除"));
    assert!(sentinel.is_file(), "被拒绝时既有文件必须完好保留");

    let other_managed = tmp.path().join("other-managed");
    fs::create_dir_all(&other_managed).unwrap();
    let err2 =
        replace_marketplace_from_tarball(&archive_path, &extracted, &dest, Some(&other_managed))
            .expect_err("受管根目录外的既有目录也必须拒绝删除");
    assert!(err2.msg.contains("受管目录外"));
    assert!(sentinel.is_file());
}
