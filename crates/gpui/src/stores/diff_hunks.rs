//! Unified diff hunk 解析与基于内容唯一锚定的逆向还原（对齐 `src/logic/input/diffHunks.ts`）。

use std::sync::OnceLock;

use regex::Regex;

/// 单个 Unified Diff hunk 的解析表示。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffHunk {
    pub old_start: usize,
    pub new_start: usize,
    pub removed: Vec<String>,
    pub added: Vec<String>,
    pub context_before: Vec<String>,
    pub context_after: Vec<String>,
    pub old_sequence: Vec<String>,
    pub new_sequence: Vec<String>,
    pub added_offsets: Vec<usize>,
    pub old_no_newline: bool,
    pub new_no_newline: bool,
}

static HEADER_RE: OnceLock<Regex> = OnceLock::new();

/// 解析完整的 unified diff 文本为 hunk 列表。
pub fn parse_unified_diff(diff: &str) -> Vec<DiffHunk> {
    let header_re = HEADER_RE.get_or_init(|| {
        Regex::new(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@").expect("valid hunk header")
    });
    let mut hunks = Vec::new();
    let mut current: Option<DiffHunk> = None;
    let mut old_count = 0usize;
    let mut new_count = 0usize;
    let mut last_kind = '\0';
    let mut changed = false;
    let mut complete = false;

    let finish =
        |hunks: &mut Vec<DiffHunk>, cur: &mut Option<DiffHunk>, done: bool, dirty: bool| {
            if let Some(h) = cur.take()
                && done
                && dirty
            {
                hunks.push(h);
            }
        };

    for raw_line in diff.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if let Some(caps) = header_re.captures(line) {
            finish(&mut hunks, &mut current, complete, changed);
            old_count = caps
                .get(2)
                .and_then(|m| m.as_str().parse().ok())
                .unwrap_or(1);
            new_count = caps
                .get(4)
                .and_then(|m| m.as_str().parse().ok())
                .unwrap_or(1);
            let old_start = caps[1].parse().unwrap_or(1);
            let new_start = caps[3].parse().unwrap_or(1);
            current = Some(DiffHunk {
                old_start,
                new_start,
                removed: Vec::new(),
                added: Vec::new(),
                context_before: Vec::new(),
                context_after: Vec::new(),
                old_sequence: Vec::new(),
                new_sequence: Vec::new(),
                added_offsets: Vec::new(),
                old_no_newline: false,
                new_no_newline: false,
            });
            changed = false;
            complete = old_count == 0 && new_count == 0;
            last_kind = '\0';
            continue;
        }
        let Some(cur) = current.as_mut() else {
            continue;
        };
        if line.starts_with("\\ No newline at end of file") {
            if last_kind == '-' || last_kind == ' ' {
                cur.old_no_newline = true;
            }
            if last_kind == '+' || last_kind == ' ' {
                cur.new_no_newline = true;
            }
            continue;
        }
        if complete {
            continue;
        }
        let mut chars = line.chars();
        let kind = chars.next().unwrap_or('\0');
        if kind != ' ' && kind != '+' && kind != '-' {
            current = None;
            continue;
        }
        let value = chars.as_str().to_string();
        if kind != '+' {
            cur.old_sequence.push(value.clone());
        }
        if kind != '-' {
            cur.new_sequence.push(value.clone());
        }
        match kind {
            '-' => {
                cur.removed.push(value);
                changed = true;
            }
            '+' => {
                cur.added_offsets.push(cur.new_sequence.len() - 1);
                cur.added.push(value);
                changed = true;
            }
            _ => {
                if changed {
                    cur.context_after.push(value);
                } else {
                    cur.context_before.push(value);
                }
            }
        }
        last_kind = kind;
        if cur.old_sequence.len() > old_count || cur.new_sequence.len() > new_count {
            current = None;
            continue;
        }
        complete = cur.old_sequence.len() == old_count && cur.new_sequence.len() == new_count;
    }

    finish(&mut hunks, &mut current, complete, changed);
    hunks
}

/// 通过内容唯一锚定逆向还原单个 hunk（找不到或存在歧义返回 `None`）。
pub fn apply_inverse_hunk(content: &str, hunk: &DiffHunk) -> Option<String> {
    let content_lines = split_keep_trailing(content);
    let target = &hunk.new_sequence;
    let positions = find_all(&content_lines, target);
    if positions.len() != 1 {
        return None;
    }
    let start = positions[0];
    let end = start + target.len();
    let at_eof = end == content_lines.len()
        || (end + 1 == content_lines.len() && content_lines.last().is_some_and(String::is_empty));
    if (hunk.old_no_newline || hunk.new_no_newline) && !at_eof {
        return None;
    }
    if hunk.new_no_newline && content.ends_with('\n') {
        return None;
    }
    let mut next = Vec::with_capacity(
        start + hunk.old_sequence.len() + content_lines.len().saturating_sub(end) + 1,
    );
    next.extend_from_slice(&content_lines[..start]);
    next.extend_from_slice(&hunk.old_sequence);
    next.extend_from_slice(&content_lines[end..]);
    if hunk.old_no_newline && next.last().is_some_and(String::is_empty) {
        next.pop();
    } else if hunk.new_no_newline && !hunk.old_no_newline {
        next.push(String::new());
    }
    Some(next.join("\n"))
}

/// 按逆序还原全部 hunk；任一块锚定失败即返回 `None`，避免部分写盘破坏文件。
pub fn apply_inverse_all(content: &str, hunks: &[DiffHunk]) -> Option<String> {
    let mut current = content.to_string();
    for hunk in hunks.iter().rev() {
        current = apply_inverse_hunk(&current, hunk)?;
    }
    Some(current)
}

/// 在文本中定位 hunk 的新增行起止行号（0 基左闭右开 `[start, end)`）。
pub fn locate_hunk(content: &str, hunk: &DiffHunk) -> Option<(usize, usize)> {
    let lines: Vec<String> = content.split('\n').map(str::to_string).collect();
    let positions = find_all(&lines, &hunk.new_sequence);
    if positions.len() != 1 {
        return None;
    }
    let start = positions[0];
    if let (Some(&first), Some(&last)) = (hunk.added_offsets.first(), hunk.added_offsets.last()) {
        Some((start + first, start + last + 1))
    } else {
        let at = start + hunk.context_before.len();
        Some((at, at))
    }
}

fn split_keep_trailing(content: &str) -> Vec<String> {
    if content.is_empty() {
        return vec![String::new()];
    }
    content.split('\n').map(str::to_string).collect()
}

fn find_all(haystack: &[String], target: &[String]) -> Vec<usize> {
    if target.is_empty() || target.len() > haystack.len() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for i in 0..=haystack.len() - target.len() {
        if haystack[i..i + target.len()] == target[..] {
            out.push(i);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_inverse_apply_roundtrips_cleanly() {
        let diff = "@@ -1,3 +1,3 @@\n line1\n-old\n+new\n line3";
        let hunks = parse_unified_diff(diff);
        assert_eq!(hunks.len(), 1);
        let edited = "line1\nnew\nline3\n";
        let restored = apply_inverse_hunk(edited, &hunks[0]).unwrap();
        assert_eq!(restored, "line1\nold\nline3\n");
    }

    #[test]
    fn find_all_returns_empty_when_target_empty_or_longer() {
        let hay = vec!["a".to_string()];
        assert!(find_all(&hay, &[]).is_empty());
        let long_target = vec!["a".to_string(), "b".to_string()];
        assert!(find_all(&hay, &long_target).is_empty());
    }
}
