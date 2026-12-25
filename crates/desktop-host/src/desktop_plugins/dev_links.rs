//! 开发态本地插件链接登记表（`$ZHUYE_HOME/plugins/dev-links.json`）。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::error::{HostError, HostResult};
use crate::persistence::{SymlinkPolicy, write_atomic_with_policy};

const DEV_LINKS_FILE: &str = "dev-links.json";
static DEV_LINKS_LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

/// 读取已登记的本地开发插件目录映射（`plugin_id -> abs_dir`）。
pub(crate) fn load_dev_links(plugins_root: Option<&Path>) -> Vec<(String, PathBuf)> {
    let Some(path) = plugins_root.map(|r| r.join(DEV_LINKS_FILE)) else {
        return Vec::new();
    };
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let map: BTreeMap<String, String> = serde_json::from_str(&raw).unwrap_or_default();
    map.into_iter()
        .map(|(k, v)| (k, PathBuf::from(v)))
        .collect()
}

/// 注册或更新一个本地开发插件链接（仅允许绝对目录且包含 `desktop.toml`）。
pub(crate) fn upsert_dev_link(plugins_root: &Path, plugin_id: &str, dir: &Path) -> HostResult<()> {
    let id = plugin_id.trim();
    if !zhuye_plugin_api::is_valid_plugin_slug(id) {
        return Err(HostError {
            msg: format!("非法开发插件 ID: '{id}'"),
        });
    }
    let canon = dir.canonicalize().map_err(|e| HostError {
        msg: format!("无效插件目录 {}: {e}", dir.display()),
    })?;
    if !canon
        .join(zhuye_plugin_api::DESKTOP_PLUGIN_MANIFEST_FILE)
        .is_file()
    {
        return Err(HostError {
            msg: format!(
                "目录 {} 缺少 {}",
                canon.display(),
                zhuye_plugin_api::DESKTOP_PLUGIN_MANIFEST_FILE
            ),
        });
    }
    let _guard = DEV_LINKS_LOCK.lock();
    let path = plugins_root.join(DEV_LINKS_FILE);
    let mut map: BTreeMap<String, String> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    map.insert(id.to_string(), canon.display().to_string());
    let bytes = serde_json::to_vec_pretty(&map).map_err(|e| HostError {
        msg: format!("序列化 dev-links.json 失败: {e}"),
    })?;
    write_atomic_with_policy(&path, SymlinkPolicy::RejectLink, |f| {
        use std::io::Write;
        f.write_all(&bytes)
    })
    .map_err(|e| HostError {
        msg: format!("写入 dev-links.json 失败: {e}"),
    })
}

/// 移除指定开发插件链接。
pub(crate) fn remove_dev_link(plugins_root: &Path, plugin_id: &str) -> HostResult<()> {
    let _guard = DEV_LINKS_LOCK.lock();
    let path = plugins_root.join(DEV_LINKS_FILE);
    if !path.exists() {
        return Ok(());
    }
    let mut map: BTreeMap<String, String> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    map.remove(plugin_id.trim());
    let bytes = serde_json::to_vec_pretty(&map).map_err(|e| HostError {
        msg: format!("序列化 dev-links.json 失败: {e}"),
    })?;
    write_atomic_with_policy(&path, SymlinkPolicy::RejectLink, |f| {
        use std::io::Write;
        f.write_all(&bytes)
    })
    .map_err(|e| HostError {
        msg: format!("写入 dev-links.json 失败: {e}"),
    })
}
