//! 工作区源码 grep 与 BM25 相关性检索服务。

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::files::{resolve_under_workspace, should_skip};
use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileSearchHit {
    pub path: String,
    pub line: usize,
    pub context: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileSearchResult {
    pub root: String,
    pub query: String,
    pub hits: Vec<FileSearchHit>,
    pub truncated: bool,
}

/// 搜索排序方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SearchRank {
    /// 子串匹配（默认，快）。
    #[default]
    Substring,
    /// BM25 相关性排序 —— 与 agent 的 grep 工具同口径（`k1=1.2`, `b=0.75`）。
    Bm25,
}

const BM25_K1: f64 = 1.2;
const BM25_B: f64 = 0.75;
const BM25_CANDIDATE_LIMIT: usize = 20_000;

/// 在当前工作区沙盒内按子串或 BM25 检索文件内容。
pub fn search_files(
    agent: &MinimalAgent,
    query: &str,
    path: Option<&str>,
    max_results: Option<usize>,
    rank: Option<SearchRank>,
) -> HostResult<FileSearchResult> {
    search_files_at(&agent.workspace(), query, path, max_results, rank)
}

/// 按显式工作区根目录检索工作区沙盒内文件内容。
pub fn search_files_at(
    workspace: &Path,
    query: &str,
    path: Option<&str>,
    max_results: Option<usize>,
    rank: Option<SearchRank>,
) -> HostResult<FileSearchResult> {
    let root = resolve_under_workspace(workspace, path.unwrap_or(""))?;
    if !root.is_dir() {
        return Err(HostError {
            msg: format!("not a directory: {}", root.display()),
        });
    }
    let cap = max_results.unwrap_or(200).clamp(1, 500);
    if query.trim().is_empty() {
        return Ok(FileSearchResult {
            root: root.display().to_string(),
            query: query.to_string(),
            hits: Vec::new(),
            truncated: false,
        });
    }
    if rank.unwrap_or_default() == SearchRank::Bm25 {
        return Ok(bm25_search(&root, query, cap));
    }
    let mut hits = Vec::new();
    let mut truncated = false;
    search_walk(&root, query, cap, &mut hits, &mut truncated);
    Ok(FileSearchResult {
        root: root.display().to_string(),
        query: query.to_string(),
        hits,
        truncated,
    })
}

/// 异步双模工作区源码搜索（前景为远程会话时自动切换 SSH 或 Tailscale 检索）。
pub async fn search_files_async(
    agent: &MinimalAgent,
    query: &str,
    path: Option<&str>,
    max_results: Option<usize>,
    rank: Option<SearchRank>,
) -> HostResult<FileSearchResult> {
    if let Some(target) = crate::state::remote::foreground_remote_target_kind(agent).await {
        return if target.is_tailscale {
            crate::remote_ext::call_workspace_rpc(
                agent,
                &target.host_key,
                &target.cwd,
                zhuye_remote_ipc::WorkspaceRpcKind::Search {
                    query: query.to_string(),
                    path: path.map(ToOwned::to_owned),
                    max_results,
                    rank: rank.and_then(|r| serde_json::to_value(r).ok()),
                },
            )
            .await
        } else {
            super::files::remote::remote_search_files(
                agent,
                &target.host_key,
                &target.cwd,
                query,
                path,
                max_results,
                rank,
            )
            .await
        };
    }
    let agent_c = agent.clone();
    let q_owned = query.to_string();
    let p_owned = path.map(ToOwned::to_owned);
    tokio::task::spawn_blocking(move || {
        search_files(&agent_c, &q_owned, p_owned.as_deref(), max_results, rank)
    })
    .await
    .map_err(|e| HostError {
        msg: format!("search_files task aborted: {e}"),
    })?
}

pub fn bm25_search(root: &Path, query: &str, cap: usize) -> FileSearchResult {
    let terms = zhuye_tools::bm25::tokenize(query);
    let mut candidates: Vec<(String, usize, String)> = Vec::new();
    if !terms.is_empty() {
        collect_candidates(root, &terms, &mut candidates);
    }
    let pairs: Vec<(usize, String)> = candidates
        .iter()
        .enumerate()
        .map(|(i, (_, _, line))| (i, line.clone()))
        .collect();
    let ranked = zhuye_tools::bm25::rank_lines(&terms, &pairs, BM25_K1, BM25_B);
    let truncated = ranked.len() > cap || candidates.len() >= BM25_CANDIDATE_LIMIT;
    let hits: Vec<FileSearchHit> = ranked
        .into_iter()
        .take(cap)
        .map(|h| {
            let (file, line_no, _) = &candidates[h.line_no];
            FileSearchHit {
                path: file.clone(),
                line: *line_no,
                context: h.line.chars().take(240).collect(),
            }
        })
        .collect();
    FileSearchResult {
        root: root.display().to_string(),
        query: query.to_string(),
        hits,
        truncated,
    }
}

const MAX_SEARCH_DEPTH: usize = 32;
const MAX_VISITED_FILES: usize = 10_000;

fn collect_candidates(dir: &Path, terms: &[String], candidates: &mut Vec<(String, usize, String)>) {
    let mut visited = 0usize;
    collect_candidates_inner(dir, terms, 0, &mut visited, candidates);
}

fn collect_candidates_inner(
    dir: &Path,
    terms: &[String],
    depth: usize,
    visited: &mut usize,
    candidates: &mut Vec<(String, usize, String)>,
) {
    if candidates.len() >= BM25_CANDIDATE_LIMIT
        || depth > MAX_SEARCH_DEPTH
        || *visited >= MAX_VISITED_FILES
    {
        return;
    }
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = read.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        if candidates.len() >= BM25_CANDIDATE_LIMIT || *visited >= MAX_VISITED_FILES {
            return;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if should_skip(&name) {
            continue;
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        // 严禁跟随符号链接遍历，防软链循环与沙盒外目录读取。
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        if ft.is_dir() {
            collect_candidates_inner(&path, terms, depth + 1, visited, candidates);
        } else if ft.is_file() && entry.metadata().is_ok_and(|meta| meta.len() < 512 * 1024) {
            *visited += 1;
            let Ok(content) = std::fs::read_to_string(&path) else {
                continue;
            };
            for (i, line) in content.lines().enumerate() {
                let lower = line.to_lowercase();
                if terms.iter().any(|t| lower.contains(t.as_str())) {
                    candidates.push((path.display().to_string(), i + 1, line.to_string()));
                    if candidates.len() >= BM25_CANDIDATE_LIMIT {
                        return;
                    }
                }
            }
        }
    }
}

pub(super) fn search_walk(
    dir: &Path,
    query: &str,
    cap: usize,
    hits: &mut Vec<FileSearchHit>,
    truncated: &mut bool,
) {
    if query.trim().is_empty() || *truncated {
        return;
    }
    let query_lower = query.to_lowercase();
    let mut visited = 0usize;
    search_walk_inner(dir, &query_lower, 0, &mut visited, cap, hits, truncated);
}

fn search_walk_inner(
    dir: &Path,
    query_lower: &str,
    depth: usize,
    visited: &mut usize,
    cap: usize,
    hits: &mut Vec<FileSearchHit>,
    truncated: &mut bool,
) {
    if *truncated || depth > MAX_SEARCH_DEPTH {
        return;
    }
    if *visited >= MAX_VISITED_FILES {
        *truncated = true;
        return;
    }
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = read.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        if *truncated {
            return;
        }
        if *visited >= MAX_VISITED_FILES {
            *truncated = true;
            return;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if should_skip(&name) {
            continue;
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        if ft.is_dir() {
            search_walk_inner(&path, query_lower, depth + 1, visited, cap, hits, truncated);
        } else if ft.is_file() && entry.metadata().is_ok_and(|meta| meta.len() < 512 * 1024) {
            *visited += 1;
            search_file_lower(&path, query_lower, hits, cap, truncated);
        }
    }
}

#[cfg(test)]
pub(super) fn search_file(
    path: &Path,
    query: &str,
    hits: &mut Vec<FileSearchHit>,
    cap: usize,
    truncated: &mut bool,
) {
    if query.trim().is_empty() || *truncated {
        return;
    }
    let query_lower = query.to_lowercase();
    search_file_lower(path, &query_lower, hits, cap, truncated);
}

fn search_file_lower(
    path: &Path,
    query_lower: &str,
    hits: &mut Vec<FileSearchHit>,
    cap: usize,
    truncated: &mut bool,
) {
    if *truncated {
        return;
    }
    let Ok(content) = std::fs::read_to_string(path) else {
        return;
    };
    for (i, line) in content.lines().enumerate() {
        if line.to_lowercase().contains(query_lower) {
            if hits.len() >= cap {
                *truncated = true;
                return;
            }
            hits.push(FileSearchHit {
                path: path.display().to_string(),
                line: i + 1,
                context: line.chars().take(240).collect(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bm25_reports_when_results_exceed_cap() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("sample.txt"), "needle one\nneedle two\n").unwrap();
        let result = bm25_search(dir.path(), "needle", 1);
        assert_eq!(result.hits.len(), 1);
        assert!(result.truncated);
        assert!(!bm25_search(dir.path(), "needle", 2).truncated);
    }

    #[test]
    fn search_file_basic() {
        let dir = tempdir();
        let p = dir.join("sample.rs");
        std::fs::write(&p, "fn main() {\n    println!(\"hi\");\n}\n").unwrap();
        let mut hits = Vec::new();
        let mut truncated = false;
        search_file(&p, "println", &mut hits, 10, &mut truncated);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].line, 2);
        assert!(!truncated);
    }

    #[test]
    fn substring_truncation_requires_an_extra_match() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("sample.txt"), "needle one\nneedle two\n").unwrap();
        for (query, cap, expected_hits, expected_truncated) in [
            ("needle", 2, 2, false),
            ("needle", 1, 1, true),
            ("needle", 0, 0, true),
            ("missing", 0, 0, false),
        ] {
            let mut hits = Vec::new();
            let mut truncated = false;
            search_walk(dir.path(), query, cap, &mut hits, &mut truncated);
            assert_eq!(hits.len(), expected_hits);
            assert_eq!(truncated, expected_truncated);
        }
    }

    #[test]
    fn search_walk_skips_target() {
        let dir = tempdir();
        std::fs::create_dir_all(dir.join("target")).unwrap();
        std::fs::write(dir.join("target").join("ignored.rs"), "println!();").unwrap();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src").join("main.rs"), "fn main() { }").unwrap();
        let mut hits = Vec::new();
        let mut truncated = false;
        search_walk(&dir, "main", 10, &mut hits, &mut truncated);
        assert_eq!(hits.len(), 1);
        assert_eq!(
            std::path::Path::new(&hits[0].path).file_name(),
            Some(std::ffi::OsStr::new("main.rs"))
        );
        assert_eq!(
            std::path::Path::new(&hits[0].path)
                .parent()
                .and_then(std::path::Path::file_name),
            Some(std::ffi::OsStr::new("src"))
        );
    }

    fn tempdir() -> std::path::PathBuf {
        let base = std::env::temp_dir().join(format!("zhuye-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&base).unwrap();
        base
    }
}
