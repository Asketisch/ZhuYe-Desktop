//! 外部 Agent 会话历史发现、解析、预演与导入领域模块（UI 无关）。

pub mod goal_recovery;
pub mod session_title;
#[cfg(test)]
mod session_title_tests;

pub mod claude_code;
pub mod codex;
pub mod convert;
pub mod helpers;
pub mod model;
pub mod writer;

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use zhuye_protocol::RolloutRecord;

pub use self::convert::{imported_to_records, parse_zhuye_rollout_file, probe_zhuye_rollout};
pub use self::helpers::{collect_jsonl_recursive, derive_preview_from_entries, truncate_chars};
pub use self::model::{
    DiscoveredImportSession, Entry, ImportBatchReport, ImportError, ImportFailure, ImportOptions,
    ImportOutcome, ImportSkipped, ImportSourceKind, ImportWarning, ImportedSession, ImportedTurn,
    ImportedUsage, IrBlock, UserBlock,
};
pub use self::writer::{WriteReport, session_exists_in_base, write_session};

/// 嗅探单个 JSONL 文件所属的外部或原生会话格式。
pub fn sniff_format(path: &Path) -> Option<ImportSourceKind> {
    if !path.is_file() {
        return None;
    }
    if codex::probe(path) {
        return Some(ImportSourceKind::Codex);
    }
    if claude_code::probe(path) {
        return Some(ImportSourceKind::ClaudeCode);
    }
    if probe_zhuye_rollout(path) {
        return Some(ImportSourceKind::ZhuyeJsonl);
    }
    None
}

/// 扫描默认位置可导入的全部来源（`Auto` 同时扫描 `claude_code` 与 `"codex"`），并回填元数据与冲突状态。
pub fn discover_sessions(base: &Path, kind: ImportSourceKind) -> Vec<DiscoveredImportSession> {
    let home = self::helpers::user_home_dir();
    discover_sessions_with_home(base, home.as_deref(), kind)
}

/// 在显式指定主目录下扫描可导入来源并核对 `base` 中是否已存在（供测试彻底隔离 `$HOME`）。
pub fn discover_sessions_with_home(
    base: &Path,
    home: Option<&Path>,
    kind: ImportSourceKind,
) -> Vec<DiscoveredImportSession> {
    let mut paths = BTreeSet::new();
    if let Some(home_dir) = home {
        match kind {
            ImportSourceKind::Auto => {
                paths.extend(claude_code::discover_in(home_dir));
                paths.extend(codex::discover_in(home_dir));
            }
            ImportSourceKind::ClaudeCode => paths.extend(claude_code::discover_in(home_dir)),
            ImportSourceKind::Codex => paths.extend(codex::discover_in(home_dir)),
            ImportSourceKind::ZhuyeJsonl => {}
        }
    }
    let collected: Vec<PathBuf> = paths.into_iter().collect();
    inspect_paths(base, &collected, kind)
}

/// 解析一批指定路径（文件或目录，文件先去重），产出可供向导展示的只读摘要列表。
pub fn inspect_paths(
    base: &Path,
    inputs: &[PathBuf],
    kind_hint: ImportSourceKind,
) -> Vec<DiscoveredImportSession> {
    let mut files = BTreeSet::new();
    for p in inputs {
        if p.is_dir() {
            files.extend(collect_jsonl_recursive(p));
        } else if p.is_file() {
            files.insert(p.clone());
        }
    }

    let mut out = Vec::new();
    let opts = ImportOptions::default();
    for path in files {
        let Ok((session, _records)) = parse_source(&path, kind_hint, &opts) else {
            continue;
        };
        let turns = count_turns(&session);
        if turns == 0 && !matches!(session.kind, ImportSourceKind::ZhuyeJsonl) {
            continue;
        }
        let preview = derive_preview_from_entries(&session.entries, 90);
        let title = session
            .title
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| (!preview.is_empty()).then(|| truncate_chars(&preview, 48)))
            .unwrap_or_else(|| session.source_id.clone());
        let already_exists = session_exists_in_base(base, session.thread_id);
        out.push(DiscoveredImportSession {
            kind: session.kind,
            path,
            source_id: session.source_id,
            thread_id: session.thread_id.to_string(),
            title,
            preview,
            workspace: session.workspace,
            model: session.model,
            started_at: session.started_at,
            turns,
            already_exists,
        });
    }
    out.sort_by_key(|a| std::cmp::Reverse(a.started_at));
    out
}

/// 批量导入选定的文件清单到指定 Rollout 目录；单条失败不中断其余条目。
pub fn import_paths(
    base: &Path,
    paths: &[PathBuf],
    kind_hint: ImportSourceKind,
    opts: &ImportOptions,
) -> ImportBatchReport {
    let mut report = ImportBatchReport {
        dry_run: opts.dry_run,
        ..Default::default()
    };

    for path in paths {
        let display = path.display().to_string();
        let (mut session, records) = match parse_source(path, kind_hint, opts) {
            Ok(v) => v,
            Err(e) => {
                report.failed.push(ImportFailure {
                    source: display,
                    error: e.to_string(),
                });
                continue;
            }
        };

        let turns = count_turns(&session);
        if turns == 0 && !matches!(session.kind, ImportSourceKind::ZhuyeJsonl) {
            report.skipped.push(ImportSkipped {
                source: display,
                thread_id: session.source_id,
                reason: "会话无有效对话轮次".into(),
            });
            continue;
        }
        let preview = derive_preview_from_entries(&session.entries, 48);
        if session.title.as_deref().is_none_or(|t| t.trim().is_empty()) && !preview.is_empty() {
            session.title = Some(preview.clone());
        }
        let title = session
            .title
            .clone()
            .unwrap_or_else(|| session.source_id.clone());
        let warnings: Vec<String> = session.warnings.iter().map(ToString::to_string).collect();

        if opts.dry_run {
            if !opts.force && session_exists_in_base(base, session.thread_id) {
                report.skipped.push(ImportSkipped {
                    source: display,
                    thread_id: session.thread_id.to_string(),
                    reason: "已存在（未开启强制覆盖）".into(),
                });
            } else {
                report.imported.push(ImportOutcome {
                    source: display,
                    source_id: session.source_id,
                    thread_id: session.thread_id.to_string(),
                    kind: session.kind,
                    title,
                    workspace: session.workspace.clone(),
                    turns,
                    records: records.len(),
                    path: None,
                    warnings,
                });
            }
            continue;
        }

        match write_session(base, &session, &records, opts.force) {
            Ok(written) => {
                report.imported.push(ImportOutcome {
                    source: display,
                    source_id: session.source_id,
                    thread_id: session.thread_id.to_string(),
                    kind: session.kind,
                    title,
                    workspace: session.workspace.clone(),
                    turns,
                    records: written.records,
                    path: Some(written.path.display().to_string()),
                    warnings,
                });
            }
            Err(ImportError::AlreadyExists(tid)) => {
                report.skipped.push(ImportSkipped {
                    source: display,
                    thread_id: tid,
                    reason: "已存在（未开启强制覆盖）".into(),
                });
            }
            Err(e) => {
                report.failed.push(ImportFailure {
                    source: display,
                    error: e.to_string(),
                });
            }
        }
    }

    report
}

fn parse_source(
    path: &Path,
    kind_hint: ImportSourceKind,
    opts: &ImportOptions,
) -> Result<(ImportedSession, Vec<RolloutRecord>), ImportError> {
    let resolved = match kind_hint {
        ImportSourceKind::Auto => sniff_format(path)
            .ok_or_else(|| ImportError::UnknownFormat(path.display().to_string()))?,
        explicit => explicit,
    };

    match resolved {
        ImportSourceKind::ClaudeCode => {
            let session = claude_code::parse_file(path, opts)?;
            let records = imported_to_records(&session, opts);
            Ok((session, records))
        }
        ImportSourceKind::Codex => {
            let session = codex::parse_file(path, opts)?;
            let records = imported_to_records(&session, opts);
            Ok((session, records))
        }
        ImportSourceKind::ZhuyeJsonl => parse_zhuye_rollout_file(path),
        ImportSourceKind::Auto => unreachable!(),
    }
}

fn count_turns(session: &ImportedSession) -> usize {
    session
        .entries
        .iter()
        .filter(|e| matches!(e, Entry::Turn(_)))
        .count()
}
