//! GitHub / skills.sh 技能安装加速包装（复用共享镜像链与安全供应链扫描，不改动 submodule）。

use std::path::{Path, PathBuf};

use crate::domain::download_mirrors::{
    DownloadAccelerationOptions, MirrorMode, resolve_github_candidates_with_mode,
};
use crate::error::{HostError, HostResult};
use crate::services::download::{
    build_download_client, download_verified_file, extract_tar_archive_safely,
    fetch_text_with_failover,
};

/// 通过多路加速拉取 GitHub 单仓 `SKILL.md` 并落盘（过供应链扫描与目录名校验）。
pub(crate) async fn install_github_skill_accel(
    repo: &str,
    out_dir: &Path,
    accel: &DownloadAccelerationOptions,
) -> HostResult<PathBuf> {
    let normalized =
        zhuye_skills::normalize_repo(repo).map_err(|e| HostError { msg: e.to_string() })?;
    if accel.mode == MirrorMode::DirectFirst && accel.custom_mirror.is_none() {
        return zhuye_skills::install_from_github(repo, out_dir)
            .await
            .map_err(|e| HostError { msg: e.to_string() });
    }

    let raw_url = format!("https://raw.githubusercontent.com/{normalized}/HEAD/SKILL.md");
    let cands = resolve_github_candidates_with_mode(&raw_url, "SKILL.md", None, accel);
    let client = build_download_client().map_err(|msg| HostError { msg })?;

    if let Ok((raw, _)) = fetch_text_with_failover(&client, &cands, 2 * 1024 * 1024).await
        && let Ok(meta) = zhuye_skills::parse_skill_str(&raw)
    {
        enforce_scan(&normalized, &meta)?;
        let name = if meta.name.trim().is_empty() {
            normalized
                .split('/')
                .next_back()
                .unwrap_or("skill")
                .to_string()
        } else {
            meta.name.trim().to_string()
        };
        zhuye_skills::validate_skill_dir_name(&name)
            .map_err(|e| HostError { msg: e.to_string() })?;
        let dir = out_dir.join(&name);
        std::fs::create_dir_all(&dir).map_err(|e| HostError {
            msg: format!("创建技能目录失败: {e}"),
        })?;
        crate::persistence::write_atomic(&dir.join("SKILL.md"), raw.as_bytes()).map_err(|e| {
            HostError {
                msg: format!("写入 SKILL.md 失败: {e}"),
            }
        })?;
        return Ok(dir);
    }

    zhuye_skills::install_from_github(repo, out_dir)
        .await
        .map_err(|e| HostError { msg: e.to_string() })
}

/// 通过多路加速拉取 skills.sh 生态（GitHub codeload tarball）并整目录安装，过供应链扫描。
pub(crate) async fn install_market_skill_accel(
    source: &str,
    out_dir: &Path,
    accel: &DownloadAccelerationOptions,
) -> HostResult<PathBuf> {
    let parsed = zhuye_skills::normalize_market_source(source)
        .map_err(|e| HostError { msg: e.to_string() })?;
    if accel.mode == MirrorMode::DirectFirst && accel.custom_mirror.is_none() {
        return zhuye_skills::install_skill_from_market(source, out_dir)
            .await
            .map_err(|e| HostError { msg: e.to_string() });
    }

    let tarball_url = format!(
        "https://codeload.github.com/{}/{}/tar.gz/HEAD",
        parsed.owner, parsed.repo
    );
    let cands = resolve_github_candidates_with_mode(&tarball_url, "skill.tar.gz", None, accel);
    let client = build_download_client().map_err(|msg| HostError { msg })?;

    if let Ok(tmp) = tempfile::tempdir() {
        let archive_path = tmp.path().join("skill.tar.gz");
        if download_verified_file(&client, &cands, &archive_path, None, None, 100, None)
            .await
            .is_ok()
        {
            let unpack_dir = tmp.path().join("unpacked");
            let slug = parsed.slug.clone();
            let repo_name = parsed.repo.clone();
            let src_owned = source.to_string();
            let out_owned = out_dir.to_path_buf();
            // 修复原因/依据：归档解压、目录遍历与原子替换属于阻塞 I/O，必须移出异步 worker。
            let installed = tokio::task::spawn_blocking(move || -> HostResult<Option<PathBuf>> {
                if std::fs::create_dir_all(&unpack_dir).is_err()
                    || extract_tar_archive_safely(&archive_path, &unpack_dir).is_err()
                {
                    return Ok(None);
                }
                let Some(skill_dir) = find_skill_root(&unpack_dir, slug.as_deref()) else {
                    return Ok(None);
                };
                let raw =
                    std::fs::read_to_string(skill_dir.join("SKILL.md")).map_err(|e| HostError {
                        msg: format!("读取 SKILL.md 失败: {e}"),
                    })?;
                let meta = zhuye_skills::parse_skill_str(&raw).map_err(|e| HostError {
                    msg: format!("解析 SKILL.md 失败: {e}"),
                })?;
                enforce_scan(&src_owned, &meta)?;
                let name = if meta.name.trim().is_empty() {
                    slug.unwrap_or(repo_name)
                } else {
                    meta.name.trim().to_string()
                };
                zhuye_skills::validate_skill_dir_name(&name)
                    .map_err(|e| HostError { msg: e.to_string() })?;
                let target = out_owned.join(&name);
                stage_and_swap_dir(&skill_dir, &target)?;
                Ok(Some(target))
            })
            .await
            .map_err(|e| HostError {
                msg: format!("安装技能解压任务异常终止: {e}"),
            })??;
            if let Some(target) = installed {
                return Ok(target);
            }
        }
    }

    zhuye_skills::install_skill_from_market(source, out_dir)
        .await
        .map_err(|e| HostError { msg: e.to_string() })
}

fn enforce_scan(source: &str, meta: &zhuye_skills::SkillMeta) -> HostResult<()> {
    let report = zhuye_skills::scan_skill(&meta.body, &meta.tools);
    if report.is_blocked() {
        return Err(HostError {
            msg: format!("安全扫描拒绝安装 {source}: {}", report.summary()),
        });
    }
    Ok(())
}

fn find_skill_root(unpacked: &Path, slug: Option<&str>) -> Option<PathBuf> {
    let mut dirs = Vec::new();
    collect_skill_dirs(unpacked, 0, &mut dirs);
    if let Some(slug) = slug {
        if let Some(hit) = dirs.iter().find(|d| {
            d.file_name().and_then(|n| n.to_str()) == Some(slug)
                && d.parent()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    == Some("skills")
        }) {
            return Some(hit.clone());
        }
        return dirs
            .into_iter()
            .find(|d| d.file_name().and_then(|n| n.to_str()) == Some(slug));
    }
    // 两段式优先匹配解压根或唯一顶层子目录里的 SKILL.md。
    dirs.into_iter().min_by_key(|d| d.components().count())
}

fn collect_skill_dirs(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 5 {
        return;
    }
    if dir.join("SKILL.md").is_file() {
        out.push(dir.to_path_buf());
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            collect_skill_dirs(&entry.path(), depth + 1, out);
        }
    }
}

fn stage_and_swap_dir(src: &Path, target: &Path) -> HostResult<()> {
    let parent = target.parent().ok_or_else(|| HostError {
        msg: "无效技能目标路径".into(),
    })?;
    std::fs::create_dir_all(parent).map_err(|e| HostError {
        msg: format!("创建技能父目录失败: {e}"),
    })?;
    let name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("skill");
    let staging = parent.join(format!(".installing-{name}"));
    let old = parent.join(format!(".old-{name}"));
    let _ = std::fs::remove_dir_all(&staging);
    let _ = std::fs::remove_dir_all(&old);
    copy_dir_no_symlink(src, &staging)?;
    let swapped = std::fs::rename(target, &old);
    if let Err(e) = std::fs::rename(&staging, target) {
        if swapped.is_ok() {
            let _ = std::fs::rename(&old, target);
        }
        let _ = std::fs::remove_dir_all(&staging);
        return Err(HostError {
            msg: format!("替换技能目录失败: {e}"),
        });
    }
    let _ = std::fs::remove_dir_all(&old);
    Ok(())
}

fn copy_dir_no_symlink(src: &Path, dst: &Path) -> HostResult<()> {
    std::fs::create_dir_all(dst).map_err(|e| HostError {
        msg: format!("创建临时目录失败: {e}"),
    })?;
    for entry in std::fs::read_dir(src)
        .map_err(|e| HostError {
            msg: format!("读取目录失败: {e}"),
        })?
        .flatten()
    {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let file_name = entry.file_name();
        if file_name == "metadata.json" {
            continue;
        }
        let to = dst.join(file_name);
        if ft.is_dir() {
            copy_dir_no_symlink(&entry.path(), &to)?;
        } else if ft.is_file() {
            std::fs::copy(entry.path(), &to).map_err(|e| HostError {
                msg: format!("复制技能文件失败: {e}"),
            })?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_skill_root_prefers_slug_directory_and_falls_back_to_shallowest() {
        let tmp = tempfile::tempdir().unwrap();
        let nested_a = tmp.path().join("repo-main/skills/alpha");
        let nested_b = tmp.path().join("repo-main/skills/beta");
        std::fs::create_dir_all(&nested_a).unwrap();
        std::fs::create_dir_all(&nested_b).unwrap();
        std::fs::write(nested_a.join("SKILL.md"), "---\nname: alpha\n---\nbody").unwrap();
        std::fs::write(nested_b.join("SKILL.md"), "---\nname: beta\n---\nbody").unwrap();

        let hit = find_skill_root(tmp.path(), Some("beta")).unwrap();
        assert_eq!(hit, nested_b);

        let shallow = tmp.path().join("SKILL.md");
        std::fs::write(&shallow, "---\nname: root\n---\nbody").unwrap();
        let fallback = find_skill_root(tmp.path(), None).unwrap();
        assert_eq!(fallback, tmp.path());
    }

    #[test]
    fn stage_and_swap_dir_replaces_target_and_skips_metadata_and_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        let dst = tmp.path().join("out/my-skill");
        std::fs::create_dir_all(src.join("sub")).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        std::fs::write(src.join("SKILL.md"), "new skill").unwrap();
        std::fs::write(src.join("metadata.json"), "{\"skip\":true}").unwrap();
        std::fs::write(src.join("sub/helper.txt"), "ok").unwrap();
        std::fs::write(dst.join("stale.txt"), "old").unwrap();

        #[cfg(unix)]
        {
            let _ = std::os::unix::fs::symlink("/etc/passwd", src.join("escape"));
        }

        stage_and_swap_dir(&src, &dst).unwrap();
        assert_eq!(
            std::fs::read_to_string(dst.join("SKILL.md")).unwrap(),
            "new skill"
        );
        assert_eq!(
            std::fs::read_to_string(dst.join("sub/helper.txt")).unwrap(),
            "ok"
        );
        assert!(!dst.join("metadata.json").exists());
        assert!(!dst.join("escape").exists());
        assert!(!dst.join("stale.txt").exists());
    }
}
