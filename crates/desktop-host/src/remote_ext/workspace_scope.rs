//! P2P 入站共享工作区白名单、路径归属校验与会话记录裁剪辅助模块。
//!
//! 所有来自 `zhuye-remote-host` 的文件、搜索、Git、会话列表/回放/快照、
//! 托管线程与 PTY 请求均必须经过本模块收口，避免违背「仅共享已打开工作区」契约。

use std::path::{Path, PathBuf};

use zhuye_protocol::RolloutRecord;

use super::local_http_rpc::{json_err, resolve_exact_existing_dir};
use crate::state::MinimalAgent;

/// 远程单次返回会话记录的最大条数（防止长会话挤爆内存与 IPC 16 MiB 帧）。
pub(crate) const MAX_REMOTE_RECORDS_COUNT: usize = 2_000;
/// 远程单次返回会话记录的 JSON 体积预算（8 MiB，严格低于 `remote-ipc` 16 MiB 上限）。
pub(crate) const MAX_REMOTE_RECORDS_BYTES: usize = 8 * 1024 * 1024;
/// 远程 `/v1/sessions` 默认与最大分页上限。
pub(crate) const DEFAULT_REMOTE_SESSIONS_LIMIT: usize = 100;
pub(crate) const MAX_REMOTE_SESSIONS_LIMIT: usize = 500;

/// 收集本机当前允许远程访问的规范化共享工作区根目录集合。
pub(crate) fn shared_workspace_roots(agent: &MinimalAgent) -> Vec<PathBuf> {
    if !agent.remote_config().share_workspaces {
        return Vec::new();
    }
    let mut roots = Vec::new();
    let mut push_dir = |p: &Path| {
        if !p.is_dir() {
            return;
        }
        let Ok(canon) = std::fs::canonicalize(p) else {
            return;
        };
        if canon.is_dir() && !roots.iter().any(|existing: &PathBuf| existing == &canon) {
            roots.push(canon);
        }
    };
    if let Ok(history) = agent.inner.host_workspace.list_history() {
        for item in history {
            if item.hidden || item.remote_host.is_some() {
                continue;
            }
            push_dir(Path::new(&item.path));
        }
    }
    if !agent.is_unassigned_workspace() {
        push_dir(&agent.workspace());
    }
    roots
}

/// 判断规范化路径是否严格等于任一共享工作区根目录。
pub(crate) fn is_exact_shared_root(canon_path: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|root| root == canon_path)
}

/// 判断规范化路径是否位于任一共享工作区根目录之内（按路径组件匹配，防前缀碰撞）。
pub(crate) fn is_path_in_shared_roots(canon_path: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|root| canon_path.starts_with(root))
}

/// 校验入站 `raw_ws`：开关开启、存在且严格属于共享工作区集合；写操作同时复核 `allow_remote_write`。
pub(crate) fn require_shared_workspace(
    agent: &MinimalAgent,
    raw_ws: &str,
    require_write: bool,
) -> Result<PathBuf, (u16, String)> {
    let cfg = agent.remote_config();
    if !cfg.share_workspaces {
        return Err(json_err(
            403,
            "workspace sharing is disabled on this device",
        ));
    }
    if require_write && !cfg.allow_remote_write {
        return Err(json_err(
            403,
            "remote write operations are disabled by peer",
        ));
    }
    let canon = resolve_exact_existing_dir(raw_ws)?;
    let roots = shared_workspace_roots(agent);
    if !is_exact_shared_root(&canon, &roots) {
        return Err(json_err(
            403,
            "workspace is not in shared workspace list on this device",
        ));
    }
    Ok(canon)
}

/// 校验目录浏览路径位于任一共享工作区或其子目录之内。
pub(crate) fn require_shared_subpath(
    agent: &MinimalAgent,
    raw_path: &str,
) -> Result<(PathBuf, Vec<PathBuf>), (u16, String)> {
    if !agent.remote_config().share_workspaces {
        return Err(json_err(
            403,
            "workspace sharing is disabled on this device",
        ));
    }
    let canon = resolve_exact_existing_dir(raw_path)?;
    let roots = shared_workspace_roots(agent);
    if !is_path_in_shared_roots(&canon, &roots) {
        return Err(json_err(
            403,
            "directory is outside shared workspaces on this device",
        ));
    }
    Ok((canon, roots))
}

/// 判断可选的会话工作区字符串是否落在共享根集合内（按等价路径匹配）。
pub(crate) fn session_ws_in_shared_roots(session_ws: Option<&str>, roots: &[PathBuf]) -> bool {
    let Some(raw) = session_ws.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let candidate = Path::new(raw);
    roots
        .iter()
        .any(|root| crate::workspace::same_path(root, candidate))
}

/// 从回放记录中提取首个 `SessionMeta.workspace`。
pub(crate) fn extract_session_meta_workspace(records: &[RolloutRecord]) -> Option<String> {
    records.iter().find_map(|r| match r {
        RolloutRecord::SessionMeta { workspace, .. } => workspace.clone(),
        _ => None,
    })
}

/// 核验已有历史会话归属的 `workspace` 是否在共享集合内，且可选匹配客户端请求的 `workspace`。
pub(crate) fn verify_session_workspace_access(
    roots: &[PathBuf],
    session_ws: Option<&str>,
    requested_ws: Option<&Path>,
) -> Result<(), (u16, String)> {
    let Some(raw) = session_ws.map(str::trim).filter(|s| !s.is_empty()) else {
        return Err(json_err(
            403,
            "session has no shared workspace binding on this device",
        ));
    };
    let sws = Path::new(raw);
    if !roots
        .iter()
        .any(|root| crate::workspace::same_path(root, sws))
    {
        return Err(json_err(
            403,
            "session workspace is not shared on this device",
        ));
    }
    if let Some(req) = requested_ws
        && !crate::workspace::same_path(sws, req)
    {
        return Err(json_err(
            403,
            "session does not belong to requested workspace",
        ));
    }
    Ok(())
}

/// 在保留首条 `SessionMeta` 的前提下，按条数与 JSON 字节上限从尾部**连续**裁剪回放记录。
pub(crate) fn cap_rollout_records_for_ipc(
    mut records: Vec<RolloutRecord>,
    max_bytes: usize,
    max_count: usize,
) -> (Vec<RolloutRecord>, bool) {
    if records.is_empty() {
        return (records, false);
    }
    let meta_idx = records
        .iter()
        .position(|r| matches!(r, RolloutRecord::SessionMeta { .. }));
    let mut sizes: Vec<usize> = records
        .iter()
        // 修复原因/依据：ReverseResponse::HttpReply 会对 JSON 再做一次字符串转义编码，按保守系数预留膨胀空间。
        .map(|r| serde_json::to_vec(r).map_or(0, |b| b.len().saturating_mul(2).saturating_add(16)))
        .collect();
    let total_est: usize = sizes.iter().copied().sum();
    if records.len() <= max_count && total_est <= max_bytes {
        return (records, false);
    }

    let meta_bytes = meta_idx.map_or(0, |i| sizes[i]);
    let meta_rec = meta_idx.map(|i| {
        sizes.remove(i);
        records.remove(i)
    });
    let mut budget = max_bytes.saturating_sub(meta_bytes);
    let mut kept_rev = Vec::new();
    let mut count_cap = if meta_rec.is_some() {
        max_count.saturating_sub(1)
    } else {
        max_count
    };
    for (rec, rec_len) in records.into_iter().zip(sizes).rev() {
        // 修复原因/依据：遇到超预算记录立即 break，避免单条超大记录突破 IPC 帧上限或造成 anchor_tail 断洞。
        if count_cap == 0 || rec_len > budget {
            break;
        }
        budget = budget.saturating_sub(rec_len);
        count_cap = count_cap.saturating_sub(1);
        kept_rev.push(rec);
    }
    if let Some(meta) = meta_rec {
        kept_rev.push(meta);
    }
    kept_rev.reverse();
    (kept_rev, true)
}

#[cfg(test)]
mod ipc_cap_tests {
    use super::cap_rollout_records_for_ipc;
    use zhuye_protocol::{MessageRole, RolloutRecord, TurnId};

    #[test]
    fn oversized_single_record_is_dropped_instead_of_breaking_frame_limit() {
        let huge = RolloutRecord::message(
            TurnId::new(),
            MessageRole::Assistant,
            serde_json::json!({ "text": "x".repeat(4096) }),
        );
        let (kept, truncated) = cap_rollout_records_for_ipc(vec![huge], 2048, 10);
        assert!(truncated);
        assert!(kept.is_empty());
    }
}
