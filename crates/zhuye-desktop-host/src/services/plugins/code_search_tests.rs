//! `code-search` 代码索引检索插件宿主服务单测：配置校验、本地暂存安装、coidx 绑定与模式状态探测。

use std::fs;
use std::path::Path;

use tempfile::TempDir;
use zhuye_code_search::config::UPSTREAM_MCP_BIN;
use zhuye_plugin::PluginScope;

use super::code_search::{
    bind_coidx_bin_dir, code_search_status, install_code_search_from_shim,
    validate_code_search_user_config,
};
use super::{list_disk_plugin_configs, save_plugin_config, toggle_plugin, uninstall_plugin};
use crate::state::MinimalAgent;

fn bin_name(base: &str) -> String {
    if cfg!(windows) {
        format!("{base}.exe")
    } else {
        base.to_string()
    }
}

fn write_fake_bin(path: &Path) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, b"#!/bin/sh\nexit 0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn validate_code_search_user_config_rejects_bad_inputs_and_normalizes_url() {
    assert!(validate_code_search_user_config(&serde_json::json!({ "mode": "bogus" })).is_err());
    assert!(
        validate_code_search_user_config(&serde_json::json!({ "base_url": "ftp://example.com" }))
            .is_err()
    );
    assert!(
        validate_code_search_user_config(
            &serde_json::json!({ "base_url": "http://u:p@127.0.0.1:43210" })
        )
        .is_err()
    );

    let ok = validate_code_search_user_config(&serde_json::json!({
        "mode": "Remote",
        "base_url": "127.0.0.1:43210/"
    }))
    .unwrap();
    assert_eq!(ok["mode"], "remote");
    assert_eq!(ok["base_url"], "http://127.0.0.1:43210");
}

#[tokio::test]
async fn code_search_install_bind_config_and_status_roundtrip() {
    let agent = MinimalAgent::new_empty_isolated();
    let tmp = TempDir::new().unwrap();
    let shim_bin = tmp.path().join(bin_name("zhuye-code-search-server"));
    write_fake_bin(&shim_bin);

    let coidx_dir = tmp.path().join("coidx-bins");
    write_fake_bin(&coidx_dir.join(bin_name(UPSTREAM_MCP_BIN)));
    write_fake_bin(&coidx_dir.join(bin_name("coidx-build-index")));

    let id = install_code_search_from_shim(&agent, Some(&shim_bin), Some(&coidx_dir), true)
        .await
        .expect("code-search 应成功从 shim 安装并自动启用");
    assert_eq!(id, "code-search@inline");

    let snap_local = code_search_status(&agent).await;
    assert_eq!(
        snap_local.installed_id.as_deref(),
        Some("code-search@inline")
    );
    assert!(snap_local.enabled);
    assert!(snap_local.shim_ready);
    assert_eq!(snap_local.shim_mode.as_deref(), Some("binary"));
    assert_eq!(snap_local.effective_mode, "local");
    assert!(snap_local.coidx_mcp_path.is_some());
    assert!(snap_local.coidx_build_path.is_some());

    // 验证宿主读取到 plugin.toml 的 8 个 user_config 表单字段且 admin_token 标记敏感。
    let cfgs = list_disk_plugin_configs(&agent).unwrap();
    let cs_cfg = cfgs
        .iter()
        .find(|c| c.plugin_id == "code-search@inline")
        .expect("已安装 code-search 应暴露 user_config 表单");
    assert_eq!(cs_cfg.fields.len(), 8);
    assert!(
        cs_cfg
            .fields
            .iter()
            .any(|f| f.key == "admin_token" && f.sensitive)
    );

    // 验证配置为 remote 后通过 save_plugin_config 即时校验并切换有效模式。
    save_plugin_config(
        &agent,
        id.clone(),
        serde_json::json!({
            "mode": "remote",
            "base_url": "127.0.0.1:43210/",
            "timeout_secs": 45
        }),
    )
    .await
    .expect("合法 remote 配置应保存成功");

    let snap_remote = code_search_status(&agent).await;
    assert_eq!(snap_remote.configured_mode, "remote");
    assert_eq!(snap_remote.effective_mode, "remote");
    assert_eq!(
        snap_remote.remote_url.as_deref(),
        Some("http://127.0.0.1:43210")
    );

    // 非法目录应拒绝绑定，合法目录应更新 bin_dir。
    let empty_dir = tmp.path().join("empty");
    fs::create_dir_all(&empty_dir).unwrap();
    assert!(bind_coidx_bin_dir(&agent, &empty_dir).await.is_err());

    let bound = bind_coidx_bin_dir(&agent, &coidx_dir)
        .await
        .expect("绑定含 coidx-mcp-server 的目录应成功");
    assert_eq!(bound.effective_mode, "remote");

    let _ = toggle_plugin(&agent, id.clone(), false).await;
    uninstall_plugin(&agent, &id, PluginScope::User)
        .await
        .expect("清理卸载 code-search 失败");
}
