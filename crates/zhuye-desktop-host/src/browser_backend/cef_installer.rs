//! CEF 嵌入式浏览器扩展安装器：支持多路加速清单安装、离线 `.tar.xz` 导入与防 zip-slip 原子切换。

use std::path::{Path, PathBuf};

use tokio::sync::mpsc;
use zhuye_browser_ipc::IPC_PROTOCOL_VERSION;

use super::actuator::BrowserActuator;
pub(crate) use super::cef_archive::{extract_archive_safely, switch_current_link};
#[cfg(test)]
pub(crate) use super::cef_archive::{has_unsafe_path_component, is_safe_symlink_target};
use super::cef_download::{
    DownloadProgress, build_download_client, discover_runtime_tags, download_verified_archive,
    fetch_manifest_with_failover, resolve_manifest_for_tags,
};
use crate::domain::browser::runtime_manifest::{
    BrowserRuntimeManifest, CEF_MIRROR_ENV, InstalledRuntimeMeta, LATEST_BROWSER_RUNTIME_TAG,
    MirrorCandidate, PINNED_CEF_VERSION, RUNTIME_MANIFEST_FILENAME, cef_runtimes_root,
    current_platform_slug, discover_cef_runtime_dir_in, discover_sidecar_executable_in,
    effective_runtime_repo_and_tag, github_release_asset_url, has_cef_binary,
    is_direct_manifest_mirror, read_installed_meta, resolve_candidate_urls, write_installed_meta,
};

/// 下载并安装与当前 IPC 协议版本匹配的独立浏览器运行时扩展（GitHub Releases + 国内多路代理）。
pub async fn install_cef_runtime(
    agent: &crate::state::MinimalAgent,
    actuator: &BrowserActuator,
    mirror_override: Option<&str>,
) -> Result<PathBuf, String> {
    let env_mirror = std::env::var(CEF_MIRROR_ENV).ok();
    let effective_mirror = mirror_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            env_mirror
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        });

    let (repo, explicit_tag) = effective_runtime_repo_and_tag();

    let (tx, mut rx) = mpsc::unbounded_channel::<DownloadProgress>();
    let agent_prog = agent.clone();
    let act_prog = actuator.clone();
    let prog_task = tokio::spawn(async move {
        while let Some(p) = rx.recv().await {
            let msg = if p.speed_kbps > 0 {
                format!(
                    "正在从 {} 下载扩展 ({}% · {} KB/s)…",
                    p.mirror, p.pct, p.speed_kbps
                )
            } else {
                format!("正在从 {} 下载扩展 ({}%)…", p.mirror, p.pct)
            };
            act_prog
                .set_cef_install_status(
                    &agent_prog,
                    Some(p.pct),
                    Some(p.mirror),
                    Some(p.speed_kbps),
                    Some(msg),
                )
                .await;
        }
    });

    actuator
        .set_cef_install_status(
            agent,
            Some(1),
            None,
            None,
            Some("正在获取最新浏览器运行时清单…".to_string()),
        )
        .await;

    let root = cef_runtimes_root();
    let res = install_latest_in_root(
        &root,
        &repo,
        explicit_tag.as_deref(),
        effective_mirror,
        Some(&tx),
    )
    .await;

    drop(tx);
    let _ = prog_task.await;

    match res {
        Ok((current, release_ver, used_mirror)) => {
            actuator
                .set_cef_install_status(
                    agent,
                    None,
                    Some(used_mirror.clone()),
                    None,
                    Some(format!(
                        "内嵌 CEF 扩展 {release_ver} 安装完成（来源：{used_mirror}）"
                    )),
                )
                .await;
            Ok(current)
        }
        Err(err) => {
            actuator
                .set_cef_install_status(agent, None, None, None, Some(err.clone()))
                .await;
            Err(err)
        }
    }
}

/// 从本地离线压缩包（`.tar.xz` / `.tar.bz2` / `.tar.gz`）导入并安装内嵌 CEF 运行时扩展。
pub async fn install_cef_runtime_from_local_archive(
    agent: &crate::state::MinimalAgent,
    actuator: &BrowserActuator,
    archive_path: &Path,
) -> Result<PathBuf, String> {
    actuator
        .set_cef_install_status(
            agent,
            Some(85),
            Some("离线安装包".to_string()),
            None,
            Some(format!("正在校验并解压 {}…", archive_path.display())),
        )
        .await;

    let root = cef_runtimes_root();
    let res = install_from_archive_in_root(&root, archive_path, None, "offline-archive");
    match res {
        Ok(current) => {
            actuator
                .set_cef_install_status(
                    agent,
                    None,
                    Some("离线安装包".to_string()),
                    None,
                    Some("已从离线包完成内嵌 CEF 扩展安装".to_string()),
                )
                .await;
            Ok(current)
        }
        Err(err) => {
            actuator
                .set_cef_install_status(agent, None, None, None, Some(err.clone()))
                .await;
            Err(err)
        }
    }
}

/// 安全移除已下载的 CEF 运行时扩展目录并释放磁盘空间。
pub async fn uninstall_cef_runtime(
    agent: &crate::state::MinimalAgent,
    actuator: &BrowserActuator,
) -> Result<(), String> {
    let root = cef_runtimes_root();
    if root.exists() {
        std::fs::remove_dir_all(&root).map_err(|e| format!("清理 CEF 目录失败: {e}"))?;
    }
    actuator
        .set_cef_install_status(
            agent,
            None,
            None,
            None,
            Some("已卸载内嵌 CEF 扩展，当前回退本机 Chrome CDP".to_string()),
        )
        .await;
    Ok(())
}

/// 自动发现最新兼容 `browser-runtime-v*` Release（或尊重显式 tag/自定义源），完成下载校验并安装。
async fn install_latest_in_root(
    root: &Path,
    repo: &str,
    explicit_tag: Option<&str>,
    mirror_override: Option<&str>,
    progress_tx: Option<&mpsc::UnboundedSender<DownloadProgress>>,
) -> Result<(PathBuf, String, String), String> {
    let client = build_download_client()?;
    let candidate_tags = if let Some(tag) = explicit_tag {
        vec![tag.trim().to_string()]
    } else if is_direct_manifest_mirror(mirror_override) {
        let mut tags = vec![LATEST_BROWSER_RUNTIME_TAG.to_string()];
        for t in discover_runtime_tags(&client, repo, None).await {
            if !tags.contains(&t) {
                tags.push(t);
            }
        }
        tags
    } else {
        discover_runtime_tags(&client, repo, mirror_override).await
    };

    install_from_candidate_tags_in_root(
        root,
        &client,
        repo,
        &candidate_tags,
        |tag| {
            let gh = github_release_asset_url(repo, tag, RUNTIME_MANIFEST_FILENAME);
            resolve_candidate_urls(&gh, RUNTIME_MANIFEST_FILENAME, mirror_override)
        },
        |asset_tag, file_name| {
            let gh = github_release_asset_url(repo, asset_tag, file_name);
            resolve_candidate_urls(&gh, file_name, mirror_override)
        },
        progress_tx,
    )
    .await
}

/// 从给定有序候选 tag 列表选择最新兼容清单并下载安装（供真实逻辑与 `wiremock` 集成测试共用）。
pub(crate) async fn install_from_candidate_tags_in_root<FM, FA>(
    root: &Path,
    client: &reqwest::Client,
    repo: &str,
    candidate_tags: &[String],
    manifest_candidates_fn: FM,
    asset_candidates_fn: FA,
    progress_tx: Option<&mpsc::UnboundedSender<DownloadProgress>>,
) -> Result<(PathBuf, String, String), String>
where
    FM: Fn(&str) -> Vec<MirrorCandidate>,
    FA: Fn(&str, &str) -> Vec<MirrorCandidate>,
{
    let platform = current_platform_slug()
        .ok_or_else(|| "当前操作系统或 CPU 架构暂不支持 CEF 扩展".to_string())?;
    let (manifest, asset_tag, _) = resolve_manifest_for_tags(
        client,
        repo,
        candidate_tags,
        IPC_PROTOCOL_VERSION,
        manifest_candidates_fn,
    )
    .await?;
    finish_remote_install_in_root(
        root,
        client,
        platform,
        manifest,
        |file_name| asset_candidates_fn(&asset_tag, file_name),
        progress_tx,
    )
    .await
}

/// 在指定根目录执行清单解析、故障转移下载、校验并落盘（供显式候选清单单测使用）。
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) async fn install_from_remote_in_root<F>(
    root: &Path,
    manifest_candidates: &[MirrorCandidate],
    asset_candidates_fn: F,
    progress_tx: Option<&mpsc::UnboundedSender<DownloadProgress>>,
) -> Result<(PathBuf, String, String), String>
where
    F: Fn(&str) -> Vec<MirrorCandidate>,
{
    let platform = current_platform_slug()
        .ok_or_else(|| "当前操作系统或 CPU 架构暂不支持 CEF 扩展".to_string())?;
    let client = build_download_client()?;
    let (manifest, _) = fetch_manifest_with_failover(&client, manifest_candidates).await?;

    if manifest.ipc_protocol_version != IPC_PROTOCOL_VERSION {
        return Err(format!(
            "扩展包 IPC 协议版本不兼容（要求 v{IPC_PROTOCOL_VERSION}，远端清单为 v{}）",
            manifest.ipc_protocol_version
        ));
    }

    finish_remote_install_in_root(
        root,
        &client,
        platform,
        manifest,
        asset_candidates_fn,
        progress_tx,
    )
    .await
}

async fn finish_remote_install_in_root<F>(
    root: &Path,
    client: &reqwest::Client,
    platform: &str,
    manifest: BrowserRuntimeManifest,
    asset_candidates_fn: F,
    progress_tx: Option<&mpsc::UnboundedSender<DownloadProgress>>,
) -> Result<(PathBuf, String, String), String>
where
    F: Fn(&str) -> Vec<MirrorCandidate>,
{
    let asset = manifest.platforms.get(platform).ok_or_else(|| {
        format!(
            "远端清单 {} 未包含当前平台 {platform} 的构建产物",
            manifest.release_version
        )
    })?;
    if asset.sha256.trim().len() != 64 {
        return Err(format!(
            "远端清单中 {platform} 缺少有效 SHA-256 校验值，已拒绝下载"
        ));
    }

    std::fs::create_dir_all(root).map_err(|e| format!("创建运行时目录失败: {e}"))?;
    let archive_path = root.join(&asset.filename);
    let asset_cands = asset_candidates_fn(&asset.filename);
    let (used_mirror, _) = download_verified_archive(
        &client,
        &asset_cands,
        &archive_path,
        Some(asset.sha256.trim()),
        Some(asset.size_bytes),
        progress_tx,
    )
    .await?;

    let meta_override = InstalledRuntimeMeta {
        release_version: manifest.release_version.clone(),
        cef_version: manifest.cef_version.clone(),
        ipc_protocol_version: manifest.ipc_protocol_version,
        platform: platform.to_string(),
        source: format!("github-release:{used_mirror}"),
        sidecar_rel_path: asset.sidecar_rel_path.clone(),
        cef_rel_path: asset.cef_rel_path.clone(),
        cef_osr: asset.cef_osr,
    };
    let current = install_from_archive_in_root(
        root,
        &archive_path,
        Some(&meta_override),
        &meta_override.source,
    )?;
    let _ = std::fs::remove_file(&archive_path);
    Ok((current, manifest.release_version, used_mirror))
}

/// 解压校验本地归档、原子替换版本目录并更新 `current` 符号链接。
pub(crate) fn install_from_archive_in_root(
    root: &Path,
    archive_path: &Path,
    meta_override: Option<&InstalledRuntimeMeta>,
    source_tag: &str,
) -> Result<PathBuf, String> {
    if !archive_path.is_file() {
        return Err(format!("离线包不存在: {}", archive_path.display()));
    }
    std::fs::create_dir_all(root).map_err(|e| format!("创建运行时根目录失败: {e}"))?;

    let staging = root.join(format!("staging-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&staging).map_err(|e| format!("创建解压临时目录失败: {e}"))?;
    if let Err(err) = extract_archive_safely(archive_path, &staging) {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(err);
    }

    let extracted_root = locate_extracted_bundle_root(&staging);
    let mut meta = meta_override
        .cloned()
        .or_else(|| read_installed_meta(&extracted_root))
        .unwrap_or_else(|| infer_fallback_meta(&extracted_root, source_tag));
    meta.source = source_tag.to_string();

    if meta.ipc_protocol_version != IPC_PROTOCOL_VERSION {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(format!(
            "离线包 IPC 协议版本不兼容（要求 v{IPC_PROTOCOL_VERSION}，包内为 v{}）",
            meta.ipc_protocol_version
        ));
    }

    let cef_candidate = if meta.cef_rel_path == "." || meta.cef_rel_path.is_empty() {
        extracted_root.clone()
    } else {
        extracted_root.join(&meta.cef_rel_path)
    };
    if !has_cef_binary(&cef_candidate) && locate_any_cef_dir(&extracted_root).is_none() {
        let _ = std::fs::remove_dir_all(&staging);
        return Err("归档内未检测到有效的 CEF 运行时库文件".to_string());
    }

    write_installed_meta(&extracted_root, &meta)?;

    let version_dir_name =
        sanitize_dir_name(&format!("{}-{}", meta.release_version, meta.cef_version));
    let target_dir = root.join(version_dir_name);
    if target_dir.exists() {
        let _ = std::fs::remove_dir_all(&target_dir);
    }
    std::fs::rename(&extracted_root, &target_dir)
        .map_err(|e| format!("安装 CEF 运行时目录失败: {e}"))?;
    let _ = std::fs::remove_dir_all(&staging);

    let current = root.join("current");
    switch_current_link(&target_dir, &current)?;

    if discover_cef_runtime_dir_in(root, None).is_none() {
        return Err("解压完成但 CEF 运行时自检失败".to_string());
    }
    let _ = discover_sidecar_executable_in(root, None);
    Ok(current)
}

fn infer_fallback_meta(dir: &Path, source_tag: &str) -> InstalledRuntimeMeta {
    let sidecar_rel = if dir
        .join("ZhuyeBrowserHost.app/Contents/MacOS/zhuye-browser-host")
        .is_file()
    {
        "ZhuyeBrowserHost.app/Contents/MacOS/zhuye-browser-host"
    } else if cfg!(windows) {
        "zhuye-browser-host.exe"
    } else {
        "zhuye-browser-host"
    };
    let cef_rel = if has_cef_binary(&dir.join("ZhuyeBrowserHost.app/Contents/Frameworks")) {
        "ZhuyeBrowserHost.app/Contents/Frameworks"
    } else {
        "."
    };
    InstalledRuntimeMeta {
        release_version: "local".into(),
        cef_version: PINNED_CEF_VERSION.into(),
        ipc_protocol_version: IPC_PROTOCOL_VERSION,
        platform: current_platform_slug().unwrap_or("unknown").into(),
        source: source_tag.into(),
        sidecar_rel_path: sidecar_rel.into(),
        cef_rel_path: cef_rel.into(),
        cef_osr: false,
    }
}

fn sanitize_dir_name(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn locate_extracted_bundle_root(staging: &Path) -> PathBuf {
    if read_installed_meta(staging).is_some() || has_bundle_or_cef_marker(staging) {
        return staging.to_path_buf();
    }
    if let Ok(entries) = std::fs::read_dir(staging) {
        let dirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        for p in &dirs {
            if read_installed_meta(p).is_some() || has_bundle_or_cef_marker(p) {
                return p.clone();
            }
            let release = p.join("Release");
            if release.is_dir() && has_cef_binary(&release) {
                return release;
            }
        }
        if dirs.len() == 1 {
            return dirs
                .into_iter()
                .next()
                .unwrap_or_else(|| staging.to_path_buf());
        }
    }
    staging.to_path_buf()
}

fn has_bundle_or_cef_marker(dir: &Path) -> bool {
    has_cef_binary(dir)
        || dir
            .join("ZhuyeBrowserHost.app/Contents/Frameworks")
            .exists()
        || dir.join("zhuye-browser-host").is_file()
        || dir.join("zhuye-browser-host.exe").is_file()
}

fn locate_any_cef_dir(dir: &Path) -> Option<PathBuf> {
    if has_cef_binary(dir) {
        return Some(dir.to_path_buf());
    }
    let fw = dir.join("ZhuyeBrowserHost.app/Contents/Frameworks");
    has_cef_binary(&fw).then_some(fw)
}

#[cfg(test)]
#[path = "cef_installer_tests.rs"]
mod tests;
