//! 检查器「上下文窗口」卡片核心领域类型、格式化与比例校准纯函数。

use std::collections::BTreeMap;

use crate::stores::types::TokenPoint;

/// 400 格华夫网格总格数（每格代表当前上下文窗口的 1/400）。
pub const WAFFLE_CELLS: usize = 400;
/// 每个类目最多保留的独立明细条数（超出部分归并为一个汇总项）。
pub(super) const MAX_PART_ITEMS: usize = 24;

/// 上下文窗口类目枚举（固定展示序）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CtxPartKind {
    System,
    Tools,
    Skills,
    Memory,
    Files,
    Results,
    Chat,
}

impl CtxPartKind {
    pub const ALL: [Self; 7] = [
        Self::System,
        Self::Tools,
        Self::Skills,
        Self::Memory,
        Self::Files,
        Self::Results,
        Self::Chat,
    ];

    pub const fn key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Tools => "tools",
            Self::Skills => "skills",
            Self::Memory => "memory",
            Self::Files => "files",
            Self::Results => "results",
            Self::Chat => "chat",
        }
    }

    pub const fn label_i18n(self) -> &'static str {
        match self {
            Self::System => "contextWindow.part.system",
            Self::Tools => "contextWindow.part.tools",
            Self::Skills => "contextWindow.part.skills",
            Self::Memory => "contextWindow.part.memory",
            Self::Files => "contextWindow.part.files",
            Self::Results => "contextWindow.part.results",
            Self::Chat => "contextWindow.part.chat",
        }
    }

    pub const fn note_i18n(self) -> &'static str {
        match self {
            Self::System => "contextWindow.note.system",
            Self::Tools => "contextWindow.note.tools",
            Self::Skills => "contextWindow.note.skills",
            Self::Memory => "contextWindow.note.memory",
            Self::Files => "contextWindow.note.files",
            Self::Results => "contextWindow.note.results",
            Self::Chat => "contextWindow.note.chat",
        }
    }
}

/// 类目内的单个条目（文件、工具、轮次、提示词块或合并摘要）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CtxItem {
    pub name: String,
    pub tag: &'static str,
    pub count: u32,
    pub tokens: u32,
}

impl CtxItem {
    pub fn single(name: impl Into<String>, tag: &'static str, tokens: u32) -> Self {
        Self {
            name: name.into(),
            tag,
            count: 1,
            tokens,
        }
    }
}

/// 单个类目及其所含条目集合。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CtxPart {
    pub kind: CtxPartKind,
    pub tokens: u32,
    pub items: Vec<CtxItem>,
}

/// 上下文水位健康度等级。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CtxHealth {
    Ok,
    Warn,
    Bad,
}

/// 计数口径三态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CtxCountState {
    Live,
    Counted,
    Estimated,
}

/// 完整上下文窗口卡的数据快照。
#[derive(Debug, Clone, PartialEq)]
pub struct CtxWindowData {
    pub provider: String,
    pub model: String,
    pub session_crumbs: String,
    pub count_state: CtxCountState,
    pub used_tokens: u64,
    pub window_tokens: u64,
    pub turns_count: usize,
    pub cache_read: u32,
    pub cache_total: u32,
    pub has_cache_data: bool,
    pub headroom_requests: Option<u32>,
    pub compacted_note: bool,
    pub parts: Vec<CtxPart>,
    pub series: Vec<TokenPoint>,
}

/// 400 格华夫网格中的单格归属。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CtxGridCell {
    pub kind: CtxPartKind,
    pub item_index: usize,
}

/// 格式化紧凑 token 数量（`1M`、`24.9K`、`975K`、`829`）。
pub fn fmt_k(n: u64) -> String {
    if n >= 1_000_000 {
        let d = if n >= 10_000_000 { 1 } else { 2 };
        let val = format!("{:.prec$}", n as f64 / 1_000_000.0, prec = d);
        format!("{}M", strip_trailing_zeros(&val))
    } else if n >= 1_000 {
        let d = if n >= 100_000 { 0 } else { 1 };
        let val = format!("{:.prec$}", n as f64 / 1_000.0, prec = d);
        format!("{}K", strip_trailing_zeros(&val))
    } else {
        n.to_string()
    }
}

fn strip_trailing_zeros(s: &str) -> &str {
    if let Some(dot) = s.find('.') {
        let trimmed = s.trim_end_matches('0');
        if trimmed.len() == dot + 1 {
            &trimmed[..dot]
        } else {
            trimmed
        }
    } else {
        s
    }
}

/// 四舍五入百分比整数（`2%`）。
pub fn pct_round(ratio: f64) -> u32 {
    (ratio.clamp(0.0, 1.0) * 100.0).round() as u32
}

/// 保留两位小数的命中率并在两端安全钳位。
pub fn hit_pct_str(read: u32, total: u32) -> String {
    if total == 0 {
        return "—".to_string();
    }
    let h = f64::from(read) / f64::from(total);
    let formatted = format!("{:.2}", h * 100.0);
    let num: f64 = formatted.parse().unwrap_or(0.0);
    let clamped = if h < 1.0 && num >= 100.0 {
        "99.99".to_string()
    } else if h > 0.0 && num <= 0.0 {
        "0.01".to_string()
    } else {
        formatted
    };
    format!("{clamped}%")
}

/// 填充度健康分级（`<75%` 健康，`75%..90%` 渐满，`>=90%` 将满）。
pub fn health_of(fill: f64) -> CtxHealth {
    if fill < 0.75 {
        CtxHealth::Ok
    } else if fill < 0.90 {
        CtxHealth::Warn
    } else {
        CtxHealth::Bad
    }
}

/// 基于会话请求增长步长中位数估算剩余可容纳请求次数。
pub fn headroom_requests(series: &[TokenPoint], free: u64) -> Option<u32> {
    if series.len() < 2 {
        return None;
    }
    let mut steps = Vec::new();
    for pair in series.windows(2) {
        let (prev, curr) = (pair[0].input, pair[1].input);
        if curr > prev && f64::from(curr) >= f64::from(prev) * 0.6 {
            steps.push(curr - prev);
        }
    }
    if steps.is_empty() {
        return None;
    }
    steps.sort_unstable();
    let median = steps[steps.len() / 2];
    (median > 0).then(|| (free / u64::from(median)).min(u64::from(u32::MAX)) as u32)
}

/// ASCII 每 4 字符 1 token，非 ASCII（中文等）按 1 字符 1 token 估算。
pub fn estimate_tokens(text: &str) -> u32 {
    if text.is_empty() {
        return 0;
    }
    let (mut ascii, mut other) = (0usize, 0usize);
    for ch in text.chars() {
        if ch.is_ascii() {
            ascii += 1;
        } else {
            other += 1;
        }
    }
    (ascii.div_ceil(4) + other).max(1).min(u32::MAX as usize) as u32
}

/// 拆分文件类条目的 `(显示文件名, 目录后缀)`，用于 `features.md /ZhuYe/docs` 视觉对齐。
pub fn split_file_display(kind: CtxPartKind, name: &str) -> (String, Option<String>) {
    if matches!(kind, CtxPartKind::Files | CtxPartKind::Memory)
        && let Some(idx) = name.rfind('/')
    {
        let file = name[idx + 1..].to_string();
        let dir = name[..idx].to_string();
        if !file.is_empty() {
            return (file, (!dir.is_empty()).then_some(dir));
        }
    }
    (name.to_string(), None)
}

/// 排序并将单类目条目封顶至 `MAX_PART_ITEMS`（超出部分归并为一个汇总项）。
pub(super) fn compact_part_items(kind: CtxPartKind, mut items: Vec<CtxItem>) -> Vec<CtxItem> {
    if kind == CtxPartKind::Chat {
        items.sort_by_key(|a| a.name.parse::<u32>().unwrap_or(u32::MAX));
        if items.len() > MAX_PART_ITEMS {
            let cut = items.len() - MAX_PART_ITEMS + 1;
            let merged_tok: u32 = items[..cut].iter().map(|it| it.tokens).sum();
            let mut out = vec![CtxItem {
                name: "earlier".to_string(),
                tag: "turns",
                count: cut as u32,
                tokens: merged_tok,
            }];
            out.extend(items.drain(cut..));
            return out;
        }
        return items;
    }
    items.sort_by(|a, b| b.tokens.cmp(&a.tokens).then_with(|| a.name.cmp(&b.name)));
    if items.len() > MAX_PART_ITEMS {
        let keep = MAX_PART_ITEMS - 1;
        let rest_count = (items.len() - keep) as u32;
        let rest_tok: u32 = items[keep..].iter().map(|it| it.tokens).sum();
        items.truncate(keep);
        items.push(CtxItem {
            name: "other".to_string(),
            tag: "more",
            count: rest_count,
            tokens: rest_tok,
        });
    }
    items
}

/// 共享比例校准辅助：按比例缩放若干个可变 `CtxItem` 列表，并把舍入尾差补齐到最大项。
pub(super) fn scale_item_groups<'a>(
    groups: impl IntoIterator<Item = &'a mut Vec<CtxItem>>,
    target: u32,
) {
    let mut slices: Vec<&mut Vec<CtxItem>> = groups.into_iter().collect();
    let total: u64 = slices
        .iter()
        .flat_map(|v| v.iter())
        .map(|it| u64::from(it.tokens))
        .sum();
    if total == 0 || target == 0 {
        return;
    }
    let ratio = f64::from(target) / (total as f64);
    let mut running = 0u64;
    let mut best: Option<(usize, usize, u32)> = None;
    for (gi, items) in slices.iter_mut().enumerate() {
        for (ii, it) in items.iter_mut().enumerate() {
            it.tokens = ((f64::from(it.tokens) * ratio).round() as u32).max(1);
            running += u64::from(it.tokens);
            if best.is_none_or(|(_, _, prev)| it.tokens >= prev) {
                best = Some((gi, ii, it.tokens));
            }
        }
    }
    let t64 = u64::from(target);
    if let Some((gi, ii, _)) = best
        && let Some(it) = slices.get_mut(gi).and_then(|v| v.get_mut(ii))
    {
        if running < t64 {
            it.tokens = it.tokens.saturating_add((t64 - running) as u32);
        } else if running > t64 {
            let diff = (running - t64) as u32;
            if it.tokens > diff {
                it.tokens -= diff;
            }
        }
    }
}

pub(super) fn scale_selected_parts(
    map: &mut BTreeMap<CtxPartKind, Vec<CtxItem>>,
    kinds: &[CtxPartKind],
    target: u32,
) {
    let mut refs: Vec<&mut Vec<CtxItem>> = Vec::new();
    for (k, v) in map.iter_mut() {
        if kinds.contains(k) {
            refs.push(v);
        }
    }
    scale_item_groups(refs, target);
}

pub(super) fn scale_all_parts(parts: &mut [CtxPart], target: u32) {
    scale_item_groups(parts.iter_mut().map(|p| &mut p.items), target);
    for p in parts.iter_mut() {
        p.tokens = p.items.iter().map(|it| it.tokens).sum();
    }
}
