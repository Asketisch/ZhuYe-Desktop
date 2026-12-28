//! 插件归档安全安装（`.tar.gz`/`.tgz`/`.zip`/目录）与 Marketplace 全量管理（增删、刷新与 GitHub 发现）。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zhuye_plugin::manifest::{MarketplaceManifest, MarketplaceSource};
use zhuye_plugin::marketplace::{MarketplaceFetchRouter, MarketplaceUpdater};
use zhuye_plugin::{KnownMarketplace, MarketplaceName, PluginScope};

pub(crate) use super::marketplace_fs::load_known_marketplaces_file;
pub(super) use super::marketplace_fs::{
    copy_dir_recursive, copy_executable, exe_file_name, is_symlink, write_known_marketplaces_file,
};

use crate::domain::download_mirrors::{
    DownloadAccelerationOptions, MirrorMode, resolve_github_candidates_with_mode,
};
use crate::error::{HostError, HostResult};
use crate::services::download::{
    build_download_client, download_verified_file, extract_tar_archive_safely,
    extract_zip_archive_safely,
};
use crate::state::MinimalAgent;

use super::load_plugin_manager;

/// 新增插件市场源类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AddMarketplaceKind {
    Github,
    Git,
    Url,
    File,
    Directory,
}

/// 从本地路径安装插件（自动识别目录、`.tar.gz`/`.tgz` 或 `.zip` 压缩包），可选自动启用并重载。
pub async fn install_plugin_archive(
    agent: &MinimalAgent,
    path: &Path,
    marketplace: &str,
    scope: PluginScope,
    auto_enable: bool,
) -> HostResult<String> {
    let mkt = if marketplace.eq_ignore_ascii_case("inline") {
        MarketplaceName::inline()
    } else {
        MarketplaceName::parse(marketplace).map_err(|e| HostError {
            msg: format!("invalid marketplace name: {e}"),
        })?
    };
    let lower = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();

    let installed_id = if lower.ends_with(".zip") {
        let path_owned = path.to_path_buf();
        let (unpack_dir, plugin_root) = tokio::task::spawn_blocking(move || -> HostResult<_> {
            let unpack_dir = tempfile::tempdir().map_err(|e| HostError {
                msg: format!("创建解压临时目录失败: {e}"),
            })?;
            extract_zip_archive_safely(&path_owned, unpack_dir.path())
                .map_err(|msg| HostError { msg })?;
            let plugin_root = locate_unpacked_plugin_root(unpack_dir.path())?;
            Ok((unpack_dir, plugin_root))
        })
        .await
        .map_err(|e| HostError {
            msg: format!("解压插件归档任务异常: {e}"),
        })??;
        let _keep_dir = unpack_dir;
        install_path_blocking(agent, &plugin_root, &mkt, scope).await?
    } else {
        install_path_blocking(agent, path, &mkt, scope).await?
    };

    if auto_enable {
        super::toggle_plugin(agent, installed_id.clone(), true).await?;
    } else {
        crate::state::plugins::refresh_installed_plugins(agent)
            .await
            .map_err(|e| HostError {
                msg: format!("plugin installed, but runtime refresh failed: {e:#}"),
            })?;
    }
    Ok(installed_id)
}

async fn install_path_blocking(
    agent: &MinimalAgent,
    local_path: &Path,
    mkt: &MarketplaceName,
    scope: PluginScope,
) -> HostResult<String> {
    let _config_write = agent.inner.config_write_lock.lock().await;
    let _mount = agent.inner.plugin_mount_lock.lock().await;
    let _disk = super::plugin_disk_lock().await?;
    let local_path = local_path.to_path_buf();
    let mkt = mkt.clone();
    tokio::task::spawn_blocking(move || -> HostResult<String> {
        let mut manager = load_plugin_manager()?;
        let (pid, _) = manager
            .install_local(&local_path, &mkt, scope)
            .map_err(|e| HostError {
                msg: format!("install plugin failed: {e}"),
            })?;
        manager.save().map_err(|e| HostError {
            msg: format!("save plugin state failed: {e}"),
        })?;
        Ok(pid.as_str().to_string())
    })
    .await
    .map_err(|e| HostError {
        msg: format!("install plugin task failed: {e}"),
    })?
}

fn locate_unpacked_plugin_root(root: &Path) -> HostResult<PathBuf> {
    if has_plugin_manifest(root) {
        return Ok(root.to_path_buf());
    }
    let dirs: Vec<PathBuf> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    if dirs.len() == 1 && has_plugin_manifest(&dirs[0]) {
        return Ok(dirs[0].clone());
    }
    for dir in &dirs {
        if has_plugin_manifest(dir) {
            return Ok(dir.clone());
        }
    }
    Err(HostError {
        msg: "压缩包中未找到 plugin.toml 或 .claude-plugin/plugin.json 清单".into(),
    })
}

fn has_plugin_manifest(dir: &Path) -> bool {
    dir.join("plugin.toml").is_file() || dir.join(".claude-plugin/plugin.json").is_file()
}

/// 添加并校验一个插件市场（对 `Github` 源支持在直连克隆受阻时通过镜像归档自动拉取）。
pub async fn add_marketplace(
    name: String,
    kind: AddMarketplaceKind,
    target: String,
    git_ref: Option<String>,
    sha: Option<String>,
    accel: DownloadAccelerationOptions,
) -> HostResult<()> {
    let name = name.trim().to_string();
    let target = target.trim().to_string();
    if name.is_empty() || target.is_empty() {
        return Err(HostError {
            msg: "市场名称与来源地址不能为空".into(),
        });
    }
    let name_parsed = MarketplaceName::parse(&name).map_err(|e| HostError {
        msg: format!("无效市场名称 '{name}': {e}"),
    })?;
    let source = match kind {
        AddMarketplaceKind::Github => MarketplaceSource::Github {
            repo: target.clone(),
            r#ref: git_ref,
            sha,
        },
        AddMarketplaceKind::Git => MarketplaceSource::Git {
            url: target,
            r#ref: git_ref,
            sha,
            path: None,
        },
        AddMarketplaceKind::Url => MarketplaceSource::Url {
            url: target,
            headers: Default::default(),
        },
        AddMarketplaceKind::File => MarketplaceSource::File {
            path: PathBuf::from(target),
        },
        AddMarketplaceKind::Directory => MarketplaceSource::Directory {
            path: PathBuf::from(target),
        },
    };

    let mp_path = zhuye_plugin::default_marketplaces_path().ok_or_else(|| HostError {
        msg: "无法定位 marketplaces.json（HOME 未设置）".into(),
    })?;
    let plugins_root = zhuye_plugin::default_plugins_root().ok_or_else(|| HostError {
        msg: "无法定位 plugins 根目录".into(),
    })?;
    let default_install_location = plugins_root.join("marketplaces").join(&name);

    let install_location =
        fetch_marketplace_with_accel(&source, &default_install_location, &accel).await?;

    let manifest_path =
        MarketplaceManifest::find_in_dir(&install_location).ok_or_else(|| HostError {
            msg: format!(
                "未找到市场清单 {}/.claude-plugin/marketplace.json",
                install_location.display()
            ),
        })?;
    MarketplaceManifest::from_json_path(&manifest_path).map_err(|e| HostError {
        msg: format!("解析 marketplace.json 失败: {e}"),
    })?;

    let mut file = load_known_marketplaces_file(&mp_path)?;
    file.upsert(
        name_parsed,
        KnownMarketplace {
            source,
            install_location,
            last_updated: zhuye_plugin::state_now(),
            auto_update: true,
        },
    );
    write_known_marketplaces_file(&mp_path, &file)
}

/// 移除已注册的插件市场（保留 Directory 原目录，仅清理受管缓存）。
pub fn remove_marketplace(name: &str) -> HostResult<()> {
    let mp_path = zhuye_plugin::default_marketplaces_path().ok_or_else(|| HostError {
        msg: "无法定位 marketplaces.json".into(),
    })?;
    let mut file = load_known_marketplaces_file(&mp_path)?;
    let parsed = MarketplaceName::parse(name).map_err(|e| HostError {
        msg: format!("无效市场名称 '{name}': {e}"),
    })?;
    let Some(entry) = file.remove(&parsed) else {
        return Err(HostError {
            msg: format!("市场 '{name}' 未注册"),
        });
    };
    write_known_marketplaces_file(&mp_path, &file)?;

    if !matches!(entry.source, MarketplaceSource::Directory { .. })
        && let Some(root) = zhuye_plugin::default_plugins_root()
    {
        let expected = root.join("marketplaces").join(name);
        if entry.install_location == expected
            && expected.exists()
            && !is_symlink(&expected)
            && !is_symlink(&root.join("marketplaces"))
        {
            let _ = std::fs::remove_dir_all(&expected);
        }
    }
    Ok(())
}

/// 刷新单个或全部（`name = None`）已注册插件市场。
pub async fn refresh_marketplace(
    name: Option<&str>,
    accel: &DownloadAccelerationOptions,
) -> HostResult<usize> {
    let mp_path = zhuye_plugin::default_marketplaces_path().ok_or_else(|| HostError {
        msg: "无法定位 marketplaces.json".into(),
    })?;
    let mut file = load_known_marketplaces_file(&mp_path)?;
    let updater = MarketplaceUpdater::new();
    let mut refreshed = 0usize;

    match name {
        Some(n) => {
            let parsed = MarketplaceName::parse(n).map_err(|e| HostError {
                msg: format!("无效市场名称 '{n}': {e}"),
            })?;
            let entry = file
                .marketplaces
                .get(&parsed)
                .cloned()
                .ok_or_else(|| HostError {
                    msg: format!("市场 '{n}' 未注册"),
                })?;
            if let Err(err) = updater.refresh_one(&parsed, &entry).await {
                if matches!(entry.source, MarketplaceSource::Github { .. })
                    && accel.mode != MirrorMode::DirectFirst
                {
                    let _ =
                        fetch_marketplace_with_accel(&entry.source, &entry.install_location, accel)
                            .await?;
                } else {
                    return Err(HostError {
                        msg: format!("刷新市场 '{n}' 失败: {err}"),
                    });
                }
            }
            if let Some(m) = file.marketplaces.get_mut(&parsed) {
                m.last_updated = zhuye_plugin::state_now();
            }
            write_known_marketplaces_file(&mp_path, &file)?;
            refreshed = 1;
        }
        None => {
            let outcomes = updater.refresh_all(&file).await;
            for (n, res) in outcomes {
                match res {
                    Ok(()) => {
                        if let Some(m) = file.marketplaces.get_mut(&n) {
                            m.last_updated = zhuye_plugin::state_now();
                        }
                        refreshed += 1;
                    }
                    Err(e) => {
                        let entry = file.marketplaces.get(&n).cloned();
                        if let Some(ent) = entry
                            && matches!(ent.source, MarketplaceSource::Github { .. })
                            && fetch_marketplace_with_accel(
                                &ent.source,
                                &ent.install_location,
                                accel,
                            )
                            .await
                            .is_ok()
                        {
                            if let Some(m) = file.marketplaces.get_mut(&n) {
                                m.last_updated = zhuye_plugin::state_now();
                            }
                            refreshed += 1;
                        } else {
                            tracing::warn!(marketplace = %n, error = %e, "refresh marketplace failed");
                        }
                    }
                }
            }
            write_known_marketplaces_file(&mp_path, &file)?;
        }
    }
    Ok(refreshed)
}

async fn fetch_marketplace_with_accel(
    source: &MarketplaceSource,
    default_dest: &Path,
    accel: &DownloadAccelerationOptions,
) -> HostResult<PathBuf> {
    if let MarketplaceSource::Github {
        repo, r#ref, sha, ..
    } = source
        && accel.mode != MirrorMode::DirectFirst
    {
        // 修复原因/依据：此前解构丢弃了 sha 字段，默认镜像模式会拉取浮动 HEAD/分支；
        // 锁定 commit sha 时必须优先使用该 sha。
        let pinned_ref = sha
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or(r#ref.as_deref());
        if let Ok(dest) = download_github_repo_tarball(repo, pinned_ref, default_dest, accel).await
        {
            return Ok(dest);
        }
    }

    let router = MarketplaceFetchRouter::new();
    match router.fetch(source, default_dest).await {
        Ok(root) => {
            if matches!(source, MarketplaceSource::Directory { .. }) {
                Ok(root)
            } else {
                Ok(default_dest.to_path_buf())
            }
        }
        Err(err) => {
            if let MarketplaceSource::Github {
                repo, r#ref, sha, ..
            } = source
            {
                let pinned_ref = sha
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .or(r#ref.as_deref());
                download_github_repo_tarball(repo, pinned_ref, default_dest, accel).await
            } else {
                Err(HostError {
                    msg: format!("拉取市场失败: {err}"),
                })
            }
        }
    }
}

async fn download_github_repo_tarball(
    repo: &str,
    git_ref: Option<&str>,
    dest_dir: &Path,
    accel: &DownloadAccelerationOptions,
) -> HostResult<PathBuf> {
    let ref_part = git_ref.unwrap_or("HEAD");
    if !super::release_checksums::is_safe_github_repo(repo)
        || !super::release_checksums::is_safe_git_ref(ref_part)
    {
        return Err(HostError {
            msg: format!("非法的 GitHub 市场仓库或引用: {repo} / {ref_part}"),
        });
    }
    let raw_url = format!("https://codeload.github.com/{repo}/tar.gz/{ref_part}");
    let cands = resolve_github_candidates_with_mode(&raw_url, "archive.tar.gz", None, accel);
    let tmp = tempfile::tempdir().map_err(|e| HostError {
        msg: format!("创建市场临时目录失败: {e}"),
    })?;
    let archive_path = tmp.path().join("marketplace.tar.gz");
    let client = build_download_client().map_err(|msg| HostError { msg })?;
    download_verified_file(&client, &cands, &archive_path, None, None, 100, None)
        .await
        .map_err(|msg| HostError { msg })?;

    let extracted = tmp.path().join("unpacked");
    let archive_owned = archive_path.clone();
    let dest_owned = dest_dir.to_path_buf();
    let managed_root = zhuye_plugin::default_plugins_root().map(|r| r.join("marketplaces"));
    // 修复原因/依据：解压、目录删除与递归拷贝均属阻塞 I/O，统一放入 spawn_blocking；且无法解析受管根目录时必须 fail-closed 拒绝删目录。
    tokio::task::spawn_blocking(move || -> HostResult<()> {
        replace_marketplace_from_tarball(
            &archive_owned,
            &extracted,
            &dest_owned,
            managed_root.as_deref(),
        )
    })
    .await
    .map_err(|e| HostError {
        msg: format!("处理市场归档任务异常: {e}"),
    })??;
    Ok(dest_dir.to_path_buf())
}

fn replace_marketplace_from_tarball(
    archive_path: &Path,
    extracted: &Path,
    dest_dir: &Path,
    managed_base: Option<&Path>,
) -> HostResult<()> {
    std::fs::create_dir_all(extracted).map_err(|e| HostError {
        msg: format!("创建解压目录失败: {e}"),
    })?;
    extract_tar_archive_safely(archive_path, extracted).map_err(|msg| HostError { msg })?;

    let mut entries = std::fs::read_dir(extracted)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect::<Vec<_>>();
    let source_root = if entries.len() == 1 && entries[0].is_dir() {
        entries.pop().unwrap()
    } else {
        extracted.to_path_buf()
    };

    if is_symlink(dest_dir) || dest_dir.parent().is_some_and(is_symlink) {
        return Err(HostError {
            msg: format!("拒绝覆盖符号链接市场路径: {}", dest_dir.display()),
        });
    }
    if dest_dir.exists() {
        let Some(root) = managed_base.and_then(|r| r.canonicalize().ok()) else {
            return Err(HostError {
                msg: format!(
                    "无法解析受管市场根目录，拒绝删除既有路径: {}",
                    dest_dir.display()
                ),
            });
        };
        if !dest_dir.canonicalize().is_ok_and(|c| c.starts_with(&root)) {
            return Err(HostError {
                msg: format!("拒绝清理受管目录外的市场路径: {}", dest_dir.display()),
            });
        }
        std::fs::remove_dir_all(dest_dir).map_err(|e| HostError {
            msg: format!("清理旧市场缓存失败: {e}"),
        })?;
    }
    if let Some(parent) = dest_dir.parent() {
        std::fs::create_dir_all(parent).map_err(|e| HostError {
            msg: format!("创建市场父目录失败: {e}"),
        })?;
    }
    copy_dir_recursive(&source_root, dest_dir).map_err(|msg| HostError { msg })
}

#[cfg(test)]
#[path = "marketplace_ops_tests.rs"]
mod tests;
