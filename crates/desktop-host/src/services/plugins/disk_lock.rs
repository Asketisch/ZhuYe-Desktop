//! 跨进程插件磁盘互斥锁（`fs2` 文件锁 + 进程内异步锁）与 SemVer 2.0.0 版本比较。

use std::fs::{File, OpenOptions};

use fs2::FileExt;
use tokio::sync::MutexGuard;
use zhuye_plugin::{PluginManager, PluginScope};

use crate::error::{HostError, HostResult};

/// 同时持有进程内异步互斥锁与跨进程文件排他锁，防止 Desktop 与 CLI 并发写坏索引。
pub(crate) struct PluginDiskGuard {
    _inproc: MutexGuard<'static, ()>,
    _file: Option<File>,
}

impl Drop for PluginDiskGuard {
    fn drop(&mut self) {
        if let Some(ref f) = self._file {
            let _ = f.unlock();
        }
    }
}

/// 获取插件目录跨进程排他写锁（与 CLI/多窗口隔离并发写，失败时 fail-closed）。
pub(crate) async fn acquire_plugin_disk_lock() -> HostResult<PluginDiskGuard> {
    static LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    let inproc = LOCK
        .get_or_init(|| tokio::sync::Mutex::new(()))
        .lock()
        .await;
    // 修复原因/依据：锁文件打开或加锁失败时不得静默放行，避免 Desktop 与 CLI 并发写坏 installed_plugins.json。
    let file = tokio::task::spawn_blocking(|| -> HostResult<File> {
        let root = zhuye_plugin::default_plugins_root().ok_or_else(|| HostError {
            msg: "无法解析插件根目录，拒绝无锁写入插件状态".into(),
        })?;
        std::fs::create_dir_all(&root).map_err(|e| HostError {
            msg: format!("创建插件目录失败: {e}"),
        })?;
        let lock_path = root.join(".plugins.lock");
        let f = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|e| HostError {
                msg: format!("打开插件跨进程锁文件失败 ({}): {e}", lock_path.display()),
            })?;
        f.lock_exclusive().map_err(|e| HostError {
            msg: format!("获取插件跨进程排他锁失败 ({}): {e}", lock_path.display()),
        })?;
        Ok(f)
    })
    .await
    .map_err(|e| HostError {
        msg: format!("插件跨进程锁任务异常终止: {e}"),
    })??;
    Ok(PluginDiskGuard {
        _inproc: inproc,
        _file: Some(file),
    })
}

/// 比较两个版本号是否满足 `a > b`（优先完整 SemVer 2.0.0，非标准串回退数字段比较）。
pub(crate) fn version_gt(a: &str, b: &str) -> bool {
    fn norm(s: &str) -> &str {
        s.trim().trim_start_matches(['v', 'V'])
    }
    let na = norm(a);
    let nb = norm(b);
    if let (Ok(va), Ok(vb)) = (semver::Version::parse(na), semver::Version::parse(nb)) {
        return va > vb;
    }
    let parse_fallback = |s: &str| -> Vec<u64> {
        s.split('.')
            .map(|p| {
                p.split(['-', '+'])
                    .next()
                    .unwrap_or(p)
                    .parse::<u64>()
                    .unwrap_or(0)
            })
            .collect()
    };
    parse_fallback(na) > parse_fallback(nb)
}

pub(crate) fn load_plugin_manager() -> HostResult<PluginManager> {
    let root = zhuye_plugin::default_plugins_root().ok_or_else(|| HostError {
        msg: "no HOME dir for plugins root".into(),
    })?;
    PluginManager::load(root).map_err(|e| HostError {
        msg: format!("load plugin state failed: {e}"),
    })
}

pub(crate) fn load_known_marketplaces() -> HostResult<zhuye_plugin::KnownMarketplacesFile> {
    let path = zhuye_plugin::default_marketplaces_path().ok_or_else(|| HostError {
        msg: "no HOME dir for marketplaces.json".into(),
    })?;
    super::marketplace_ops::load_known_marketplaces_file(&path)
}

pub(crate) fn marketplace_kind_str(k: zhuye_config::schema::PluginMarketplaceKind) -> &'static str {
    use zhuye_config::schema::PluginMarketplaceKind::*;
    match k {
        Directory => "directory",
        File => "file",
        Github => "github",
        Url => "url",
    }
}

pub(crate) fn scope_str(s: PluginScope) -> &'static str {
    match s {
        PluginScope::Managed => "managed",
        PluginScope::User => "user",
        PluginScope::Project => "project",
        PluginScope::Local => "local",
    }
}
