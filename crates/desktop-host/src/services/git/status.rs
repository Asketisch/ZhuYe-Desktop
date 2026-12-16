//! `git status --porcelain=v1 --branch -z` 输出解析与单测。

use super::GitStatusEntry;

pub(crate) fn parse_status_z(
    output: &[u8],
) -> (
    Option<String>,
    Option<String>,
    u32,
    u32,
    Vec<GitStatusEntry>,
) {
    let mut branch: Option<String> = None;
    let mut upstream: Option<String> = None;
    let mut ahead = 0u32;
    let mut behind = 0u32;
    let mut entries: Vec<GitStatusEntry> = Vec::new();
    let mut records = output.split(|&b| b == 0);
    while let Some(record) = records.next() {
        let line = String::from_utf8_lossy(record);
        if let Some(rest) = line.strip_prefix("## ") {
            if let Some((b, after)) = rest.split_once("...") {
                branch = Some(b.to_string());
                if let Some((up, ab)) = after.split_once(' ') {
                    upstream = Some(up.to_string());
                    let ab = ab.trim_start_matches('[').trim_end_matches(']');
                    for part in ab.split(", ") {
                        if let Some(n) = part.strip_prefix("ahead ") {
                            ahead = n.parse().unwrap_or(0);
                        } else if let Some(n) = part.strip_prefix("behind ") {
                            behind = n.parse().unwrap_or(0);
                        }
                    }
                } else {
                    upstream = Some(after.to_string());
                }
            } else {
                branch = Some(rest.to_string());
            }
        } else if record.len() >= 3 {
            let status = &line[0..2];
            let path = line[3..].to_string();
            let old_path = if status.contains('R') || status.contains('C') {
                records
                    .next()
                    .map(|old| String::from_utf8_lossy(old).into_owned())
            } else {
                None
            };
            entries.push(GitStatusEntry {
                path,
                status: status.trim().to_string(),
                staged: !is_worktree_only(status),
                old_path,
                added: 0,
                removed: 0,
            });
        }
    }
    (branch, upstream, ahead, behind, entries)
}

fn is_worktree_only(status: &str) -> bool {
    matches!(status.as_bytes().first(), Some(b' ') | Some(b'?'))
}

#[cfg(test)]
mod tests {
    use super::{is_worktree_only, parse_status_z};

    #[test]
    fn porcelain_z_preserves_paths_and_upstream() {
        let (branch, upstream, ahead, behind, entries) = parse_status_z(
            b"## feature...origin/feature\0R  new -> name\0old\nname\0??  spaced \0",
        );
        assert_eq!(branch.as_deref(), Some("feature"));
        assert_eq!(upstream.as_deref(), Some("origin/feature"));
        assert_eq!((ahead, behind), (0, 0));
        assert_eq!(entries[0].path, "new -> name");
        assert_eq!(entries[0].old_path.as_deref(), Some("old\nname"));
        assert_eq!(entries[1].path, " spaced ");
        assert!(!entries[1].staged);
    }

    #[test]
    fn porcelain_index_column_drives_staged() {
        assert!(is_worktree_only(" M"));
        assert!(is_worktree_only("??"));
        assert!(!is_worktree_only("M "));
        assert!(!is_worktree_only("MM"));
        assert!(!is_worktree_only("AM"));
        assert!(!is_worktree_only("A "));
        assert!(!is_worktree_only("R "));
    }
}
