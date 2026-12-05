//! UI 层统一轻量模糊匹配与候选排序工具（供斜杠浮层、`@` 引用浮层与 ⌘K 命令面板共享）。

/// 对输入查询串与候选字符串做轻量模糊打分（精确=200、前缀=100、子串=60、有序子序列按连续命中计分）。
/// 返回 `None` 表示未命中，`Some(score)` 分值越高越匹配。
pub fn fuzzy_score(query: &str, candidate: &str) -> Option<i32> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return Some(0);
    }
    let text = candidate.to_ascii_lowercase();
    if text == q {
        return Some(200);
    }
    if text.starts_with(&q) {
        return Some(100);
    }
    if text.contains(&q) {
        return Some(60);
    }
    let q_chars: Vec<char> = q.chars().collect();
    let mut qi = 0usize;
    let mut run = 0i32;
    let mut best_run = 0i32;
    let mut score = 0i32;
    let mut first_hit: Option<usize> = None;
    let mut last_hit: usize = 0;

    for (idx, ch) in text.chars().enumerate() {
        if qi < q_chars.len() && ch == q_chars[qi] {
            if first_hit.is_none() {
                first_hit = Some(idx);
            }
            last_hit = idx;
            run += 1;
            best_run = best_run.max(run);
            score += 1 + if run > 1 { 2 * (run - 1) } else { 0 };
            qi += 1;
        } else {
            run = 0;
        }
    }
    if qi < q_chars.len() {
        return None;
    }
    if best_run == q_chars.len() as i32 {
        score += 12;
    }
    if let Some(first) = first_hit
        && last_hit.saturating_sub(first) + 1 == q_chars.len()
    {
        score += 8;
    }
    Some(score)
}

/// 在多个候选键（名称、别名、关键词等）中取最高模糊得分。
pub fn best_fuzzy_score<S: AsRef<str>>(
    query: &str,
    keys: impl IntoIterator<Item = S>,
) -> Option<i32> {
    let mut best: Option<i32> = None;
    for key in keys {
        if let Some(score) = fuzzy_score(query, key.as_ref()) {
            best = Some(best.map_or(score, |prev| prev.max(score)));
        }
    }
    best
}

/// 按得分函数过滤候选集并在非空查询时按降序稳定排名，随后截断至 `limit`。
pub fn fuzzy_rank<T>(
    query: &str,
    items: impl IntoIterator<Item = T>,
    limit: usize,
    mut scorer: impl FnMut(&str, &T) -> Option<i32>,
) -> Vec<T> {
    let mut hits: Vec<(i32, T)> = items
        .into_iter()
        .filter_map(|item| scorer(query, &item).map(|score| (score, item)))
        .collect();
    if !query.trim().is_empty() {
        hits.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    }
    hits.truncate(limit);
    hits.into_iter().map(|(_, item)| item).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_beats_prefix_substring_and_subsequence() {
        let exact = fuzzy_score("plan", "plan").unwrap();
        let prefix = fuzzy_score("plan", "plan-mode").unwrap();
        let substr = fuzzy_score("plan", "exit-plan").unwrap();
        let subseq = fuzzy_score("pln", "exit-plan").unwrap();
        assert!(exact > prefix);
        assert!(prefix > substr);
        assert!(substr > subseq);
        assert!(fuzzy_score("zzz", "exit-plan").is_none());
    }

    #[test]
    fn fuzzy_rank_preserves_order_on_empty_query_and_truncates() {
        let items = vec!["beta", "alpha", "gamma", "delta"];
        let empty_ranked = fuzzy_rank("   ", items.clone(), 2, |q, s| fuzzy_score(q, s));
        assert_eq!(empty_ranked, vec!["beta", "alpha"]);

        let ranked = fuzzy_rank("a", items, 4, |q, s| fuzzy_score(q, s));
        assert_eq!(ranked[0], "alpha");
    }
}
