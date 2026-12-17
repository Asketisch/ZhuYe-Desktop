//! Git 文件级增删行数统计与工作区组合 Diff 构造辅助函数。

use std::collections::HashMap;
use std::fs::File;
use std::io::Read as _;
use std::path::Path;

use super::{GitStatusEntry, run_git_at};
use crate::error::HostResult;

const MAX_UNTRACKED_STAT_BYTES: usize = 512 * 1024;
const MAX_UNTRACKED_PATCH_FILE_BYTES: usize = 256 * 1024;
const MAX_UNTRACKED_PATCH_TOTAL_BYTES: usize = 1024 * 1024;

/// 解析 `git diff --numstat -z` 输出为 `path -> (added, removed)` 映射。
pub(super) fn parse_numstat_z(stdout: &[u8]) -> HashMap<String, (usize, usize)> {
    let mut stats: HashMap<String, (usize, usize)> = HashMap::new();
    let mut records = stdout.split(|&b| b == 0);
    while let Some(rec) = records.next() {
        if rec.is_empty() {
            continue;
        }
        let s = String::from_utf8_lossy(rec);
        let Some((add_str, rest)) = s.split_once('\t') else {
            continue;
        };
        let Some((del_str, path_part)) = rest.split_once('\t') else {
            continue;
        };
        let added = add_str.trim().parse::<usize>().unwrap_or(0);
        let removed = del_str.trim().parse::<usize>().unwrap_or(0);
        // 重命名/复制在 `-z` 下输出 `<add>\t<del>\t\0<old_path>\0<new_path>\0`。
        let path = if path_part.is_empty() {
            let _old = records.next();
            let Some(new_raw) = records.next() else {
                continue;
            };
            String::from_utf8_lossy(new_raw).into_owned()
        } else {
            path_part.to_string()
        };
        if path.is_empty() {
            continue;
        }
        let entry = stats.entry(path).or_insert((0, 0));
        entry.0 = entry.0.saturating_add(added);
        entry.1 = entry.1.saturating_add(removed);
    }
    stats
}

/// 合并工作区与暂存区两份 numstat 统计。
pub(super) fn merge_numstats(
    mut base: HashMap<String, (usize, usize)>,
    extra: HashMap<String, (usize, usize)>,
) -> HashMap<String, (usize, usize)> {
    for (path, (add, rem)) in extra {
        let entry = base.entry(path).or_insert((0, 0));
        entry.0 = entry.0.saturating_add(add);
        entry.1 = entry.1.saturating_add(rem);
    }
    base
}

/// 统计未追踪文本文件的行数（跳过符号链接、二进制及超大文件）。
pub(super) fn count_untracked_text_lines(workspace: &Path, rel_path: &str) -> usize {
    let Some(bytes) = read_text_head(workspace, rel_path, MAX_UNTRACKED_STAT_BYTES) else {
        return 0;
    };
    count_bytes_lines(&bytes)
}

fn read_text_head(workspace: &Path, rel_path: &str, max_bytes: usize) -> Option<Vec<u8>> {
    let full = workspace.join(rel_path);
    let meta = std::fs::symlink_metadata(&full).ok()?;
    if !meta.file_type().is_file() {
        return None;
    }
    let file = File::open(&full).ok()?;
    let cap = (meta.len() as usize).min(max_bytes);
    let mut buf = Vec::with_capacity(cap);
    let mut limited = file.take((max_bytes + 1) as u64);
    limited.read_to_end(&mut buf).ok()?;
    if buf.len() > max_bytes || buf.contains(&0) {
        return None;
    }
    Some(buf)
}

fn count_bytes_lines(bytes: &[u8]) -> usize {
    if bytes.is_empty() {
        return 0;
    }
    let newlines = bytes.iter().filter(|&&b| b == b'\n').count();
    if bytes.ends_with(b"\n") {
        newlines
    } else {
        newlines + 1
    }
}

/// 为状态条目填充每文件新增/删除行数。
pub(super) fn populate_entry_stats(
    entries: &mut [GitStatusEntry],
    numstats: &HashMap<String, (usize, usize)>,
    workspace: Option<&Path>,
) {
    for entry in entries.iter_mut() {
        if entry.status == "??" {
            if let Some(ws) = workspace {
                entry.added = count_untracked_text_lines(ws, &entry.path);
                entry.removed = 0;
            }
        } else if let Some(&(add, rem)) = numstats.get(&entry.path) {
            entry.added = add;
            entry.removed = rem;
        }
    }
}

/// 采集指定本地仓库工作区 + 暂存区的 `git diff --numstat -z` 并写回条目统计。
pub(super) fn populate_local_status_stats_at(repo: &Path, entries: &mut [GitStatusEntry]) {
    if entries.is_empty() {
        return;
    }
    let has_tracked = entries.iter().any(|e| e.status != "??");
    let mut stats = HashMap::new();
    if has_tracked {
        if let Ok(out) = run_git_at(repo, &["diff", "--numstat", "-z"])
            && out.status.success()
        {
            stats = merge_numstats(stats, parse_numstat_z(&out.stdout));
        }
        if entries.iter().any(|e| e.staged)
            && let Ok(out) = run_git_at(repo, &["diff", "--numstat", "--cached", "-z"])
            && out.status.success()
        {
            stats = merge_numstats(stats, parse_numstat_z(&out.stdout));
        }
    }
    populate_entry_stats(entries, &stats, Some(repo));
}

/// 为未追踪文本文件合成统一 Diff 片段，便于在变更列表中内联展开审阅。
pub(super) fn build_untracked_patch(workspace: &Path, entries: &[GitStatusEntry]) -> String {
    let mut out = String::new();
    let mut total_bytes = 0usize;
    for entry in entries {
        if entry.status != "??" {
            continue;
        }
        if total_bytes >= MAX_UNTRACKED_PATCH_TOTAL_BYTES {
            break;
        }
        let Some(bytes) = read_text_head(workspace, &entry.path, MAX_UNTRACKED_PATCH_FILE_BYTES)
        else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        let lines: Vec<&str> = text
            .lines()
            .map(|l| l.strip_suffix('\r').unwrap_or(l))
            .collect();
        if lines.is_empty() {
            continue;
        }
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        let header = format!(
            "diff --git a/{p} b/{p}\nnew file mode 100644\n--- /dev/null\n+++ b/{p}\n@@ -0,0 +1,{n} @@\n",
            p = entry.path,
            n = lines.len()
        );
        out.push_str(&header);
        total_bytes = total_bytes.saturating_add(header.len());
        for line in lines {
            out.push('+');
            out.push_str(line);
            out.push('\n');
            total_bytes = total_bytes.saturating_add(line.len() + 2);
        }
    }
    out
}

/// 按显式本地仓库目录读取完整变更 Unified Diff。
pub fn git_working_tree_diff_at(repo: &Path, entries: &[GitStatusEntry]) -> HostResult<String> {
    let mut combined = String::new();
    let head_diff = run_git_at(repo, &["diff", "--no-color", "HEAD"])?;
    if head_diff.status.success() {
        combined.push_str(&String::from_utf8_lossy(&head_diff.stdout));
    } else {
        // 无 HEAD（首次提交前）分别读取暂存区与工作区。
        if let Ok(staged) = run_git_at(repo, &["diff", "--no-color", "--cached"])
            && staged.status.success()
        {
            combined.push_str(&String::from_utf8_lossy(&staged.stdout));
        }
        if let Ok(unstaged) = run_git_at(repo, &["diff", "--no-color"])
            && unstaged.status.success()
        {
            if !combined.is_empty() && !combined.ends_with('\n') {
                combined.push('\n');
            }
            combined.push_str(&String::from_utf8_lossy(&unstaged.stdout));
        }
    }
    let untracked = build_untracked_patch(repo, entries);
    if !untracked.is_empty() {
        if !combined.is_empty() && !combined.ends_with('\n') {
            combined.push('\n');
        }
        combined.push_str(&untracked);
    }
    Ok(combined)
}

/// 读取当前本地工作区完整变更 Unified Diff（含已暂存、未暂存与未追踪文本文件）。
pub fn git_working_tree_diff(
    agent: &crate::state::MinimalAgent,
    entries: &[GitStatusEntry],
) -> HostResult<String> {
    git_working_tree_diff_at(&agent.workspace(), entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_numstat_z_handles_standard_and_renames() {
        // NUL 紧跟数字时写作 `\x00`（`\00` 形似八进制转义，被 clippy::octal_escapes 拒绝）
        let raw = b"12\t3\tsrc/main.rs\0\t\0-\t-\tassets/logo.png\x000\t0\t\0old/a.rs\0new/b.rs\x005\t2\t\0r_old.rs\0r_new.rs\0";
        let stats = parse_numstat_z(raw);
        assert_eq!(stats.get("src/main.rs"), Some(&(12, 3)));
        assert_eq!(stats.get("assets/logo.png"), Some(&(0, 0)));
        assert_eq!(stats.get("new/b.rs"), Some(&(0, 0)));
        assert_eq!(stats.get("r_new.rs"), Some(&(5, 2)));
    }

    #[test]
    fn count_bytes_lines_handles_trailing_newline() {
        assert_eq!(count_bytes_lines(b""), 0);
        assert_eq!(count_bytes_lines(b"one"), 1);
        assert_eq!(count_bytes_lines(b"one\n"), 1);
        assert_eq!(count_bytes_lines(b"one\ntwo\nthree"), 3);
    }
}
