//! 3D 硅晶核心体块沙盘数据拓扑映射（从 `CtxWindowData` 构建 3×3 晶柱与前缀缓存护盾归属）。

use std::cmp::Reverse;
use std::collections::BTreeMap;

use gpui_kit::App;

use super::inspector_ctx_data::{CtxItem, CtxPart, CtxPartKind, CtxWindowData};
use super::inspector_ctx_map::{CtxHover, localized_item_name};
use crate::ui::primitives::{tr, tr_vars};

/// 活跃计算核心岛最大晶柱数（3×3 晶圆阵列）。
pub const MAX_DIE_MONOLITHS: usize = 9;

/// 3D 沙盘粒度模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CtxDieGranularity {
    /// 明细晶柱（按类目与热点占比拆分为最多 9 座晶柱）。
    #[default]
    Items,
    /// 分类簇（每个非空类目聚合为 1 座主晶柱）。
    Categories,
}

/// 单座 3D 光学晶柱实体模型。
#[derive(Debug, Clone, PartialEq)]
pub struct DieMonolith {
    pub key: String,
    pub kind: CtxPartKind,
    pub primary_item: Option<CtxItem>,
    pub extra_count: u32,
    pub item_total_count: u32,
    pub matched_names: Vec<String>,
    pub is_kind_catchall: bool,
    pub tokens: u32,
    pub cached_tokens: u32,
    pub cached_ratio: f32,
    /// 3×3 栅格归一化坐标 `[-1.0, 0.0, +1.0]`，支持低负载稀疏居中排布。
    pub grid_pos: (f32, f32),
}

impl DieMonolith {
    /// 判断是否展示底座翠绿 KV-Cache 前缀护盾光环。
    #[inline]
    pub fn has_cache_shield(&self) -> bool {
        self.cached_tokens > 0 && self.cached_ratio >= 0.20
    }

    /// 本地化显示名称（用于悬停 HUD 与顶冠铭牌）。
    pub fn display_title(&self, cx: &App) -> String {
        if let Some(it) = &self.primary_item {
            let mut n = localized_item_name(it, cx);
            if matches!(self.kind, CtxPartKind::Files | CtxPartKind::Memory)
                && let Some(pos) = n.rfind('/')
                && !n[pos + 1..].is_empty()
            {
                n = n[pos + 1..].to_string();
            }
            if self.extra_count > 0 {
                return tr(self.kind.label_i18n(), cx);
            }
            if it.count > 1 && !matches!(it.tag, "turns" | "more") {
                n.push_str(&format!(" ×{}", it.count));
            }
            n
        } else {
            tr(self.kind.label_i18n(), cx)
        }
    }

    /// 本地化副标签（如 `read ×12` 或 `8 项切片`）。
    pub fn display_subtitle(&self, cx: &App) -> String {
        if self.extra_count == 0
            && let Some(it) = &self.primary_item
        {
            if !it.tag.is_empty() && !matches!(it.tag, "turn" | "turns" | "more") {
                if it.count > 1 {
                    return format!("{} ×{}", it.tag, it.count);
                }
                return it.tag.to_string();
            }
            return tr(self.kind.label_i18n(), cx);
        }
        tr_vars(
            "contextWindow.item.more",
            &[("n", self.item_total_count.to_string())],
            cx,
        )
    }

    /// 判断晶柱是否命中外部悬停目标（图例 / 内容明细行 / 空闲空间）。
    pub fn matches_hover(&self, hover: Option<&CtxHover>) -> bool {
        let Some(h) = hover else {
            return false;
        };
        match h {
            CtxHover::Part(k) => self.kind == *k,
            CtxHover::Row(k, name) => {
                self.kind == *k
                    && (self.matched_names.iter().any(|m| m == name) || self.is_kind_catchall)
            }
            CtxHover::Cell(_) | CtxHover::Free => false,
        }
    }
}

/// 完整的 3D 硅晶沙盘快照模型。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DieSceneModel {
    pub granularity: CtxDieGranularity,
    pub monoliths: Vec<DieMonolith>,
    pub used_tokens: u64,
    pub window_tokens: u64,
    pub cache_read: u32,
    pub cache_total: u32,
    pub has_cache_data: bool,
    pub max_monolith_tokens: u32,
}

#[derive(Clone)]
struct SlotCandidate<'a> {
    kind: CtxPartKind,
    item: &'a CtxItem,
}

/// 提示词前缀稳定性序（KV-Cache 总是沿固定前缀从系统底座向外生长）。
#[inline]
pub const fn prefix_rank(kind: CtxPartKind) -> u8 {
    match kind {
        CtxPartKind::System => 0,
        CtxPartKind::Tools => 1,
        CtxPartKind::Skills => 2,
        CtxPartKind::Memory => 3,
        CtxPartKind::Files => 4,
        CtxPartKind::Results => 5,
        CtxPartKind::Chat => 6,
    }
}

/// 从 `CtxWindowData` 构建零丢失、与 KV 前缀缓存对齐的 3×3 晶柱模型。
pub fn build_die_scene(data: &CtxWindowData, granularity: CtxDieGranularity) -> DieSceneModel {
    let active_parts: Vec<&CtxPart> = data.parts.iter().filter(|p| p.tokens > 0).collect();
    let mut monoliths = match granularity {
        CtxDieGranularity::Categories => build_category_monoliths(&active_parts),
        CtxDieGranularity::Items => build_item_monoliths(&active_parts),
    };

    // 按前缀固定序列排定 3×3 核心台面落位（后排基础设施 -> 中排文件 -> 前排执行与对话）
    monoliths.sort_by(|a, b| {
        prefix_rank(a.kind)
            .cmp(&prefix_rank(b.kind))
            .then_with(|| b.tokens.cmp(&a.tokens))
            .then_with(|| a.key.cmp(&b.key))
    });
    assign_grid_positions(&mut monoliths);

    // 将真实 cache_read 预算按前缀顺序铺设到各座晶柱底座
    let mut cache_budget = u64::from(data.cache_read);
    for m in &mut monoliths {
        if cache_budget == 0 {
            break;
        }
        let tok = u64::from(m.tokens);
        let hit = cache_budget.min(tok) as u32;
        cache_budget -= u64::from(hit);
        m.cached_tokens = hit;
        m.cached_ratio = if m.tokens > 0 {
            (hit as f32 / m.tokens as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
    }

    let max_monolith_tokens = monoliths.iter().map(|m| m.tokens).max().unwrap_or(1).max(1);
    DieSceneModel {
        granularity,
        monoliths,
        used_tokens: data.used_tokens,
        window_tokens: data.window_tokens,
        cache_read: data.cache_read,
        cache_total: data.cache_total,
        has_cache_data: data.has_cache_data,
        max_monolith_tokens,
    }
}

fn build_category_monoliths(parts: &[&CtxPart]) -> Vec<DieMonolith> {
    parts
        .iter()
        .map(|part| {
            let names: Vec<String> = part.items.iter().map(|it| it.name.clone()).collect();
            let count = part.items.len().max(1) as u32;
            DieMonolith {
                key: format!("cat-{}", part.kind.key()),
                kind: part.kind,
                primary_item: None,
                extra_count: count.saturating_sub(1),
                item_total_count: count,
                matched_names: names,
                is_kind_catchall: true,
                tokens: part.tokens,
                cached_tokens: 0,
                cached_ratio: 0.0,
                grid_pos: (0.0, 0.0),
            }
        })
        .collect()
}

fn build_item_monoliths(parts: &[&CtxPart]) -> Vec<DieMonolith> {
    if parts.is_empty() {
        return Vec::new();
    }

    // 每类目按 token 降序收集条目，确保各类目至少占 1 个席位后，余下席位按热点大小分配至多 9 席
    let mut by_kind: BTreeMap<CtxPartKind, Vec<&CtxItem>> = BTreeMap::new();
    for part in parts {
        let mut items: Vec<&CtxItem> = part.items.iter().filter(|it| it.tokens > 0).collect();
        items.sort_by_key(|it| Reverse(it.tokens));
        if items.is_empty() && part.tokens > 0 {
            by_kind.insert(part.kind, Vec::new());
        } else if !items.is_empty() {
            by_kind.insert(part.kind, items);
        }
    }

    let mut chosen: BTreeMap<CtxPartKind, Vec<&CtxItem>> = BTreeMap::new();
    let mut pool: Vec<SlotCandidate<'_>> = Vec::new();
    let mut used_slots = 0usize;

    for (&kind, items) in &by_kind {
        if let Some((&first, rest)) = items.split_first() {
            chosen.entry(kind).or_default().push(first);
            used_slots += 1;
            for &it in rest {
                pool.push(SlotCandidate { kind, item: it });
            }
        } else {
            chosen.entry(kind).or_default();
            used_slots += 1;
        }
    }

    pool.sort_by_key(|a| Reverse(a.item.tokens));
    let mut overflow_by_kind: BTreeMap<CtxPartKind, Vec<&CtxItem>> = BTreeMap::new();
    for cand in pool {
        if used_slots < MAX_DIE_MONOLITHS {
            chosen.entry(cand.kind).or_default().push(cand.item);
            used_slots += 1;
        } else {
            overflow_by_kind
                .entry(cand.kind)
                .or_default()
                .push(cand.item);
        }
    }

    let mut out = Vec::with_capacity(MAX_DIE_MONOLITHS);
    for part in parts {
        let kind = part.kind;
        let Some(selected) = chosen.get(&kind) else {
            continue;
        };
        let overflow = overflow_by_kind
            .get(&kind)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if selected.is_empty() {
            out.push(DieMonolith {
                key: format!("cat-{}", kind.key()),
                kind,
                primary_item: None,
                extra_count: 0,
                item_total_count: 1,
                matched_names: Vec::new(),
                is_kind_catchall: true,
                tokens: part.tokens,
                cached_tokens: 0,
                cached_ratio: 0.0,
                grid_pos: (0.0, 0.0),
            });
            continue;
        }

        let last_idx = selected.len() - 1;
        for (idx, &it) in selected.iter().enumerate() {
            if idx == last_idx && !overflow.is_empty() {
                let extra_tok: u32 = overflow.iter().map(|x| x.tokens).sum();
                let mut names = vec![it.name.clone()];
                names.extend(overflow.iter().map(|x| x.name.clone()));
                let total_cnt = 1 + overflow.len() as u32;
                out.push(DieMonolith {
                    key: format!("{}-agg-{}", kind.key(), idx),
                    kind,
                    primary_item: Some(it.clone()),
                    extra_count: overflow.len() as u32,
                    item_total_count: total_cnt,
                    matched_names: names,
                    is_kind_catchall: true,
                    tokens: it.tokens.saturating_add(extra_tok),
                    cached_tokens: 0,
                    cached_ratio: 0.0,
                    grid_pos: (0.0, 0.0),
                });
            } else {
                out.push(DieMonolith {
                    key: format!("{}-{}-{}", kind.key(), idx, it.name),
                    kind,
                    primary_item: Some(it.clone()),
                    extra_count: 0,
                    item_total_count: 1,
                    matched_names: vec![it.name.clone()],
                    is_kind_catchall: selected.len() == 1 && overflow.is_empty(),
                    tokens: it.tokens,
                    cached_tokens: 0,
                    cached_ratio: 0.0,
                    grid_pos: (0.0, 0.0),
                });
            }
        }
    }
    out
}

fn assign_grid_positions(monoliths: &mut [DieMonolith]) {
    let n = monoliths.len();
    const COORDS_9: [(f32, f32); 9] = [
        (-1.0, -1.0),
        (0.0, -1.0),
        (1.0, -1.0),
        (-1.0, 0.0),
        (0.0, 0.0),
        (1.0, 0.0),
        (-1.0, 1.0),
        (0.0, 1.0),
        (1.0, 1.0),
    ];
    let preset: &[(f32, f32)] = match n {
        0 => &[],
        1 => &[(0.0, 0.0)],
        2 => &[(-0.7, 0.0), (0.7, 0.0)],
        3 => &[(-0.8, -0.55), (0.8, -0.55), (0.0, 0.75)],
        4 => &[(-0.75, -0.75), (0.75, -0.75), (-0.75, 0.75), (0.75, 0.75)],
        5 => &[
            (-0.85, -0.85),
            (0.85, -0.85),
            (0.0, 0.0),
            (-0.85, 0.85),
            (0.85, 0.85),
        ],
        6 => &[
            (-0.9, -0.65),
            (0.0, -0.65),
            (0.9, -0.65),
            (-0.9, 0.65),
            (0.0, 0.65),
            (0.9, 0.65),
        ],
        _ => &COORDS_9,
    };
    for (idx, m) in monoliths.iter_mut().enumerate() {
        if idx < preset.len() {
            m.grid_pos = preset[idx];
        } else {
            m.grid_pos = COORDS_9[idx % 9];
        }
    }
}
