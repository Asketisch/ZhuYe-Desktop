//! 会话派生（fork）、删除、归档/恢复、全树回放与 JSON 导出服务。

use std::path::{Path, PathBuf};

use zhuye_protocol::{
    EVENT_ID_NONE, Event, EventMsg, PermissionMode, RolloutRecord, SessionForkedEvent, ThreadId,
    TurnId,
};
use zhuye_rollout::index as rollout_index;

use super::list::archive_base;
use crate::error::{HostError, HostResult};
use crate::services::export::{exports_dir, write_export};
use crate::session_replay::{
    replay_for_export, replay_for_preload, replay_session, session_files, sessions_base,
};
use crate::state::MinimalAgent;

/// 基于历史会话 fork 出子会话，返回新分配的 child session id。
pub async fn fork_session(
    agent: &MinimalAgent,
    id: ThreadId,
    branch: Option<String>,
    up_to_turn_id: Option<TurnId>,
) -> HostResult<String> {
    let gate;
    let _operation;
    {
        let _transition = agent.lock_session_transition().await;
        gate = agent.sessions().gate_for(id);
        _operation = gate.acquire().await.map_err(HostError::from)?;
    }
    let base = sessions_base().ok_or_else(|| HostError {
        msg: "no home dir".into(),
    })?;
    let branch_name = {
        let raw = branch.unwrap_or_default();
        let trimmed = raw.trim().to_string();
        if trimmed.is_empty() || trimmed == "manual" {
            let parent_title = super::list::session_display_title_in_base(&base, id)
                .unwrap_or_else(|| id.to_string().chars().take(8).collect());
            format!("{parent_title} (分叉)")
        } else {
            trimmed
        }
    };
    let branch_for_marker = branch_name.clone();
    let child_id = tokio::task::spawn_blocking(move || {
        rollout_index::fork_with_history(&base, id, &branch_for_marker, up_to_turn_id.as_ref())
    })
    .await
    .map_err(|e| HostError {
        msg: format!("fork task failed: {e}"),
    })?
    .map_err(HostError::from)?;

    if let Some(base) = sessions_base() {
        let named = base.join("_names").join(format!("{child_id}.name"));
        if super::sidecar::reject_links(&named).is_ok() {
            let _ = rollout_index::rename_session(&base, child_id, &branch_name);
        }
    }
    // 桌面分叉走 sessions 服务，当前 rollout 后端不支持 Op::ForkAtTurn；
    // 成功后仍广播 session_forked，供界面刷新列表并让使用路径观察到该事件。
    agent.sessions().emit_session_event(Event::new(
        EVENT_ID_NONE,
        EventMsg::SessionForked(SessionForkedEvent {
            parent_session_id: id,
            child_session_id: child_id,
            fork_turn_id: up_to_turn_id.map(|turn| turn.to_string()),
            branch_name: Some(branch_name),
            git_commit_sha: None,
            restored_files: 0,
        }),
    ));
    Ok(child_id.to_string())
}

/// 删除或归档失败后，用剩余记录恢复原活动会话。
async fn restore_after_failed_operation(
    agent: &MinimalAgent,
    id: ThreadId,
    mode: Option<PermissionMode>,
    error: HostError,
) -> HostError {
    let Some(mode) = mode else {
        return error;
    };
    let restored = match replay_for_preload(&id).await {
        Ok(preload) => agent.sessions().rebind(agent, id, preload, Some(mode)),
        Err(error) => Err(error),
    };
    match restored {
        Ok(()) => error,
        Err(restore_error) => HostError {
            msg: format!(
                "{}; failed to restore active session: {restore_error:#}",
                error.msg
            ),
        },
    }
}

/// 删除 session（全部 rollout JSONL、自定义名、AI 标题与旧布局目录）。
pub async fn delete_session(agent: &MinimalAgent, id: ThreadId) -> HostResult<()> {
    let _config = agent.inner.config_write_lock.lock().await;
    let _transition = agent.lock_session_transition().await;
    let base = sessions_base().ok_or_else(|| HostError {
        msg: "no home dir".into(),
    })?;
    let mode = agent.sessions().deactivate_session(agent, id).await;
    let removed = match delete_session_paths(&base, &id) {
        Ok(removed) => removed,
        Err(error) => return Err(restore_after_failed_operation(agent, id, mode, error).await),
    };
    if removed > 0 {
        tracing::info!("[zhuye-gui] deleted session {} ({} paths)", id, removed);
    } else {
        tracing::debug!("[zhuye-gui] delete_session: {} not found (no-op)", id);
    }
    if agent.bound_session_id().is_none()
        && agent
            .current_thread()
            .is_some_and(|t| t.cancel_token().is_cancelled())
    {
        let _ = agent.sessions().unbind_foreground(agent, true);
    }
    Ok(())
}

/// 归档 session（从 `~/.zhuye/sessions` 整树相对路径搬移到 `sessions-archive`）。
pub async fn archive_session(agent: &MinimalAgent, id: ThreadId) -> HostResult<()> {
    let _config = agent.inner.config_write_lock.lock().await;
    let _transition = agent.lock_session_transition().await;
    let base = sessions_base().ok_or_else(|| HostError {
        msg: "no home dir".into(),
    })?;
    let archive = archive_base().ok_or_else(|| HostError {
        msg: "no home dir".into(),
    })?;
    let mode = agent.sessions().deactivate_session(agent, id).await;
    let moved = match move_session_tree(&base, &archive, &id) {
        Ok(moved) => moved,
        Err(error) => return Err(restore_after_failed_operation(agent, id, mode, error).await),
    };
    if moved > 0 {
        tracing::info!("[zhuye-gui] archived session {} ({} paths)", id, moved);
    } else {
        tracing::debug!("[zhuye-gui] archive_session: {} not found (no-op)", id);
    }
    if agent.bound_session_id().is_none()
        && agent
            .current_thread()
            .is_some_and(|t| t.cancel_token().is_cancelled())
    {
        let _ = agent.sessions().unbind_foreground(agent, true);
    }
    Ok(())
}

/// 恢复归档 session（搬回 `~/.zhuye/sessions` 原相对路径）。
pub async fn unarchive_session(agent: &MinimalAgent, id: ThreadId) -> HostResult<()> {
    let _config = agent.inner.config_write_lock.lock().await;
    let _transition = agent.lock_session_transition().await;
    if agent.bound_session_id() == Some(id) {
        return Err(HostError {
            msg: "Cannot restore an archived session while the same session is active; switch sessions first".into(),
        });
    }
    let archive = archive_base().ok_or_else(|| HostError {
        msg: "no home dir".into(),
    })?;
    let base = sessions_base().ok_or_else(|| HostError {
        msg: "no home dir".into(),
    })?;
    let moved = move_session_tree(&archive, &base, &id)?;
    if moved > 0 {
        tracing::info!("[zhuye-gui] unarchived session {} ({} paths)", id, moved);
    } else {
        tracing::debug!("[zhuye-gui] unarchive_session: {} not found (no-op)", id);
    }
    Ok(())
}

/// 全树按时间序回放指定会话的全部 `RolloutRecord`。
pub async fn replay_session_records(id: ThreadId) -> HostResult<Vec<RolloutRecord>> {
    let base = sessions_base().ok_or_else(|| HostError {
        msg: "no home dir".into(),
    })?;
    replay_session(&base, &id).await.map_err(HostError::from)
}

/// 将指定会话导出为 `~/.zhuye/exports/<id>.json`，返回生成路径。
pub async fn export_session_json(id: ThreadId) -> HostResult<String> {
    let export_dir = exports_dir()?;
    std::fs::create_dir_all(&export_dir).map_err(HostError::from)?;
    let dest = export_dir.join(format!("{id}.json"));
    let records = replay_for_export(&id).await.map_err(HostError::from)?;
    let json = serde_json::to_string_pretty(&records).map_err(|e| HostError {
        msg: format!("json: {e}"),
    })?;
    write_export(&dest, |file| {
        std::io::Write::write_all(file, json.as_bytes())
    })
    .map_err(HostError::from)?;
    Ok(dest.to_string_lossy().into_owned())
}

pub(super) fn move_session_tree(from: &Path, to: &Path, id: &ThreadId) -> HostResult<usize> {
    let mut sources = session_files(from, id)?;
    for (dir, extension) in [("_names", "name"), ("_titles", "title"), ("_goals", "goal")] {
        let path = from.join(dir).join(format!("{id}.{extension}"));
        if path.exists() {
            sources.push(path);
        }
    }
    let mut moves = Vec::with_capacity(sources.len());
    for path in sources {
        let rel = path
            .strip_prefix(from)
            .map_err(|e| HostError { msg: e.to_string() })?;
        let target = to.join(rel);
        match std::fs::symlink_metadata(&target) {
            Ok(_) => {
                return Err(HostError {
                    msg: format!("session destination already exists: {}", target.display()),
                });
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        moves.push((path, target));
    }
    move_session_files(&moves, move_file)?;
    Ok(moves.len())
}

pub(super) fn move_session_files(
    moves: &[(PathBuf, PathBuf)],
    mut mover: impl FnMut(&Path, &Path) -> HostResult<()>,
) -> HostResult<()> {
    for (index, (source, target)) in moves.iter().enumerate() {
        if let Err(error) = mover(source, target) {
            let mut failures = Vec::new();
            for (original, moved) in moves[..index].iter().rev() {
                if let Err(rollback) = move_file(moved, original) {
                    failures.push(format!("{}: {}", moved.display(), rollback.msg));
                }
            }
            return Err(HostError {
                msg: if failures.is_empty() {
                    error.msg
                } else {
                    format!("{}; rollback failed for {}", error.msg, failures.join(", "))
                },
            });
        }
    }
    Ok(())
}

pub(super) fn move_file(src: &Path, dest: &Path) -> HostResult<()> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match std::fs::hard_link(src, dest) {
        Ok(()) => remove_moved_source(src, dest),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(e.into()),
        Err(_) => {
            let mut source = std::fs::File::open(src)?;
            let mut target = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(dest)?;
            let result = std::io::copy(&mut source, &mut target)
                .and_then(|_| target.set_permissions(source.metadata()?.permissions()));
            drop(target);
            if let Err(error) = result {
                let _ = std::fs::remove_file(dest);
                return Err(error.into());
            }
            remove_moved_source(src, dest)
        }
    }
}

fn remove_moved_source(src: &Path, dest: &Path) -> HostResult<()> {
    std::fs::remove_file(src).map_err(|error| HostError {
        msg: format!(
            "failed to remove {} after copying to {}: {error}; destination retained",
            src.display(),
            dest.display()
        ),
    })
}

pub(super) fn delete_session_paths(base: &Path, id: &ThreadId) -> HostResult<usize> {
    let mut removed = 0usize;
    for path in session_files(base, id)? {
        std::fs::remove_file(&path).map_err(HostError::from)?;
        removed += 1;
    }
    for (dir, extension) in [("_names", "name"), ("_titles", "title"), ("_goals", "goal")] {
        let sidecar = base.join(dir).join(format!("{id}.{extension}"));
        if sidecar.exists() {
            std::fs::remove_file(&sidecar).map_err(HostError::from)?;
            removed += 1;
        }
    }
    let dir = base.join(id.to_string());
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(HostError::from)?;
        removed += 1;
    }
    Ok(removed)
}
